//! Opens a file of any kind that we know, and gives out its packets one after the other.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known as known;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::mp4::{self, Moov, Piece, Table};
use crate::resample::{Frame, RATE};
use crate::sound::Sound;
use crate::store::{Network, Reader, Store};
use crate::track::{Broken, Codec, Head, Kind, Micros, Packet, SECOND, Track};
use crate::webm;

pub(crate) enum Next {
    Packet(Packet),
    End,
    /// None is here now, but one might come.
    Later,
}

pub(crate) trait Feed: Send {
    fn next(&mut self, kind: Kind) -> Result<Next, Broken>;

    /// Goes on with the packets that are needed to show what is at `to`.
    fn seek(&mut self, to: Micros) -> Result<(), Broken>;
}

/// Tells which times of a file are here, from the bytes that are.
#[derive(Clone)]
pub(crate) enum Cover {
    Tables(Arc<Vec<Table>>),
    /// As good as it gets for files that don't have a list of everything.
    Even(Option<Micros>),
}

impl Cover {
    pub fn times(&self, parts: &[Range<u64>], size: Option<u64>) -> Vec<Range<Micros>> {
        let cover = |part: &Range<u64>| match self {
            Self::Tables(tables) => {
                let mut times = tables
                    .iter()
                    .filter(|table| table.len() > 0)
                    .map(|table| table.covered(part.clone()));
                let first = times.next()??;
                let (start, end) = times.try_fold(first, |(start, end), other| {
                    let other = other?;
                    Some((start.max(other.0), end.min(other.1)))
                })?;
                Some(start.max(0)..end)
            }
            Self::Even(length) => {
                let (length, size) =
                    (i128::from((*length)?), i128::from(size.filter(|size| *size > 0)?));
                let time = |at: u64| Micros::try_from(i128::from(at) * length / size).ok();
                Some(time(part.start)?..time(part.end)?)
            }
        };
        parts.iter().filter_map(cover).filter(|times| times.start < times.end).collect()
    }
}

pub(crate) struct Opened {
    pub head: Head,
    pub feed: Box<dyn Feed>,
    pub cover: Cover,
}

/// Reads the start of a file and finds out what it is.
pub(crate) fn open(store: &Arc<Store>) -> Result<Opened, Broken> {
    store.wait_for_start()?;
    let mut start = [0; 16];
    let mut here = 0;
    while here < start.len() {
        match store.read(here as u64, &mut start[here..])? {
            0 => break,
            count => here += count,
        }
    }
    let start = &start[..here];
    if webm::is_one(start) {
        return web(store);
    }
    if matches!(
        start.get(4..8),
        Some(
            b"ftyp" | b"styp" | b"moov" | b"moof" | b"mdat" | b"free" | b"skip" | b"wide" | b"sidx"
        )
    ) {
        return movie(store);
    }
    let mut at = 0;
    if start.starts_with(b"ID3") {
        // A title and a picture of the cover come first.
        let size = start.get(6..10).ok_or(Broken::Unknown)?;
        at = 10 + size.iter().fold(0, |size, byte| (size << 7) | u64::from(byte & 0x7f));
    }
    let mut mark = [0; 8];
    if store.read_exact(at, &mut mark).is_ok() && Adts::frame(&mark).is_some() {
        return adts(store, at);
    }
    other(store)
}

/// The track of each kind that we play.
fn chosen(head: &Head) -> Result<[Option<u64>; 2], Broken> {
    let ids = [Kind::Picture, Kind::Sound].map(|kind| head.first(kind).map(|track| track.id));
    if ids == [None, None] { Err(Broken::Unknown) } else { Ok(ids) }
}

// Whole MP4 files.

struct Tables {
    store: Arc<Store>,
    tables: Arc<Vec<Table>>,
    /// Which table, and which packet in it is next. For pictures and sound.
    next: [Option<(usize, usize)>; 2],
}

fn movie(store: &Arc<Store>) -> Result<Opened, Broken> {
    let mut at = 0;
    loop {
        let mut start = [0; 16];
        // Some boxes at the end are only eight bytes long.
        if store.read_exact(at, &mut start).is_err() {
            store.read_exact(at, &mut start[..8])?;
        }
        let (name, size, head) = mp4::header(&start).ok_or(Broken::File("not an MP4 file"))?;
        let size = size.ok_or(Broken::File("a video without a head"))?;
        if size < head {
            return Err(Broken::File("a broken box"));
        }
        if &name == b"moov" {
            if size > crate::buffer::MOST_HEADER {
                return Err(Broken::File("a header that is too large"));
            }
            let mut data = vec![0; usize::try_from(size - head).unwrap_or(0)];
            store.read_exact(at + head, &mut data)?;
            let moov = mp4::moov(&data)?;
            return if moov.in_pieces {
                pieces(store, moov, at + size)
            } else {
                tables(store, moov)
            };
        }
        at = at.checked_add(size).ok_or(Broken::File("a broken box"))?;
    }
}

fn tables(store: &Arc<Store>, moov: Moov) -> Result<Opened, Broken> {
    let ids = chosen(&moov.head)?;
    let next =
        ids.map(|id| Some((moov.tables.iter().position(|table| Some(table.track) == id)?, 0)));
    let tables: Vec<Table> = moov.tables;
    let tables = Arc::new(tables);
    let cover = Cover::Tables(tables.clone());
    Ok(Opened {
        head: moov.head,
        feed: Box::new(Tables { store: store.clone(), tables, next }),
        cover,
    })
}

impl Feed for Tables {
    fn next(&mut self, kind: Kind) -> Result<Next, Broken> {
        let Some((table, index)) = &mut self.next[kind as usize] else { return Ok(Next::End) };
        let Some(place) = self.tables[*table].place(*index) else { return Ok(Next::End) };
        // The size comes from the file, so don't make room for more than the file has.
        if self.store.size().is_some_and(|size| place.at.saturating_add(place.size.into()) > size) {
            return Ok(Next::End);
        }
        let mut data = vec![0; place.size as usize];
        self.store.read_exact(place.at, &mut data)?;
        *index += 1;
        Ok(Next::Packet(Packet { data: data.into(), ..place.packet }))
    }

    fn seek(&mut self, to: Micros) -> Result<(), Broken> {
        for (kind, next) in self.next.iter_mut().enumerate() {
            if let Some((table, index)) = next {
                *index = self.tables[*table].start_for(to);
                if kind == Kind::Sound as usize {
                    // Sound decoders need a packet or two before they are right.
                    *index = index.saturating_sub(2);
                }
            }
        }
        Ok(())
    }
}

// MP4 files in pieces, and WebM files.

enum Stream {
    Mp4(mp4::Stream),
    WebM(webm::Stream),
}

impl Stream {
    fn push(&mut self, bytes: &[u8], out: &mut Vec<Piece>) -> Result<(), Broken> {
        match self {
            Self::Mp4(stream) => stream.push(bytes, out),
            Self::WebM(stream) => stream.push(bytes, out),
        }
    }

    fn jump(&mut self, at: u64) {
        match self {
            Self::Mp4(stream) => stream.jump(at),
            Self::WebM(stream) => stream.jump(at),
        }
    }
}

struct Pieces {
    store: Arc<Store>,
    stream: Stream,
    at: u64,
    /// Where the first piece starts.
    first: u64,
    ids: [Option<u64>; 2],
    queues: [VecDeque<Packet>; 2],
    ended: bool,
    room: Vec<u8>,
}

/// If one kind waits this long in front of the other, the other one has to be taken out first.
const MOST_QUEUED: Micros = 30 * SECOND;

fn pieces(store: &Arc<Store>, moov: Moov, at: u64) -> Result<Opened, Broken> {
    let mut head = moov.head.clone();
    let ids = chosen(&head)?;
    let stream = Stream::Mp4(mp4::Stream::after(moov, at));
    let mut feed = Pieces {
        store: store.clone(),
        stream,
        at,
        first: at,
        ids,
        queues: Default::default(),
        ended: false,
        room: vec![0; 64 << 10],
    };
    // Often only the list of pieces says how long the film is, and it comes next.
    let mut next = [0; 8];
    if head.length.is_none() && store.read_exact(at, &mut next).is_ok() && &next[4..] == b"sidx" {
        while !feed.ended && head.length.is_none() && feed.queues.iter().all(VecDeque::is_empty) {
            feed.read_more()?;
            let Stream::Mp4(stream) = &feed.stream else { break };
            head.length = stream.length;
        }
    }
    let cover = Cover::Even(head.length);
    Ok(Opened { head, feed: Box::new(feed), cover })
}

fn web(store: &Arc<Store>) -> Result<Opened, Broken> {
    let stream = Stream::WebM(webm::Stream::default());
    let mut feed = Pieces {
        store: store.clone(),
        stream,
        at: 0,
        first: 0,
        ids: [None; 2],
        queues: Default::default(),
        ended: false,
        room: vec![0; 64 << 10],
    };
    loop {
        let head = feed.read_more()?;
        if let Some(head) = head {
            return Ok(Opened { cover: Cover::Even(head.length), head, feed: Box::new(feed) });
        }
        if feed.ended {
            return Err(Broken::File("a video without a head"));
        }
    }
}

impl Pieces {
    /// Reads the next bytes. Returns the head if it was in there.
    fn read_more(&mut self) -> Result<Option<Head>, Broken> {
        let count = self.store.read(self.at, &mut self.room)?;
        let mut out = Vec::new();
        if count == 0 {
            self.ended = true;
            if let Stream::WebM(stream) = &mut self.stream {
                stream.flush(&mut out);
            }
        } else {
            self.at += count as u64;
            self.stream.push(&self.room[..count], &mut out)?;
        }
        let mut head = None;
        for piece in out {
            match piece {
                Piece::Head(new) => {
                    // Some live videos repeat it.
                    self.ids = chosen(&new)?;
                    head = Some(new);
                }
                Piece::Packet(packet) => {
                    if let Some(kind) = self.ids.iter().position(|id| *id == Some(packet.track)) {
                        self.queues[kind].push_back(packet);
                    }
                }
            }
        }
        Ok(head)
    }

    fn jump(&mut self, at: u64) {
        self.at = at;
        self.ended = false;
        self.stream.jump(at);
        self.queues.iter_mut().for_each(VecDeque::clear);
    }

    fn read_cues(&mut self) {
        let Stream::WebM(stream) = &mut self.stream else { return };
        let Some(at) =
            stream.cues_at.filter(|_| stream.cues.is_empty() && self.store.is_seekable())
        else {
            return;
        };
        let end = self.store.size().unwrap_or(u64::MAX).min(at.saturating_add(8 << 20));
        let mut data = vec![0; usize::try_from(end.saturating_sub(at)).unwrap_or(0).min(8 << 20)];
        let mut here = 0;
        while here < data.len() {
            match self.store.read(at + here as u64, &mut data[here..]) {
                Ok(count) if count > 0 => here += count,
                _ => break,
            }
        }
        stream.read_cues(&data[..here]);
        // If they weren't there, don't ask again.
        stream.cues_at = None;
    }
}

impl Feed for Pieces {
    fn next(&mut self, kind: Kind) -> Result<Next, Broken> {
        if self.ids[kind as usize].is_none() {
            return Ok(Next::End);
        }
        loop {
            if let Some(packet) = self.queues[kind as usize].pop_front() {
                return Ok(Next::Packet(packet));
            }
            if self.ended {
                return Ok(Next::End);
            }
            let other = &self.queues[1 - kind as usize];
            if let (Some(first), Some(last)) = (other.front(), other.back())
                && last.unpack_at - first.unpack_at > MOST_QUEUED
            {
                return Ok(Next::Later);
            }
            self.read_more()?;
        }
    }

    fn seek(&mut self, to: Micros) -> Result<(), Broken> {
        self.read_cues();
        let (known, seen) = match &self.stream {
            Stream::Mp4(stream) => (&stream.index, &stream.seen),
            Stream::WebM(stream) => (&stream.cues, &stream.seen),
        };
        let places = if known.is_empty() { seen } else { known };
        let places = &places[..places.partition_point(|(time, _)| *time <= to)];
        // The list has the time of unpacking for some files. If the first picture there comes later than
        // `to`, the right one is in the piece before.
        let mut before: Vec<u64> = places.iter().rev().take(3).map(|(_, at)| *at).collect();
        if places.len() < 3 {
            before.push(self.first);
        }
        for place in before {
            self.read_on_from(place, to)?;
            if self.queues[0].front().is_none_or(|packet| packet.at <= to) {
                break;
            }
        }
        Ok(())
    }
}

impl Pieces {
    /// Jumps to a piece and reads until `to` is there.
    fn read_on_from(&mut self, place: u64, to: Micros) -> Result<(), Broken> {
        self.jump(place);
        let video = self.ids[0].is_some();
        // Without a list this can be far too early. Read on until the time is reached, and keep only what
        // is needed to show it.
        loop {
            let pictures = &mut self.queues[0];
            if let Some(key) = pictures.iter().rposition(|packet| packet.key && packet.at <= to) {
                pictures.drain(..key);
            }
            let sound = &mut self.queues[1];
            let early = sound.partition_point(|packet| packet.end() < to - SECOND / 10);
            sound.drain(..early);
            let there = if video { &self.queues[0] } else { &self.queues[1] };
            if self.ended
                || there.back().is_some_and(|packet| packet.at.min(packet.unpack_at) >= to)
            {
                return Ok(());
            }
            self.read_more()?;
        }
    }
}

// AAC without a file around it, as radio stations send it.

struct Adts {
    store: Arc<Store>,
    first: u64,
    at: u64,
    count: i64,
    rate: u32,
    /// How many bytes a second takes.
    speed: f64,
}

impl Adts {
    /// The size of a packet, and its rate, from its first bytes.
    fn frame(data: &[u8]) -> Option<(usize, u32)> {
        let [0xff, second, third, fourth, fifth, sixth, ..] = *data else { return None };
        if second & 0xf6 != 0xf0 {
            return None;
        }
        let rate = *[
            96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
        ]
        .get(usize::from(third >> 2 & 15))?;
        let size =
            usize::from(fourth & 3) << 11 | usize::from(fifth) << 3 | usize::from(sixth >> 5);
        (size > 7).then_some((size, rate))
    }

    fn time(&self) -> Micros {
        crate::track::micros(self.count * 1024, self.rate)
    }
}

fn adts(store: &Arc<Store>, first: u64) -> Result<Opened, Broken> {
    let mut start = [0; 8];
    store.read_exact(first, &mut start)?;
    let (_, rate) = Adts::frame(&start).filter(|_| Codec::Aac.is_known()).ok_or(Broken::Unknown)?;
    let mut feed = Adts { store: store.clone(), first, at: first, count: 0, rate, speed: 0.0 };
    // The first second says how long the rest is.
    let mut packets = 0;
    while packets < 50 && matches!(feed.next(Kind::Sound), Ok(Next::Packet(_))) {
        packets += 1;
    }
    if packets == 0 {
        return Err(Broken::File("a broken AAC file"));
    }
    feed.speed = (feed.at - first) as f64 / (feed.time() as f64 / SECOND as f64);
    let length = store
        .size()
        .map(|size| (size.saturating_sub(first) as f64 / feed.speed * SECOND as f64) as Micros);
    (feed.at, feed.count) = (first, 0);
    let mut track = Track::new(1, Kind::Sound, Codec::Aac);
    track.rate = rate;
    track.channels = 2;
    Ok(Opened {
        head: Head { tracks: vec![track], length },
        feed: Box::new(feed),
        cover: Cover::Even(length),
    })
}

impl Feed for Adts {
    fn next(&mut self, kind: Kind) -> Result<Next, Broken> {
        if kind != Kind::Sound {
            return Ok(Next::End);
        }
        let mut lost = 0;
        loop {
            let mut start = [0; 8];
            match self.store.read_exact(self.at, &mut start) {
                Err(Broken::Lost) => return Ok(Next::End),
                other => other?,
            }
            let Some((size, _)) = Self::frame(&start) else {
                self.at += 1;
                lost += 1;
                if lost > 1 << 20 {
                    return Err(Broken::File("a broken AAC file"));
                }
                continue;
            };
            let mut data = vec![0; size];
            match self.store.read_exact(self.at, &mut data) {
                Err(Broken::Lost) => return Ok(Next::End),
                other => other?,
            }
            let at = self.time();
            self.at += size as u64;
            self.count += 1;
            return Ok(Next::Packet(Packet {
                track: 1,
                at,
                unpack_at: at,
                length: self.time() - at,
                key: true,
                rest_from: at,
                most: None,
                data: data.into(),
                setup: None,
            }));
        }
    }

    fn seek(&mut self, to: Micros) -> Result<(), Broken> {
        let seconds = to.max(0) as f64 / SECOND as f64;
        self.at = self.first + (seconds * self.speed) as u64;
        self.count = (seconds * f64::from(self.rate) / 1024.0) as i64;
        Ok(())
    }
}

// MP3, FLAC, Ogg and WAV files.

struct Other {
    reader: Box<dyn FormatReader>,
    track: u32,
    clock: TimeBase,
    ended: bool,
}

fn time(clock: TimeBase, at: Timestamp) -> Micros {
    Micros::try_from(clock.calc_time_saturating(at).as_micros().clamp(-(1 << 55), 1 << 55))
        .unwrap_or(0)
}

fn other(store: &Arc<Store>) -> Result<Opened, Broken> {
    let stream = MediaSourceStream::new(
        Box::new(Reader { store: store.clone(), at: 0 }),
        Default::default(),
    );
    let reader = symphonia::default::get_probe().probe(
        &Hint::new(),
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    );
    let reader = reader.map_err(|error| {
        log::debug!("Can't open a file: {error}");
        Broken::Unknown
    })?;
    let found = reader.default_track(TrackType::Audio).ok_or(Broken::Unknown)?;
    let Some(CodecParameters::Audio(params)) = &found.codec_params else {
        return Err(Broken::Unknown);
    };
    let codec = match params.codec {
        known::CODEC_ID_VORBIS => Codec::Vorbis,
        known::CODEC_ID_OPUS => Codec::Opus,
        known::CODEC_ID_MP1 | known::CODEC_ID_MP2 | known::CODEC_ID_MP3 => Codec::Mp3,
        known::CODEC_ID_FLAC => Codec::Flac,
        id => Codec::Plain(id),
    };
    let mut track = Track::new(found.id.into(), Kind::Sound, codec);
    track.setup = params.extra_data.as_deref().unwrap_or_default().into();
    track.rate = params.sample_rate.unwrap_or(0);
    track.channels =
        params.channels.as_ref().map_or(2, |channels| channels.count().try_into().unwrap_or(2));
    track.params = Some(Arc::new(params.clone()));
    let clock = found.time_base.ok_or(Broken::File("sound without a clock"))?;
    let length = found.duration.map(|length| clock.calc_duration_saturating(length).as_micros());
    let length = length
        .and_then(|length| Micros::try_from(length).ok())
        .filter(|length| *length > 0 && *length < 1 << 55);
    let feed = Other { track: found.id, clock, reader, ended: false };
    Ok(Opened {
        head: Head { tracks: vec![track], length },
        feed: Box::new(feed),
        cover: Cover::Even(length),
    })
}

impl Feed for Other {
    fn next(&mut self, kind: Kind) -> Result<Next, Broken> {
        if kind != Kind::Sound || self.ended {
            return Ok(Next::End);
        }
        loop {
            let packet = match self.reader.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.ended = true;
                    return Ok(Next::End);
                }
                Err(error) => return Err(why(&error)),
            };
            if packet.track_id != self.track {
                continue;
            }
            let at = time(self.clock, packet.pts);
            let span = |count: symphonia::core::units::Duration| {
                Micros::try_from(self.clock.calc_duration_saturating(count).as_micros())
                    .unwrap_or(0)
                    .min(60 * SECOND)
            };
            let most = span(packet.dur) + span(packet.trim_start);
            return Ok(Next::Packet(Packet {
                track: self.track.into(),
                at,
                unpack_at: at,
                length: most,
                key: true,
                rest_from: at,
                most: (packet.trim_end.get() > 0).then_some(most),
                data: packet.data.into(),
                setup: None,
            }));
        }
    }

    fn seek(&mut self, to: Micros) -> Result<(), Broken> {
        self.ended = false;
        let nanos = i128::from(to.max(0)) * 1000;
        let time = Time::try_from_nanos_i128(nanos).unwrap_or_default();
        let to = SeekTo::Time { time, track_id: Some(self.track) };
        match self.reader.seek(SeekMode::Coarse, to) {
            Ok(_) => Ok(()),
            Err(symphonia::core::errors::Error::SeekError(_)) => {
                // Behind the end.
                self.ended = true;
                Ok(())
            }
            Err(error) => Err(why(&error)),
        }
    }
}

fn why(error: &symphonia::core::errors::Error) -> Broken {
    if let symphonia::core::errors::Error::IoError(error) = error
        && let Some(broken) = error.get_ref().and_then(|error| error.downcast_ref::<Broken>())
    {
        return broken.clone();
    }
    log::debug!("Can't go on with a file: {error}");
    Broken::File("a broken sound file")
}

/// All the sound of a file.
pub struct Unpacked {
    pub frames: Vec<Frame>,
    /// Both sides are the same.
    pub is_mono: bool,
}

/// Unpacks the sound of a whole file at once, for websites that make music themselves.
pub fn unpack_all(data: &[u8]) -> Result<Unpacked, Broken> {
    /// Ten minutes, 230 MB.
    const MOST: usize = 600 * RATE as usize;
    struct Nowhere;
    impl Network for Nowhere {
        fn more(&self) {}
        fn enough(&self) {}
        fn from(&self, _: u64) {}
    }
    let store = Store::new(Box::new(Nowhere));
    store.set_size(data.len() as u64);
    store.put(data);
    store.end();
    let mut opened = open(&store)?;
    let mut voice = Sound::new(opened.head.first(Kind::Sound).ok_or(Broken::Unknown)?)?;
    voice.reset(0);
    let mut frames = Vec::new();
    while let Next::Packet(packet) = opened.feed.next(Kind::Sound)? {
        frames.extend(voice.unpack(&packet)?.frames);
        if frames.len() > MOST {
            return Err(Broken::File("too long"));
        }
    }
    let is_mono = frames.iter().all(|[left, right]| left == right);
    Ok(Unpacked { frames, is_mono })
}
