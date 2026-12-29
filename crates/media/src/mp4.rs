//! Reads MP4 files, whole ones and the kind that comes in pieces.
//!
//! An MP4 file is made of boxes with a name and a size. `moov` says what is inside, `mdat` holds the
//! packets. In a file in pieces (a "fragmented" one), a `moof` in front of each `mdat` lists its packets.
//! ISO/IEC 14496-12 has the rules.

use std::collections::VecDeque;
use std::sync::Arc;

use symphonia::core::codecs::audio::well_known as plain;

use crate::buffer::{Buffer, MOST_HEADER};
use crate::bytes::Bytes;
use crate::track::{Broken, Codec, Colour, Head, Kind, Matrix, Micros, Packet, Track, micros};

/// Three days of video with 60 pictures each second have fewer.
const MOST_SAMPLES: usize = 16_000_000;
const MOST_IN_RUN: u32 = 200_000;
const MOST_TRACKS: usize = 64;
/// H.264 never shows a picture more than 16 pictures after it was unpacked.
const FURTHEST: usize = 17;

pub(crate) type Name = [u8; 4];

/// The boxes inside of another one. Stops at the first one that doesn't fit.
struct Boxes<'a>(Bytes<'a>);

impl<'a> Iterator for Boxes<'a> {
    type Item = (Name, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let size = self.0.u32()?;
        let name = self.0.four()?;
        let inside = match size {
            0 => self.0.left(),
            1 => usize::try_from(self.0.u64()?.checked_sub(16)?).ok()?,
            _ => usize::try_from(size.checked_sub(8)?).ok()?,
        };
        Some((name, self.0.take(inside)?))
    }
}

fn boxes(data: &[u8]) -> Boxes<'_> {
    Boxes(Bytes::new(data))
}

fn find<'a>(data: &'a [u8], path: &[&Name]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, wanted| {
        boxes(data).find(|(name, _)| name == *wanted).map(|(_, inside)| inside)
    })
}

/// The size of a box and of its header, from its first bytes. A size of `None` means up to the end.
pub(crate) fn header(data: &[u8]) -> Option<(Name, Option<u64>, u64)> {
    let mut bytes = Bytes::new(data);
    let size = bytes.u32()?;
    let name = bytes.four()?;
    Some(match size {
        0 => (name, None, 8),
        1 => (name, Some(bytes.u64()?), 16),
        _ => (name, Some(size.into()), 8),
    })
}

/// One packet, as the tables list it. Times are in the clock of the track.
#[derive(Clone, Copy, Debug)]
struct Sample {
    at: u64,
    size: u32,
    unpack_at: i64,
    /// How much later than `unpack_at` it is shown.
    later: i32,
    length: u32,
    key: bool,
}

/// What a file leaves out in each `moof`.
#[derive(Clone, Copy, Debug, Default)]
struct Defaults {
    length: u32,
    size: u32,
    flags: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub track: u64,
    kind: Kind,
    scale: u32,
    /// Where the video starts in the clock of the track.
    skip: i64,
    /// How long nothing is shown at the start.
    wait: Micros,
    samples: Vec<Sample>,
    defaults: Defaults,
    /// The time after the last piece, for pieces that don't say when they start.
    next: i64,
}

/// Where a packet is, and the packet without its content.
pub(crate) struct Place {
    pub at: u64,
    pub size: u32,
    pub packet: Packet,
}

impl Table {
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    fn time(&self, count: i64) -> Micros {
        micros(count.saturating_sub(self.skip), self.scale) + self.wait
    }

    fn shown(&self, sample: &Sample) -> Micros {
        self.time(sample.unpack_at.saturating_add(sample.later.into()))
    }

    fn place_of(&self, sample: &Sample, rest_from: Micros) -> Place {
        let packet = Packet {
            track: self.track,
            at: self.shown(sample),
            unpack_at: self.time(sample.unpack_at),
            length: micros(sample.length.into(), self.scale),
            key: sample.key,
            rest_from,
            most: None,
            data: Arc::new([]),
            setup: None,
        };
        Place { at: sample.at, size: sample.size, packet }
    }

    pub fn place(&self, index: usize) -> Option<Place> {
        let sample = self.samples.get(index)?;
        let rest = self.samples[index + 1..].iter().take(FURTHEST);
        let rest_from = rest.map(|sample| self.shown(sample)).min().unwrap_or(Micros::MAX);
        Some(self.place_of(sample, rest_from))
    }

    /// The last packet at or before `time` that can be unpacked without the ones before it.
    pub fn start_for(&self, time: Micros) -> usize {
        let past = self.samples.partition_point(|sample| self.time(sample.unpack_at) <= time);
        let mut best = 0;
        // Packets that are unpacked early can be shown late, so look at when they are shown, too.
        for (index, sample) in self.samples[..past].iter().enumerate().rev() {
            if sample.key {
                best = index;
                if self.shown(sample) <= time {
                    break;
                }
            }
        }
        best
    }

    /// Which time a part of the file covers, if any packet is wholly inside of it.
    pub fn covered(&self, part: std::ops::Range<u64>) -> Option<(Micros, Micros)> {
        let first = self.samples.partition_point(|sample| sample.at < part.start);
        let end = self
            .samples
            .partition_point(|sample| sample.at.saturating_add(sample.size.into()) <= part.end);
        let (first, last) = (self.samples.get(first)?, self.samples.get(end.checked_sub(1)?)?);
        let end = self.time(last.unpack_at.saturating_add(last.length.into()));
        Some((self.time(first.unpack_at), end)).filter(|(start, end)| start < end)
    }

    fn end(&self) -> Micros {
        self.samples
            .last()
            .map_or(0, |last| self.time(last.unpack_at.saturating_add(last.length.into())))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Moov {
    pub head: Head,
    pub tables: Vec<Table>,
    /// The packets are listed in `moof` boxes and not here.
    pub in_pieces: bool,
}

pub(crate) fn moov(data: &[u8]) -> Result<Moov, Broken> {
    let mut head = Head::default();
    let mut tables = Vec::new();
    let movie = find(data, &[b"mvhd"]).and_then(clock);
    let extends = find(data, &[b"mvex"]);
    for (_, inside) in boxes(data).filter(|(name, _)| name == b"trak").take(MOST_TRACKS) {
        let Some((track, mut table)) = trak(inside, movie.map_or(1000, |(scale, _)| scale))? else {
            continue;
        };
        if let Some(extends) = extends {
            table.defaults = defaults(extends, track.id).unwrap_or_default();
        }
        head.tracks.push(track);
        tables.push(table);
    }
    let in_pieces = extends.is_some() && tables.iter().all(|table| table.samples.is_empty());
    let said = movie.filter(|(_, length)| *length > 0).map(|(scale, length)| micros(length, scale));
    let fragments = extends.and_then(|extends| find(extends, &[b"mehd"])).and_then(|data| {
        let mut bytes = Bytes::new(data);
        let version = bytes.u8()?;
        bytes.skip(3)?;
        let length = i64::try_from(bytes.long_or_short(version)?).ok()?;
        Some(micros(length, movie?.0))
    });
    head.length = if in_pieces {
        fragments.or(said)
    } else {
        let packets = tables.iter().map(Table::end).max().filter(|end| *end > 0);
        said.or(packets)
    };
    Ok(Moov { head, tables, in_pieces })
}

/// The ticks each second and the length, from `mvhd` and `mdhd`.
fn clock(data: &[u8]) -> Option<(u32, i64)> {
    let mut bytes = Bytes::new(data);
    let version = bytes.u8()?;
    bytes.skip(if version == 1 { 19 } else { 11 })?;
    let scale = bytes.u32().filter(|scale| *scale > 0)?;
    let length = bytes.long_or_short(version)?;
    // All ones mean that nobody knows.
    let unknown = if version == 1 { u64::MAX } else { u32::MAX.into() };
    let length = if length == unknown { 0 } else { i64::try_from(length).unwrap_or(0) };
    Some((scale, length))
}

fn defaults(extends: &[u8], id: u64) -> Option<Defaults> {
    boxes(extends).filter(|(name, _)| name == b"trex").find_map(|(_, data)| {
        let mut bytes = Bytes::new(data);
        bytes.skip(4)?;
        let track = u64::from(bytes.u32()?);
        bytes.skip(4)?;
        let defaults = Defaults { length: bytes.u32()?, size: bytes.u32()?, flags: bytes.u32()? };
        (track == id).then_some(defaults)
    })
}

fn trak(data: &[u8], movie_scale: u32) -> Result<Option<(Track, Table)>, Broken> {
    let kind =
        find(data, &[b"mdia", b"hdlr"]).and_then(|data| data.get(8..12)).and_then(
            |kind| match kind {
                b"vide" => Some(Kind::Picture),
                b"soun" => Some(Kind::Sound),
                _ => None,
            },
        );
    let Some(kind) = kind else { return Ok(None) };
    let (id, quarter_turns) =
        find(data, &[b"tkhd"]).and_then(tkhd).ok_or(Broken::File("a track without a name"))?;
    let (scale, _) = find(data, &[b"mdia", b"mdhd"])
        .and_then(clock)
        .ok_or(Broken::File("a track without a clock"))?;
    let list =
        find(data, &[b"mdia", b"minf", b"stbl"]).ok_or(Broken::File("a track without a list"))?;
    let mut track = find(list, &[b"stsd"])
        .and_then(|data| entry(data, id, kind))
        .unwrap_or_else(|| Track::new(id, kind, Codec::Unknown(*b"    ")));
    track.quarter_turns = quarter_turns;
    if track.rate == 0 && kind == Kind::Sound {
        track.rate = scale;
    }
    let (skip, wait) =
        find(data, &[b"edts", b"elst"]).and_then(|data| edits(data, movie_scale)).unwrap_or((0, 0));
    let samples = if track.codec.is_known() { samples(list, kind)? } else { Vec::new() };
    let table = Table {
        track: id,
        kind,
        scale,
        skip,
        wait,
        samples,
        defaults: Defaults::default(),
        next: 0,
    };
    Ok(Some((track, table)))
}

/// The number of a track, and how it is turned.
fn tkhd(data: &[u8]) -> Option<(u64, u8)> {
    let mut bytes = Bytes::new(data);
    let version = bytes.u8()?;
    bytes.skip(if version == 1 { 19 } else { 11 })?;
    let id = bytes.u32()?;
    bytes.skip(if version == 1 { 12 } else { 8 } + 16)?;
    let [a, b, _, c, d] = [bytes.i32()?, bytes.i32()?, bytes.i32()?, bytes.i32()?, bytes.i32()?];
    let turns = match (a.signum(), b.signum(), c.signum(), d.signum()) {
        (0, 1, -1, 0) => 1,
        (-1, 0, 0, -1) => 2,
        (0, -1, 1, 0) => 3,
        _ => 0,
    };
    Some((id.into(), turns))
}

/// Where the track starts, and how long to wait before it. Files use this to cut off the silence that
/// an encoder puts in front of sound.
fn edits(data: &[u8], movie_scale: u32) -> Option<(i64, Micros)> {
    let mut bytes = Bytes::new(data);
    let version = bytes.u8()?;
    bytes.skip(3)?;
    let mut wait = 0;
    for _ in 0..bytes.u32()?.min(16) {
        let length = bytes.long_or_short(version)?;
        let start = if version == 1 { bytes.i64()? } else { bytes.i32()?.into() };
        bytes.skip(4)?;
        if start >= 0 {
            return Some((start, wait));
        }
        wait += micros(i64::try_from(length).ok()?, movie_scale);
    }
    None
}

fn entry(data: &[u8], id: u64, kind: Kind) -> Option<Track> {
    let (name, data) = boxes(data.get(8..)?).next()?;
    match kind {
        Kind::Picture => picture_entry(name, data, id),
        Kind::Sound => sound_entry(name, data, id),
    }
}

fn picture_entry(name: Name, data: &[u8], id: u64) -> Option<Track> {
    let mut bytes = Bytes::new(data);
    bytes.skip(24)?;
    let (width, height) = (bytes.u16()?, bytes.u16()?);
    bytes.skip(50)?;
    let inside = bytes.rest();
    let (codec, setup) = match &name {
        b"avc1" | b"avc3" => (Codec::H264, find(inside, &[b"avcC"])?),
        b"vp08" => (Codec::Vp8, &[][..]),
        b"vp09" => (Codec::Vp9, find(inside, &[b"vpcC"]).unwrap_or_default()),
        b"av01" => (
            Codec::Av1,
            find(inside, &[b"av1C"]).and_then(|data| data.get(4..)).unwrap_or_default(),
        ),
        _ => (Codec::Unknown(name), &[][..]),
    };
    let mut track = Track::new(id, Kind::Picture, codec);
    track.setup = setup.into();
    track.width = width.into();
    track.height = height.into();
    track.colour = find(inside, &[b"colr"]).and_then(colr).unwrap_or_default();
    if codec == Codec::Vp9 {
        track.colour = track.colour.or(vpcc(setup).unwrap_or_default());
        track.setup = Arc::new([]);
    }
    Some(track)
}

fn colr(data: &[u8]) -> Option<Colour> {
    let mut bytes = Bytes::new(data);
    let kind = bytes.four()?;
    if &kind != b"nclx" && &kind != b"nclc" {
        return None;
    }
    bytes.skip(4)?;
    let matrix = Matrix::from_number(bytes.u16()?.into());
    let full = if &kind == b"nclx" { bytes.u8().map(|byte| byte & 0x80 != 0) } else { None };
    Some(Colour { matrix, full })
}

fn vpcc(data: &[u8]) -> Option<Colour> {
    let mut bytes = Bytes::new(data);
    bytes.skip(6)?;
    let full = bytes.u8()? & 1 != 0;
    bytes.skip(2)?;
    Some(Colour { matrix: Matrix::from_number(bytes.u8()?.into()), full: Some(full) })
}

fn sound_entry(name: Name, data: &[u8], id: u64) -> Option<Track> {
    let mut bytes = Bytes::new(data);
    bytes.skip(8)?;
    let version = bytes.u16()?;
    bytes.skip(6)?;
    let channels = bytes.u16()?;
    bytes.skip(6)?;
    let rate = bytes.u32()? >> 16;
    match version {
        1 => bytes.skip(16)?,
        2 => bytes.skip(36)?,
        _ => {}
    }
    let inside = bytes.rest();
    let mut setup: Arc<[u8]> = Arc::new([]);
    let codec = match &name {
        b"mp4a" => {
            let esds = find(inside, &[b"esds"]).or_else(|| find(inside, &[b"wave", b"esds"]))?;
            let (kind, config) = descriptor(esds.get(4..)?)?;
            setup = config.into();
            match kind {
                0x40 | 0x66..=0x68 => Codec::Aac,
                0x69 | 0x6b => Codec::Mp3,
                _ => Codec::Unknown(name),
            }
        }
        b".mp3" => Codec::Mp3,
        b"Opus" => {
            setup = opus_head(find(inside, &[b"dOps"])?)?.into();
            Codec::Opus
        }
        b"fLaC" => {
            // Four bytes of the box, and four in front of the block that the decoder wants.
            setup = find(inside, &[b"dfLa"])?.get(8..42)?.into();
            Codec::Flac
        }
        b"ulaw" => Codec::Plain(plain::CODEC_ID_PCM_MULAW),
        b"alaw" => Codec::Plain(plain::CODEC_ID_PCM_ALAW),
        _ => Codec::Unknown(name),
    };
    let mut track = Track::new(id, Kind::Sound, codec);
    track.setup = setup;
    track.rate = rate;
    track.channels = channels;
    Some(track)
}

/// MP4 keeps what Opus needs in another order than all other files.
fn opus_head(data: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Bytes::new(data);
    bytes.skip(1)?;
    let channels = bytes.u8()?;
    let (delay, rate, gain) = (bytes.u16()?, bytes.u32()?, bytes.u16()?);
    let mut head = b"OpusHead\x01".to_vec();
    head.push(channels);
    head.extend(delay.to_le_bytes());
    head.extend(rate.to_le_bytes());
    head.extend(gain.to_le_bytes());
    head.extend(bytes.rest());
    Some(head)
}

/// Which codec, and its setup, from the nested descriptors of MPEG-4.
fn descriptor(data: &[u8]) -> Option<(u8, &[u8])> {
    fn next<'a>(bytes: &mut Bytes<'a>) -> Option<(u8, &'a [u8])> {
        let tag = bytes.u8()?;
        let mut size = 0_usize;
        for _ in 0..4 {
            let byte = bytes.u8()?;
            size = (size << 7) | usize::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                break;
            }
        }
        // Some files claim more than they have.
        let size = size.min(bytes.left());
        Some((tag, bytes.take(size)?))
    }
    let (tag, inside) = next(&mut Bytes::new(data))?;
    if tag != 3 {
        return None;
    }
    let mut bytes = Bytes::new(inside);
    bytes.skip(2)?;
    let flags = bytes.u8()?;
    if flags & 0x80 != 0 {
        bytes.skip(2)?;
    }
    if flags & 0x40 != 0 {
        let length = bytes.u8()?;
        bytes.skip(length.into())?;
    }
    if flags & 0x20 != 0 {
        bytes.skip(2)?;
    }
    let (tag, inside) = next(&mut bytes)?;
    if tag != 4 {
        return None;
    }
    let mut bytes = Bytes::new(inside);
    let kind = bytes.u8()?;
    bytes.skip(12)?;
    let config =
        next(&mut bytes).filter(|(tag, _)| *tag == 5).map_or(&[][..], |(_, config)| config);
    Some((kind, config))
}

fn list<'a>(data: &'a [u8], name: &Name) -> Option<(u8, u32, Bytes<'a>)> {
    let mut bytes = Bytes::new(find(data, &[name])?);
    let version = bytes.u8()?;
    bytes.skip(3)?;
    let count = bytes.u32()?;
    Some((version, count, bytes))
}

fn samples(tables: &[u8], kind: Kind) -> Result<Vec<Sample>, Broken> {
    let sizes = sizes(tables)?;
    let mut samples: Vec<Sample> = Vec::with_capacity(sizes.len());
    let broken = Broken::File("a broken list of packets");
    if sizes.is_empty() {
        return Ok(samples);
    }

    // Packets lie in chunks. One table has the place of each chunk, and another says how many packets the
    // chunks have, but only where that changes.
    let (wide, count, mut places) = match list(tables, b"stco") {
        Some((_, count, places)) => (false, count, places),
        None => list(tables, b"co64")
            .map(|(_, count, places)| (true, count, places))
            .ok_or(broken.clone())?,
    };
    let (_, groups, mut groups_left) = list(tables, b"stsc").ok_or(broken.clone())?;
    let mut group = |left: &mut u32| -> Option<(u32, u32)> {
        *left = left.checked_sub(1)?;
        let first = groups_left.u32()?;
        let each = groups_left.u32()?;
        groups_left.skip(4)?;
        Some((first, each))
    };
    let mut left = groups;
    let mut each = 0;
    let mut upcoming = group(&mut left);
    let mut sizes = sizes.into_iter().peekable();
    for chunk in 1..=count {
        let place = if wide { places.u64() } else { places.u32().map(u64::from) };
        let mut at = place.ok_or(broken.clone())?;
        while let Some((_, packets)) = upcoming.filter(|(first, _)| *first <= chunk) {
            each = packets;
            upcoming = group(&mut left);
        }
        for _ in 0..each {
            let Some(size) = sizes.next() else { break };
            samples.push(Sample {
                at,
                size,
                unpack_at: 0,
                later: 0,
                length: 0,
                key: kind == Kind::Sound,
            });
            at = at.checked_add(size.into()).ok_or(broken.clone())?;
        }
        if sizes.peek().is_none() {
            break;
        }
    }

    if let Some((_, runs, mut bytes)) = list(tables, b"stts") {
        let mut now = 0_i64;
        let mut rest = samples.iter_mut();
        'runs: for _ in 0..runs {
            let (Some(count), Some(length)) = (bytes.u32(), bytes.u32()) else { break };
            for _ in 0..count {
                let Some(sample) = rest.next() else { break 'runs };
                sample.unpack_at = now;
                sample.length = length;
                now = now.saturating_add(length.into());
            }
        }
    }
    if let Some((_, runs, mut bytes)) = list(tables, b"ctts") {
        let mut rest = samples.iter_mut();
        'later: for _ in 0..runs {
            let (Some(count), Some(later)) = (bytes.u32(), bytes.i32()) else { break };
            for _ in 0..count {
                let Some(sample) = rest.next() else { break 'later };
                sample.later = later;
            }
        }
    }
    match list(tables, b"stss") {
        Some((_, count, mut keys)) => {
            for _ in 0..count {
                let Some(key) = keys.u32() else { break };
                if let Some(sample) =
                    (key as usize).checked_sub(1).and_then(|index| samples.get_mut(index))
                {
                    sample.key = true;
                }
            }
        }
        // Without this list, every one is.
        None => samples.iter_mut().for_each(|sample| sample.key = true),
    }
    Ok(samples)
}

fn sizes(tables: &[u8]) -> Result<Vec<u32>, Broken> {
    let broken = Broken::File("a broken list of sizes");
    if let Some((_, same, mut bytes)) = list(tables, b"stsz") {
        let count = bytes.u32().ok_or(broken.clone())? as usize;
        if count > MOST_SAMPLES || (same == 0 && bytes.left() / 4 < count) {
            return Err(broken);
        }
        return Ok(if same == 0 {
            (0..count).filter_map(|_| bytes.u32()).collect()
        } else {
            vec![same; count]
        });
    }
    let Some(data) = find(tables, &[b"stz2"]) else { return Ok(Vec::new()) };
    let mut bytes = Bytes::new(data);
    bytes.skip(4).ok_or(broken.clone())?;
    let bits = bytes.u32().ok_or(broken.clone())? & 0xff;
    let count = bytes.u32().ok_or(broken.clone())? as usize;
    if count > MOST_SAMPLES || bytes.left().saturating_mul(8) / (bits.max(1) as usize) < count {
        return Err(broken);
    }
    let data = bytes.rest();
    (0..count)
        .map(|index| match bits {
            4 => data
                .get(index / 2)
                .map(|byte| u32::from(if index % 2 == 0 { byte >> 4 } else { byte & 15 })),
            8 => data.get(index).map(|byte| u32::from(*byte)),
            16 => data
                .get(index * 2..index * 2 + 2)
                .map(|two| u32::from(two[0]) << 8 | u32::from(two[1])),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or(broken)
}

/// Reads the list of packets in one piece. `start` is where its box begins in the file.
fn moof(data: &[u8], start: u64, tables: &mut [Table]) -> Result<Vec<Place>, Broken> {
    let mut places = Vec::new();
    let mut end = start;
    for (_, traf) in boxes(data).filter(|(name, _)| name == b"traf") {
        end = piece(traf, start, end, tables, &mut places).ok_or(Broken::File("a broken piece"))?;
    }
    places.sort_by_key(|place| place.at);
    Ok(places)
}

fn piece(
    traf: &[u8],
    start: u64,
    previous: u64,
    tables: &mut [Table],
    places: &mut Vec<Place>,
) -> Option<u64> {
    let mut bytes = Bytes::new(find(traf, &[b"tfhd"])?);
    let flags = bytes.u32()?;
    let id = u64::from(bytes.u32()?);
    // A track that `moov` left out, or that we can't play.
    let Some(table) = tables.iter_mut().find(|table| table.track == id) else {
        return Some(previous);
    };
    let mut base = if flags & 0x2_0000 != 0 { start } else { previous };
    if flags & 1 != 0 {
        base = bytes.u64()?;
    }
    if flags & 2 != 0 {
        bytes.skip(4)?;
    }
    let mut defaults = table.defaults;
    if flags & 8 != 0 {
        defaults.length = bytes.u32()?;
    }
    if flags & 0x10 != 0 {
        defaults.size = bytes.u32()?;
    }
    if flags & 0x20 != 0 {
        defaults.flags = bytes.u32()?;
    }
    if let Some(data) = find(traf, &[b"tfdt"]) {
        let mut bytes = Bytes::new(data);
        let version = bytes.u8()?;
        bytes.skip(3)?;
        table.next = i64::try_from(bytes.long_or_short(version)?).ok()?;
    }

    let mut samples = Vec::new();
    let mut at = base;
    for (_, run) in boxes(traf).filter(|(name, _)| name == b"trun") {
        let mut bytes = Bytes::new(run);
        let flags = bytes.u32()?;
        let count = bytes.u32().filter(|count| *count <= MOST_IN_RUN)?;
        if flags & 1 != 0 {
            at = base.checked_add_signed(bytes.i32()?.into())?;
        }
        let first = if flags & 4 != 0 { Some(bytes.u32()?) } else { None };
        for index in 0..count {
            let length = if flags & 0x100 != 0 { bytes.u32()? } else { defaults.length };
            let size = if flags & 0x200 != 0 { bytes.u32()? } else { defaults.size };
            let mut about = if flags & 0x400 != 0 { bytes.u32()? } else { defaults.flags };
            if let Some(first) = first.filter(|_| index == 0) {
                about = first;
            }
            // Old files call it unsigned, but no real one is this large.
            let later = if flags & 0x800 != 0 { bytes.i32()? } else { 0 };
            let key = table.kind == Kind::Sound || about & 0x1_0000 == 0;
            samples.push(Sample { at, size, unpack_at: table.next, later, length, key });
            at = at.checked_add(size.into())?;
            table.next = table.next.saturating_add(length.into());
        }
    }

    // The next piece starts later than everything in this one. Only a piece with a single picture can't
    // tell whether another picture has to go first.
    let mut rest_from = match &samples[..] {
        [only] if only.later != 0 => table.time(only.unpack_at),
        _ => Micros::MAX,
    };
    let table = &*table;
    let from = places.len();
    for sample in samples.iter().rev() {
        places.push(table.place_of(sample, rest_from));
        rest_from = rest_from.min(table.shown(sample));
    }
    places[from..].reverse();
    Some(at)
}

/// Where the pieces of a file start, and when it ends, from its `sidx` box. `after` is where that box ends.
fn index(data: &[u8], after: u64) -> Option<(Vec<(Micros, u64)>, Micros)> {
    let mut bytes = Bytes::new(data);
    let version = bytes.u8()?;
    bytes.skip(7)?;
    let scale = bytes.u32()?;
    let mut now = i64::try_from(bytes.long_or_short(version)?).ok()?;
    let mut at = after.checked_add(bytes.long_or_short(version)?)?;
    bytes.skip(2)?;
    let mut pieces = Vec::new();
    for _ in 0..bytes.u16()? {
        let size = bytes.u32()?;
        let length = bytes.u32()?;
        bytes.skip(4)?;
        if size & 0x8000_0000 != 0 {
            // An index of indexes. Files for the web don't have one.
            return None;
        }
        pieces.push((micros(now, scale), at));
        now = now.checked_add(length.into())?;
        at = at.checked_add(size.into())?;
    }
    Some((pieces, micros(now, scale)))
}

/// What comes out of a file that arrives bit by bit.
#[derive(Clone, Debug)]
pub enum Piece {
    Head(Head),
    Packet(Packet),
}

/// Reads an MP4 file in pieces while it arrives.
#[derive(Default)]
pub(crate) struct Stream {
    buffer: Buffer,
    moov: Option<Moov>,
    /// The packets of the current piece that didn't arrive yet, in the order in which they do.
    expected: VecDeque<Place>,
    /// Where the `mdat` box that we are in ends.
    inside: Option<u64>,
    /// Where the pieces start, if the file has a list of them.
    pub index: Vec<(Micros, u64)>,
    /// When the last of them ends.
    pub length: Option<Micros>,
    /// The same for the pieces that were here already.
    pub seen: Vec<(Micros, u64)>,
}

impl Stream {
    /// Goes on with a file whose head was read already.
    pub fn after(moov: Moov, at: u64) -> Self {
        let mut stream = Self { moov: Some(moov), ..Self::default() };
        stream.buffer.jump(at);
        stream
    }

    /// The next bytes come from another place, where a box starts.
    pub fn jump(&mut self, at: u64) {
        self.buffer.jump(at);
        self.expected.clear();
        self.inside = None;
    }

    /// Nothing is left half read.
    pub fn is_between(&self) -> bool {
        self.buffer.unread().is_empty() && self.inside.is_none() && !self.buffer.is_skipping()
    }

    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<Piece>) -> Result<(), Broken> {
        self.buffer.push(bytes);
        while !self.buffer.is_skipping() {
            let goes_on = if let Some(end) = self.inside {
                self.packets(end, out)
            } else {
                self.next_box(out)?
            };
            if !goes_on {
                break;
            }
        }
        if self.buffer.len() as u64 > 4 * MOST_HEADER {
            return Err(Broken::File("a piece that is too large"));
        }
        Ok(())
    }

    /// Takes out the packets that are here. `false` once more has to arrive.
    fn packets(&mut self, end: u64, out: &mut Vec<Piece>) -> bool {
        while let Some(place) = self.expected.front() {
            let at = self.buffer.at();
            if place.at < at || place.at >= end {
                // Outside of this box. Players agree to leave such packets out.
                if place.at >= end {
                    break;
                }
                self.expected.pop_front();
                continue;
            }
            // Fits, because the box could hold it.
            let Some(before) = usize::try_from(place.at - at).ok() else { return false };
            let Some(data) =
                self.buffer.unread().get(before..).and_then(|data| data.get(..place.size as usize))
            else {
                return false;
            };
            let data = Arc::from(data);
            let through = before as u64 + u64::from(place.size);
            if let Some(place) = self.expected.pop_front() {
                out.push(Piece::Packet(Packet { data, ..place.packet }));
            }
            self.buffer.skip(through);
        }
        let rest = end.saturating_sub(self.buffer.at());
        self.inside = None;
        self.buffer.skip(rest);
        true
    }

    fn next_box(&mut self, out: &mut Vec<Piece>) -> Result<bool, Broken> {
        let Some((name, size, head)) = header(self.buffer.unread()) else { return Ok(false) };
        if !name.iter().all(|byte| (0x20..0x7f).contains(byte) || *byte == 0xa9) {
            return Err(Broken::File("not an MP4 file"));
        }
        let at = self.buffer.at();
        let end = size
            .map_or(Some(u64::MAX), |size| at.checked_add(size))
            .ok_or(Broken::File("a broken box"))?;
        if size.is_some_and(|size| size < head) {
            return Err(Broken::File("a broken box"));
        }
        match &name {
            b"mdat" => {
                self.inside = Some(end);
                self.buffer.skip(head);
            }
            b"moov" | b"moof" | b"sidx" => {
                let size = size
                    .filter(|size| *size <= MOST_HEADER)
                    .ok_or(Broken::File("a header that is too large"))?;
                let Some(data) = self.buffer.unread().get(..size as usize) else {
                    return Ok(false);
                };
                let data = &data[head as usize..];
                match &name {
                    b"moov" => {
                        let moov = moov(data)?;
                        out.push(Piece::Head(moov.head.clone()));
                        self.moov = Some(moov);
                        self.expected.clear();
                    }
                    b"moof" => {
                        let moov =
                            self.moov.as_mut().ok_or(Broken::File("a piece before the head"))?;
                        self.expected = moof(data, at, &mut moov.tables)?.into();
                        let first = self.expected.iter().map(|place| place.packet.at).min();
                        if let Some(first) = first
                            && self
                                .seen
                                .last()
                                .is_none_or(|(time, seen)| *time < first && *seen < at)
                        {
                            self.seen.push((first, at));
                        }
                    }
                    _ => {
                        if let Some((index, length)) = index(data, end) {
                            (self.index, self.length) = (index, Some(length));
                        }
                    }
                }
                self.buffer.skip(size);
            }
            _ => self.buffer.skip(size.unwrap_or(u64::MAX)),
        }
        Ok(true)
    }
}
