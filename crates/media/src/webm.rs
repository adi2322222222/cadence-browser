//! Reads WebM files while they arrive.
//!
//! A WebM file is made of elements with a number and a size, which can lie inside of each other. The
//! packets are in `Cluster` elements, each with a time of its own. RFC 8794 and RFC 9559 have the rules.

use std::sync::Arc;

use symphonia::core::codecs::audio::well_known as plain;

use crate::buffer::{Buffer, MOST_HEADER};
use crate::mp4::Piece;
use crate::track::{Broken, Codec, Head, Kind, Matrix, Micros, Packet, Track};

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const CUES: u32 = 0x1c53_bb6b;
const CLUSTER: u32 = 0x1f43_b675;
const TIME: u32 = 0xe7;
const SIMPLE_BLOCK: u32 = 0xa3;
const BLOCK_GROUP: u32 = 0xa0;

/// The longest that a packet can claim to be. Pictures of a slide show can stand for long.
const LONGEST: Micros = 60 * crate::track::SECOND;

/// The number of an element, with the bits that say how long it is.
fn id(data: &[u8]) -> Option<(u32, usize)> {
    let first = *data.first()?;
    let length = first.leading_zeros() as usize + 1;
    let bytes = data.get(..length).filter(|_| length <= 4)?;
    Some((bytes.iter().fold(0, |id, byte| (id << 8) | u32::from(*byte)), length))
}

/// A size, and how many bytes it takes. `None` inside means that the element doesn't know its size.
fn size(data: &[u8]) -> Option<(Option<u64>, usize)> {
    let first = *data.first()?;
    let length = first.leading_zeros() as usize + 1;
    let bytes = data.get(..length).filter(|_| length <= 8)?;
    let number = bytes.iter().fold(0_u64, |size, byte| (size << 8) | u64::from(*byte));
    let mask = (1_u64 << (7 * length)) - 1;
    let number = number & mask;
    Some(((number != mask).then_some(number), length))
}

struct Elements<'a>(&'a [u8]);

impl<'a> Iterator for Elements<'a> {
    type Item = (u32, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let (id, long) = id(self.0)?;
        let rest = &self.0[long..];
        let (size, long) = size(rest)?;
        let rest = &rest[long..];
        // The last one may go on up to the end.
        let size = size.map_or(rest.len(), |size| usize::try_from(size).unwrap_or(usize::MAX));
        let (inside, rest) = rest.split_at_checked(size)?;
        self.0 = rest;
        Some((id, inside))
    }
}

fn number(data: &[u8]) -> u64 {
    data.iter().take(8).fold(0, |number, byte| (number << 8) | u64::from(*byte))
}

fn float(data: &[u8]) -> Option<f64> {
    Some(match data.len() {
        4 => f32::from_be_bytes(data.try_into().ok()?).into(),
        8 => f64::from_be_bytes(data.try_into().ok()?),
        _ => return None,
    })
}

struct Lane {
    track: Track,
    /// How much earlier everything is played than the file says. Opus needs a run-up.
    delay: Micros,
    /// How long each packet is, if they are all the same.
    each: Option<Micros>,
    /// How long the last packet was.
    last: Micros,
    /// One whose length only the next one shows.
    waiting: Option<Packet>,
}

#[derive(Default)]
pub(crate) struct Stream {
    buffer: Buffer,
    /// Nanoseconds in each tick.
    scale: u64,
    lanes: Vec<Lane>,
    length: Option<f64>,
    cluster: Option<u64>,
    /// Where everything in the file is counted from.
    segment: u64,
    pub cues: Vec<(Micros, u64)>,
    /// The same for the clusters that were here already.
    pub seen: Vec<(Micros, u64)>,
    /// Where the current cluster starts.
    starts: u64,
    /// Where the cues are, if they come later in the file.
    pub cues_at: Option<u64>,
}

impl Stream {
    /// The next bytes come from another place, where a cluster starts.
    pub fn jump(&mut self, at: u64) {
        self.buffer.jump(at);
        self.cluster = None;
        for lane in &mut self.lanes {
            lane.waiting = None;
        }
    }

    /// Reads the list of places from bytes that start with it.
    pub fn read_cues(&mut self, data: &[u8]) {
        if let Some((_, inside)) = Elements(data).next().filter(|(id, _)| *id == CUES) {
            self.cues = cues(inside, self.scale, self.segment);
        }
    }

    pub fn is_between(&self) -> bool {
        self.buffer.unread().is_empty() && !self.buffer.is_skipping()
    }

    /// Gives out the packets that still wait for the next one.
    pub fn flush(&mut self, out: &mut Vec<Piece>) {
        for lane in &mut self.lanes {
            if let Some(mut packet) = lane.waiting.take() {
                packet.length = lane.last;
                out.push(Piece::Packet(packet));
            }
        }
    }

    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<Piece>) -> Result<(), Broken> {
        self.buffer.push(bytes);
        while !self.buffer.is_skipping() && self.element(out)? {}
        if self.buffer.len() as u64 > 4 * MOST_HEADER {
            return Err(Broken::File("an element that is too large"));
        }
        Ok(())
    }

    /// Reads one element. `false` once more has to arrive.
    fn element(&mut self, out: &mut Vec<Piece>) -> Result<bool, Broken> {
        let data = self.buffer.unread();
        let at = self.buffer.at();
        let Some((id, first)) = id(data) else {
            let broken = data.first().is_some_and(|byte| byte.leading_zeros() > 3);
            return if broken { Err(Broken::File("not a WebM file")) } else { Ok(false) };
        };
        let Some((size, second)) = size(&data[first..]) else {
            let broken = data.get(first) == Some(&0);
            return if broken {
                Err(Broken::File("an element with a broken size"))
            } else {
                Ok(false)
            };
        };
        let head = first + second;
        match id {
            SEGMENT | CLUSTER => {
                self.buffer.skip(head as u64);
                if id == SEGMENT {
                    self.segment = self.buffer.at();
                    self.scale = 1_000_000;
                } else {
                    self.cluster = None;
                    self.starts = at;
                }
            }
            EBML | SEEK_HEAD | INFO | TRACKS | CUES | TIME | SIMPLE_BLOCK | BLOCK_GROUP => {
                let size = size.filter(|size| *size <= MOST_HEADER);
                let size = size.ok_or(Broken::File("an element that is too large"))?;
                let Some(inside) = data.get(head..).and_then(|data| data.get(..size as usize))
                else {
                    return Ok(false);
                };
                match id {
                    EBML => ebml(inside)?,
                    SEEK_HEAD => {
                        self.cues_at = cues_at(inside).and_then(|at| at.checked_add(self.segment))
                    }
                    INFO => {
                        for (id, inside) in Elements(inside) {
                            match id {
                                0x2ad7b1 => self.scale = number(inside).clamp(1, 1_000_000_000_000),
                                0x4489 => self.length = float(inside),
                                _ => {}
                            }
                        }
                    }
                    TRACKS => {
                        self.lanes = Elements(inside)
                            .filter(|(id, _)| *id == 0xae)
                            .filter_map(|(_, data)| lane(data))
                            .collect();
                        let length = self.length.map(|length| length * self.scale as f64 / 1000.0);
                        let length = length
                            .filter(|length| *length > 0.0 && *length < 1e18)
                            .map(|length| length as Micros);
                        out.push(Piece::Head(Head {
                            tracks: self.lanes.iter().map(|lane| lane.track.clone()).collect(),
                            length,
                        }));
                    }
                    CUES => self.cues = cues(inside, self.scale, self.segment),
                    TIME => {
                        let ticks = number(inside);
                        self.cluster = Some(ticks);
                        let time = self.micros(i64::try_from(ticks).unwrap_or(i64::MAX));
                        if self
                            .seen
                            .last()
                            .is_none_or(|(before, place)| *before < time && *place < self.starts)
                        {
                            self.seen.push((time, self.starts));
                        }
                    }
                    SIMPLE_BLOCK => {
                        let inside = Arc::<[u8]>::from(inside);
                        self.block(&inside, None, None, out)?;
                    }
                    _ => {
                        let (mut block, mut length, mut key) = (None, None, true);
                        for (id, inside) in Elements(inside) {
                            match id {
                                0xa1 => block = Some(Arc::<[u8]>::from(inside)),
                                0x9b => length = Some(number(inside)),
                                0xfb => key = false,
                                _ => {}
                            }
                        }
                        if let Some(block) = block {
                            self.block(&block, length, Some(key), out)?;
                        }
                    }
                }
                self.buffer.skip(head as u64 + size);
            }
            _ => {
                // Tags, chapters, fonts, and everything that comes later than these rules.
                let size = size.ok_or(Broken::File("an element without a size"))?;
                self.buffer.skip((head as u64).saturating_add(size));
            }
        }
        Ok(true)
    }

    fn micros(&self, ticks: i64) -> Micros {
        let exact = i128::from(ticks) * i128::from(self.scale) / 1000;
        Micros::try_from(exact.clamp(-(1 << 55), 1 << 55)).unwrap_or(0)
    }

    fn block(
        &mut self,
        data: &[u8],
        length: Option<u64>,
        key: Option<bool>,
        out: &mut Vec<Piece>,
    ) -> Result<(), Broken> {
        let broken = Broken::File("a broken block");
        let (track, long) = size(data).ok_or(broken.clone())?;
        let rest = &data[long..];
        let (&[high, low, flags], rest) = rest.split_first_chunk().ok_or(broken.clone())?;
        let cluster = self.cluster.ok_or(Broken::File("a block without a time"))?;
        let time = i64::try_from(cluster)
            .ok()
            .and_then(|time| time.checked_add(i16::from_be_bytes([high, low]).into()));
        let time = self.micros(time.ok_or(broken.clone())?);
        let length =
            length.map(|length| self.micros(i64::try_from(length).unwrap_or(0)).min(LONGEST));
        let key = key.unwrap_or(flags & 0x80 != 0);
        let Some(lane) = self.lanes.iter_mut().find(|lane| Some(lane.track.id) == track) else {
            return Ok(());
        };
        let frames = laced(rest, (flags >> 1) & 3).ok_or(broken)?;
        let mut time = time - lane.delay;
        let count = frames.len() as i64;
        for frame in frames {
            let own = if lane.track.codec == Codec::Opus { opus_length(frame) } else { None };
            let known = own.or(length.map(|length| length / count)).or(lane.each);
            let packet = Packet {
                track: lane.track.id,
                at: time,
                unpack_at: time,
                length: known.unwrap_or(0),
                key: key || lane.track.kind == Kind::Sound,
                rest_from: time,
                most: None,
                data: frame.into(),
                setup: None,
            };
            if let Some(mut before) = lane.waiting.take() {
                before.length = (time - before.at).clamp(0, LONGEST);
                lane.last = before.length;
                out.push(Piece::Packet(before));
            }
            if let Some(length) = known {
                lane.last = length;
                time += length;
                out.push(Piece::Packet(packet));
            } else {
                lane.waiting = Some(packet);
            }
        }
        Ok(())
    }
}

fn ebml(data: &[u8]) -> Result<(), Broken> {
    let kind = Elements(data).find(|(id, _)| *id == 0x4282).map(|(_, kind)| kind);
    match kind {
        Some(kind) if !kind.starts_with(b"webm") && !kind.starts_with(b"matroska") => {
            Err(Broken::Unknown)
        }
        _ => Ok(()),
    }
}

fn cues_at(data: &[u8]) -> Option<u64> {
    Elements(data).filter(|(id, _)| *id == 0x4dbb).find_map(|(_, seek)| {
        let target = Elements(seek).find(|(id, _)| *id == 0x53ab)?.1;
        let place = Elements(seek).find(|(id, _)| *id == 0x53ac)?.1;
        (number(target) == CUES.into()).then(|| number(place))
    })
}

fn cues(data: &[u8], scale: u64, segment: u64) -> Vec<(Micros, u64)> {
    let mut cues: Vec<_> = Elements(data)
        .filter(|(id, _)| *id == 0xbb)
        .filter_map(|(_, point)| {
            let time = number(Elements(point).find(|(id, _)| *id == 0xb3)?.1);
            let places = Elements(point).find(|(id, _)| *id == 0xb7)?.1;
            let place = number(Elements(places).find(|(id, _)| *id == 0xf1)?.1);
            let time = u128::from(time) * u128::from(scale) / 1000;
            Some((
                Micros::try_from(time).ok().filter(|time| *time < 1 << 55)?,
                segment.checked_add(place)?,
            ))
        })
        .collect();
    cues.sort_unstable();
    cues.dedup();
    cues
}

fn lane(data: &[u8]) -> Option<Lane> {
    let find = |wanted| Elements(data).find(|(id, _)| *id == wanted).map(|(_, inside)| inside);
    let id = number(find(0xd7)?);
    let kind = match number(find(0x83)?) {
        1 => Kind::Picture,
        2 => Kind::Sound,
        _ => return None,
    };
    let name = find(0x86)?;
    let name = name.split(|byte| *byte == 0).next().unwrap_or(name);
    let setup = find(0x63a2).unwrap_or_default();
    let codec = match name {
        b"V_VP8" => Codec::Vp8,
        b"V_VP9" => Codec::Vp9,
        b"V_AV1" => Codec::Av1,
        b"V_MPEG4/ISO/AVC" => Codec::H264,
        b"A_OPUS" => Codec::Opus,
        b"A_VORBIS" => Codec::Vorbis,
        b"A_FLAC" => Codec::Flac,
        b"A_MPEG/L3" => Codec::Mp3,
        name if name.starts_with(b"A_AAC") => Codec::Aac,
        b"A_PCM/FLOAT/IEEE" => Codec::Plain(plain::CODEC_ID_PCM_F32LE),
        _ => Codec::Unknown(*b"webm"),
    };
    let encrypted = find(0x6d80).is_some_and(|data| {
        Elements(data).any(|(_, data)| Elements(data).any(|(id, _)| id == 0x5035))
    });
    let mut track = Track::new(id, kind, if encrypted { Codec::Unknown(*b"encr") } else { codec });
    track.setup = match codec {
        Codec::Av1 => setup.get(4..).unwrap_or_default().into(),
        // The word "fLaC" and the head of the block come first.
        Codec::Flac => setup.get(8..42).unwrap_or_default().into(),
        Codec::Vp8 | Codec::Vp9 => Arc::new([]),
        Codec::Vorbis => crate::sound::vorbis_heads(setup)?,
        _ => setup.into(),
    };
    if let Some(video) = find(0xe0) {
        for (id, inside) in Elements(video) {
            match id {
                0xb0 => track.width = u32::try_from(number(inside)).unwrap_or(0),
                0xba => track.height = u32::try_from(number(inside)).unwrap_or(0),
                0x55b0 => {
                    for (id, inside) in Elements(inside) {
                        match (id, number(inside)) {
                            (0x55b1, matrix) => track.colour.matrix = Matrix::from_number(matrix),
                            (0x55b9, 1) => track.colour.full = Some(false),
                            (0x55b9, 2) => track.colour.full = Some(true),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(audio) = find(0xe1) {
        (track.rate, track.channels) = (8000, 1);
        for (id, inside) in Elements(audio) {
            match id {
                0xb5 => track.rate = float(inside).map_or(0, |rate| rate as u32),
                0x9f => track.channels = u16::try_from(number(inside)).unwrap_or(0),
                _ => {}
            }
        }
    }
    let each =
        find(0x23e383).map(|data| Micros::try_from(number(data) / 1000).unwrap_or(0).min(LONGEST));
    // A run-up longer than a second makes no sense.
    let delay = find(0x56aa).map_or(0, |data| {
        Micros::try_from(number(data) / 1000).unwrap_or(0).min(crate::track::SECOND)
    });
    Some(Lane { track, delay, each: each.filter(|each| *each > 0), last: 0, waiting: None })
}

/// Splits a block into its packets. Small ones can share a block.
fn laced(data: &[u8], how: u8) -> Option<Vec<&[u8]>> {
    if how == 0 {
        return Some(vec![data]);
    }
    let (count, mut rest) = data.split_first()?;
    let count = usize::from(*count) + 1;
    let mut sizes = Vec::with_capacity(count);
    match how {
        // As Ogg does it: bytes of 255 up to the first smaller one.
        1 => {
            for _ in 1..count {
                let mut size = 0;
                loop {
                    let (byte, next) = rest.split_first()?;
                    rest = next;
                    size += usize::from(*byte);
                    if *byte != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        // Each one as the difference to the one before.
        3 => {
            let mut now = 0_i64;
            for index in 1..count {
                let (number, long) = size(rest)?;
                let number = i64::try_from(number?).ok()?;
                rest = &rest[long..];
                now = if index == 1 { number } else { now + number - ((1 << (7 * long - 1)) - 1) };
                sizes.push(usize::try_from(now).ok()?);
            }
        }
        // All the same.
        _ => {
            if rest.len() % count != 0 || rest.is_empty() {
                return None;
            }
            return Some(rest.chunks(rest.len() / count).collect());
        }
    }
    let mut frames = Vec::with_capacity(count);
    for size in sizes {
        let (frame, next) = rest.split_at_checked(size)?;
        rest = next;
        frames.push(frame);
    }
    frames.push(rest);
    Some(frames)
}

/// How long a packet of Opus is. It says so in its first two bytes (RFC 6716, section 3.1).
pub(crate) fn opus_length(packet: &[u8]) -> Option<Micros> {
    let first = *packet.first()?;
    let kind = first >> 3;
    let each = match kind {
        0..12 => [10_000, 20_000, 40_000, 60_000][usize::from(kind % 4)],
        12..16 => [10_000, 20_000][usize::from(kind % 2)],
        _ => [2_500, 5_000, 10_000, 20_000][usize::from(kind % 4)],
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => i64::from(packet.get(1)? & 63),
    };
    Some(each * count).filter(|length| *length <= 120_000)
}

pub(crate) fn is_one(data: &[u8]) -> bool {
    id(data).is_some_and(|(id, _)| id == EBML)
}
