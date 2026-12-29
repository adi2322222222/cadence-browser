//! Unpacks videos and gives out their pictures in the order in which people see them.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};

use heifer_av1_dec::{ObuType, SamplePlanes};

use crate::bytes::{Bits, Bytes};
use crate::lent;
use crate::picture::{Picture, Samples};
use crate::track::{Broken, Codec, Colour, Matrix, Micros, Packet, Track};

/// The largest picture that we unpack, 8K. Larger ones would only fill the memory.
const MOST_POINTS: u64 = 7680 * 4320;
/// So many broken packets in a row, and we give up.
const MOST_BROKEN: u32 = 60;
/// More pictures than this are never held back, whatever a file claims.
const MOST_HELD: usize = 17;
/// More pictures than this are never inside of a decoder.
const MOST_INSIDE: usize = 64;

enum Decoder {
    H264(Box<H264>),
    Vp8(Box<vp8_decoder::Decoder>),
    Vp9(Box<rusty_vp9::Vp9Decoder>),
    Av1(Box<(heifer_av1_dec::FrameParser, heifer_av1_dec::Decoder)>),
}

pub(crate) struct Video {
    track: Track,
    decoder: Decoder,
    /// Unpacked, but another picture might have to go first.
    held: Vec<Picture>,
    ready: VecDeque<Picture>,
    colour: Colour,
    /// Everything up to the next picture that stands on its own can't be unpacked.
    lost: bool,
    broken: u32,
    any: bool,
}

fn decoder(track: &Track) -> Result<Decoder, Broken> {
    Ok(match track.codec {
        Codec::H264 => Decoder::H264(Box::new(H264::new(&track.setup)?)),
        Codec::Vp8 => {
            let mut decoder = vp8_decoder::Decoder::new();
            decoder.set_max_pixels(MOST_POINTS);
            Decoder::Vp8(Box::new(decoder))
        }
        Codec::Vp9 => Decoder::Vp9(Box::default()),
        Codec::Av1 => {
            let parser = heifer_av1_dec::FrameParser::from_config(&track.setup)
                .or_else(|_| heifer_av1_dec::FrameParser::from_config(&[]))
                .map_err(|_| Broken::File("a broken AV1 head"))?;
            // More than this many bring little for one video, and the page needs the others.
            let threads = std::thread::available_parallelism()
                .map_or(1, |threads| threads.get().div_ceil(2).min(4));
            let decoder =
                heifer_av1_dec::Decoder::new().with_threads(threads).with_max_pixels(MOST_POINTS);
            Decoder::Av1(Box::new((parser, decoder)))
        }
        _ => return Err(Broken::Unknown),
    })
}

impl Video {
    pub fn new(track: &Track) -> Result<Self, Broken> {
        Ok(Self {
            decoder: decoder(track)?,
            track: track.clone(),
            held: Vec::new(),
            ready: VecDeque::new(),
            colour: track.colour,
            lost: true,
            broken: 0,
            any: false,
        })
    }

    pub fn track(&self) -> &Track {
        &self.track
    }

    /// Forgets all pictures. The next packet comes from another place.
    pub fn reset(&mut self) -> Result<(), Broken> {
        self.decoder = decoder(&self.track)?;
        self.held.clear();
        self.ready.clear();
        self.lost = true;
        Ok(())
    }

    pub fn next(&mut self) -> Option<Picture> {
        self.ready.pop_front()
    }

    /// Goes on with another track, for example the same film in a better quality.
    pub fn change(&mut self, track: &Track) -> Result<(), Broken> {
        self.finish();
        self.decoder = decoder(track)?;
        self.track = track.clone();
        self.colour = track.colour;
        self.lost = true;
        Ok(())
    }

    /// Nothing follows, so no picture has to wait any longer.
    pub fn finish(&mut self) {
        if let Decoder::H264(decoder) = &mut self.decoder {
            // An error here only means that nothing was left.
            let frames = decoder.decoder.finish().unwrap_or_default();
            let colour = self.track.colour.or(decoder.colour);
            let pictures = decoder.pictures(frames).into_iter();
            self.held.extend(
                pictures.map(|picture| Picture { colour, ..picture }).filter(Picture::is_whole),
            );
        }
        self.release(Micros::MAX, 0);
    }

    pub fn unpack(&mut self, packet: &Packet) -> Result<(), Broken> {
        if self.lost && !packet.key {
            return Ok(());
        }
        let (now, colour) = (&mut self.decoder, &mut self.colour);
        // The decoders come from other people, and a broken video must not end the page.
        let pictures = catch_unwind(AssertUnwindSafe(|| unpack(now, colour, packet)));
        match pictures {
            Ok(Ok(pictures)) => {
                self.lost = false;
                self.broken = 0;
                self.any |= !pictures.is_empty();
                let colour = self.track.colour.or(self.colour);
                self.held.extend(
                    pictures
                        .into_iter()
                        .map(|picture| Picture { colour, ..picture })
                        .filter(Picture::is_whole),
                );
            }
            result => {
                if let Ok(Err(why)) = &result {
                    log::debug!(
                        "A packet of {} at {} can't be unpacked: {why}",
                        self.track.codec.name(),
                        packet.at
                    );
                }
                self.broken += 1;
                if self.broken > MOST_BROKEN || (packet.key && !self.any && self.broken > 2) {
                    return Err(Broken::File("a video that can't be unpacked"));
                }
                if result.is_err() {
                    self.decoder = decoder(&self.track)?;
                    self.lost = true;
                }
            }
        }
        self.release(packet.rest_from, MOST_HELD);
        Ok(())
    }

    /// Gives out what is shown before `rest_from`, and more if too many pictures wait.
    fn release(&mut self, rest_from: Micros, most: usize) {
        self.held.sort_by_key(|picture| picture.at);
        let early = self.held.partition_point(|picture| picture.at <= rest_from);
        let count = early.max(self.held.len().saturating_sub(most));
        self.ready.extend(self.held.drain(..count));
    }
}

fn unpack(
    decoder: &mut Decoder,
    colour: &mut Colour,
    packet: &Packet,
) -> Result<Vec<Picture>, String> {
    let picture = |width: usize, height: usize, planes, halved, depth| Picture {
        at: packet.at,
        length: packet.length,
        width,
        height,
        planes,
        halved,
        depth,
        colour: Colour::default(),
    };
    let data = &packet.data[..];
    match decoder {
        Decoder::H264(decoder) => {
            decoder.read(data, packet.key)?;
            decoder.waiting.push_back((packet.at, packet.length));
            let frames = decoder.decoder.unpack(&decoder.room, packet.at)?;
            *colour = decoder.colour;
            if frames.is_empty() && decoder.waiting.len() > MOST_INSIDE {
                decoder.waiting.pop_front();
                return Err("nothing comes out".to_owned());
            }
            Ok(decoder.pictures(frames))
        }
        Decoder::Vp8(decoder) => {
            let Some(frame) = decoder.decode(data).map_err(|error| error.to_string())? else {
                return Ok(Vec::new());
            };
            let tight = |plane: &[u8], stride: usize, width: usize, height: usize| {
                Samples::Bytes(
                    plane
                        .chunks(stride.max(1))
                        .take(height)
                        .flat_map(|row| &row[..width.min(row.len())])
                        .copied()
                        .collect(),
                )
            };
            let (width, height) = (frame.width as usize, frame.height as usize);
            let (wide, high) = (frame.chroma_width() as usize, frame.chroma_height() as usize);
            let planes = vec![
                tight(frame.y, frame.y_stride, width, height),
                tight(frame.u, frame.uv_stride, wide, high),
                tight(frame.v, frame.uv_stride, wide, high),
            ];
            Ok(vec![picture(width, height, planes, (true, true), 8)])
        }
        Decoder::Vp9(decoder) => {
            if let Some((width, height, said)) = vp9_head(data) {
                if u64::from(width) * u64::from(height) > MOST_POINTS {
                    return Err("too large".to_owned());
                }
                *colour = said;
            }
            decoder.push(data, None).map_err(|error| error.to_string())?;
            let mut pictures = Vec::new();
            loop {
                match decoder.next_frame() {
                    Ok(frame) => {
                        let wide = frame.bit_depth > 8;
                        let planes = frame.planes.into_iter().map(|plane| {
                            if wide {
                                Samples::Words(
                                    plane
                                        .as_chunks()
                                        .0
                                        .iter()
                                        .map(|two| u16::from_le_bytes(*two))
                                        .collect(),
                                )
                            } else {
                                Samples::Bytes(plane)
                            }
                        });
                        let halved = (frame.subsampling_x == 1, frame.subsampling_y == 1);
                        let (width, height) = (frame.width as usize, frame.height as usize);
                        pictures.push(picture(
                            width,
                            height,
                            planes.collect(),
                            halved,
                            frame.bit_depth as u8,
                        ));
                    }
                    Err(rusty_vp9::Error::Again | rusty_vp9::Error::Eof) => return Ok(pictures),
                    Err(error) => return Err(error.to_string()),
                }
            }
        }
        Decoder::Av1(both) => {
            let (parser, decoder) = &mut **both;
            if packet.key
                && let Some(head) = av1_head(data)
            {
                *colour = Colour {
                    matrix: Matrix::from_number(head.color.matrix_coefficients.into()),
                    full: Some(head.color.full_range),
                };
            }
            let mut pictures = Vec::new();
            for frame in parser.parse(data).map_err(|error| error.to_string())? {
                let Some(shown) =
                    decoder.decode_native(&frame).map_err(|error| error.to_string())?
                else {
                    continue;
                };
                let planes = match shown.planes {
                    SamplePlanes::U8(planes) => planes.into_iter().map(Samples::Bytes).collect(),
                    SamplePlanes::U16(planes) => planes.into_iter().map(Samples::Words).collect(),
                };
                let halved = (shown.subsampling_x, shown.subsampling_y);
                pictures.push(picture(
                    shown.width as usize,
                    shown.height as usize,
                    planes,
                    halved,
                    shown.bit_depth,
                ));
            }
            // A video with layers has several of the same picture. The last one is the best.
            Ok(pictures.pop().into_iter().collect())
        }
    }
}

/// The size and the colours of a VP9 picture that stands on its own (VP9 bitstream specification, 6.2).
fn vp9_head(data: &[u8]) -> Option<(u32, u32, Colour)> {
    let mut bits = Bits::new(data);
    bits.bits(2).filter(|mark| *mark == 2)?;
    let profile = bits.bit()? | (bits.bit()? << 1);
    if profile == 3 {
        bits.bit()?;
    }
    let (again, inter) = (bits.bit()?, bits.bit()?);
    if again == 1 || inter == 1 {
        return None;
    }
    bits.bits(2)?;
    bits.bits(24).filter(|mark| *mark == 0x49_8342)?;
    if profile >= 2 {
        bits.bit()?;
    }
    let mut colour = Colour {
        matrix: match bits.bits(3)? {
            1 | 3 => Matrix::Bt601,
            2 => Matrix::Bt709,
            5 => Matrix::Bt2020,
            7 => Matrix::Identity,
            _ => Matrix::Unsaid,
        },
        full: Some(true),
    };
    if colour.matrix != Matrix::Identity {
        colour.full = Some(bits.bit()? == 1);
        if profile % 2 == 1 {
            bits.bits(3)?;
        }
    } else if profile % 2 == 1 {
        bits.bit()?;
    }
    Some((bits.bits(16)? + 1, bits.bits(16)? + 1, colour))
}

fn av1_head(data: &[u8]) -> Option<heifer_av1_dec::SequenceHeader> {
    let head = heifer_av1_dec::obus(data)
        .map_while(Result::ok)
        .find(|obu| obu.obu_type == ObuType::SequenceHeader)?;
    heifer_av1_dec::SequenceHeader::parse(head.payload).ok()
}

struct H264 {
    decoder: lent::H264,
    /// The heads of the video, in front of each picture that stands on its own.
    heads: Vec<u8>,
    /// How many bytes the size in front of each part takes. `None` if the parts have marks instead.
    size: Option<usize>,
    colour: Colour,
    room: Vec<u8>,
    /// The time and the length of pictures that didn't come out yet.
    waiting: VecDeque<(Micros, Micros)>,
}

const MARK: &[u8] = &[0, 0, 0, 1];

impl H264 {
    fn new(setup: &[u8]) -> Result<Self, Broken> {
        let mut new = Self {
            decoder: lent::H264::new().map_err(|_| Broken::Unknown)?,
            heads: Vec::new(),
            size: None,
            colour: Colour::default(),
            room: Vec::new(),
            waiting: VecDeque::new(),
        };
        if !setup.is_empty() {
            new.read_setup(setup).ok_or(Broken::File("a broken H.264 head"))?;
        }
        Ok(new)
    }

    /// The `avcC` box.
    fn read_setup(&mut self, setup: &[u8]) -> Option<()> {
        let mut bytes = Bytes::new(setup);
        bytes.skip(4)?;
        self.size = Some(usize::from(bytes.u8()? & 3) + 1);
        for mask in [0x1f, 0xff] {
            for _ in 0..bytes.u8()? & mask {
                let size = bytes.u16()?;
                let head = bytes.take(size.into())?;
                if head.first().is_some_and(|byte| byte & 0x1f == 7) {
                    self.colour = sps_colour(head).unwrap_or_default();
                }
                self.heads.extend(MARK);
                self.heads.extend(head);
            }
        }
        Some(())
    }

    /// Puts a packet into `room`, in the form that decoders want.
    fn read(&mut self, data: &[u8], key: bool) -> Result<(), String> {
        self.room.clear();
        if key {
            self.room.extend(&self.heads);
        }
        if let Some(long) = self.size {
            let mut bytes = Bytes::new(data);
            while bytes.left() > 0 {
                let part = bytes.take(long).and_then(|size| {
                    let size =
                        size.iter().fold(0_usize, |size, byte| (size << 8) | usize::from(*byte));
                    bytes.take(size)
                });
                let part = part.ok_or("a part with a broken size")?;
                self.room.extend(MARK);
                self.room.extend(part);
                if part.first().is_some_and(|byte| byte & 0x1f == 7) {
                    self.colour = sps_colour(part).unwrap_or_default();
                }
            }
        } else {
            self.room.extend(data);
        }
        Ok(())
    }

    fn pictures(&mut self, frames: Vec<lent::Frame>) -> Vec<Picture> {
        let picture = |frame: lent::Frame| {
            let place = self.waiting.iter().position(|(at, _)| *at == frame.at);
            let length = place.and_then(|place| self.waiting.remove(place));
            Picture {
                at: frame.at,
                length: length.map_or(0, |(_, length)| length),
                width: frame.width,
                height: frame.height,
                planes: frame.planes.map(Samples::Bytes).to_vec(),
                halved: (true, true),
                depth: 8,
                colour: self.colour,
            }
        };
        let pictures = frames.into_iter().map(picture).collect();
        // Broken packets give no picture, and some films have two packets for one.
        while self.waiting.len() > MOST_INSIDE {
            self.waiting.pop_front();
        }
        pictures
    }
}

/// What the head of an H.264 video says about colours. That stands at its very end, so everything in
/// front of it has to be read (ITU-T H.264, 7.3.2.1.1 and E.1.1).
fn sps_colour(head: &[u8]) -> Option<Colour> {
    // A 3 after two zeros is only there so that no mark appears inside.
    let mut plain = Vec::with_capacity(head.len());
    let mut zeros = 0;
    for byte in head.get(1..)? {
        if zeros >= 2 && *byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if *byte == 0 { zeros + 1 } else { 0 };
        plain.push(*byte);
    }
    let mut bits = Bits::new(&plain);
    let profile = bits.bits(8)?;
    bits.bits(16)?;
    bits.golomb()?;
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        let kind = bits.golomb()?;
        if kind == 3 {
            bits.bit()?;
        }
        bits.golomb()?;
        bits.golomb()?;
        bits.bit()?;
        if bits.bit()? == 1 {
            for list in 0..if kind == 3 { 12 } else { 8 } {
                if bits.bit()? == 1 {
                    let (mut last, mut next) = (8_i64, 8_i64);
                    for _ in 0..if list < 6 { 16 } else { 64 } {
                        if next != 0 {
                            next = (last + bits.signed_golomb()?).rem_euclid(256);
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    bits.golomb()?;
    match bits.golomb()? {
        0 => {
            bits.golomb()?;
        }
        1 => {
            bits.bit()?;
            bits.golomb()?;
            bits.golomb()?;
            for _ in 0..bits.golomb()?.min(255) {
                bits.golomb()?;
            }
        }
        _ => {}
    }
    bits.golomb()?;
    bits.bit()?;
    bits.golomb()?;
    bits.golomb()?;
    if bits.bit()? == 0 {
        bits.bit()?;
    }
    bits.bit()?;
    if bits.bit()? == 1 {
        for _ in 0..4 {
            bits.golomb()?;
        }
    }
    // Everything above was only in the way.
    if bits.bit()? == 0 {
        return Some(Colour::default());
    }
    if bits.bit()? == 1 && bits.bits(8)? == 255 {
        bits.bits(32)?;
    }
    if bits.bit()? == 1 {
        bits.bit()?;
    }
    if bits.bit()? == 0 {
        return Some(Colour::default());
    }
    bits.bits(3)?;
    let full = Some(bits.bit()? == 1);
    let mut matrix = Matrix::Unsaid;
    if bits.bit()? == 1 {
        bits.bits(16)?;
        matrix = Matrix::from_number(bits.bits(8)?.into());
    }
    Some(Colour { matrix, full })
}
