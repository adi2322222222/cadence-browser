//! What a website puts into a film by itself, piece by piece ("Media Source Extensions"). YouTube and
//! most other film websites load their films this way, so that they can change the quality in between.
//!
//! https://w3c.github.io/media-source/ has the rules, and the names of its steps are in the comments.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::feed::{Cover, Feed, Next, Opened};
use crate::mp4::{self, Piece};
use crate::track::{Broken, Head, Kind, Micros, Packet, SECOND, Track};
use crate::webm;

/// Gaps up to this long are played as if they weren't there. Sound and pictures never end at the same
/// moment, so most pieces have one.
const GAP: Micros = 150_000;
/// The first piece may start this much later than the place where someone wants to be.
const LATE_START: Micros = 500_000;
/// How many bytes a buffer holds. Websites hear when one is full, and wait.
const MOST_PICTURES: usize = 80 << 20;
const MOST_SOUND: usize = 12 << 20;
/// What stays in front of the place that is played, when there is no more room.
const KEEP_BEHIND: Micros = 5 * SECOND;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Container {
    Mp4,
    WebM,
}

enum Parser {
    Mp4(Box<mp4::Stream>),
    WebM(Box<webm::Stream>),
}

impl Parser {
    fn new(container: Container) -> Self {
        match container {
            Container::Mp4 => Self::Mp4(Box::default()),
            Container::WebM => Self::WebM(Box::default()),
        }
    }

    fn push(&mut self, bytes: &[u8], out: &mut Vec<Piece>) -> Result<(), Broken> {
        match self {
            Self::Mp4(stream) => stream.push(bytes, out),
            Self::WebM(stream) => {
                stream.push(bytes, out)?;
                if stream.is_between() {
                    stream.flush(out);
                }
                Ok(())
            }
        }
    }

    /// Forgets a piece that never became whole.
    fn reset(&mut self) {
        match self {
            Self::Mp4(stream) => stream.jump(0),
            Self::WebM(stream) => stream.jump(0),
        }
    }

    fn is_between(&self) -> bool {
        match self {
            Self::Mp4(stream) => stream.is_between(),
            Self::WebM(stream) => stream.is_between(),
        }
    }
}

/// All packets of one kind, in the order in which they are unpacked.
struct Lane {
    kind: Kind,
    track: Arc<Track>,
    packets: BTreeMap<Micros, Packet>,
    bytes: usize,
    /// "Last decode timestamp" and "last frame duration".
    last: Option<(Micros, Micros)>,
    /// "Highest end timestamp".
    high: Option<Micros>,
    /// "Need random access point flag".
    needs_key: bool,
}

impl Lane {
    fn new(track: &Track) -> Self {
        Self {
            kind: track.kind,
            track: Arc::new(track.clone()),
            packets: BTreeMap::new(),
            bytes: 0,
            last: None,
            high: None,
            needs_key: true,
        }
    }

    fn insert(&mut self, packet: Packet) {
        self.bytes += packet.data.len();
        if let Some(old) = self.packets.insert(packet.unpack_at, packet) {
            self.bytes -= old.data.len();
        }
    }

    fn drop_one(&mut self, key: Micros) {
        if let Some(old) = self.packets.remove(&key) {
            self.bytes -= old.data.len();
        }
    }

    /// Takes out what is shown in `range`, and everything that can't be unpacked without it.
    fn remove(&mut self, range: Range<Micros>) {
        // Packets that are unpacked early or late can still be shown in there.
        let near = range.start.saturating_sub(5 * SECOND)..range.end.saturating_add(5 * SECOND);
        let hit = |packet: &Packet| range.contains(&packet.at);
        let gone: Vec<Micros> = self
            .packets
            .range(near)
            .filter(|(_, packet)| hit(packet))
            .map(|(key, _)| *key)
            .collect();
        let Some(last) = gone.last().copied() else { return };
        let mut lost: Vec<Micros> = Vec::new();
        if self.kind == Kind::Picture {
            let first = gone[0];
            let mut broken = false;
            for (key, packet) in self.packets.range(first..) {
                let removed = hit(packet);
                if removed {
                    broken = true;
                } else if packet.key {
                    broken = false;
                    if *key > last {
                        break;
                    }
                }
                if broken && !removed {
                    lost.push(*key);
                }
            }
        }
        for key in gone.into_iter().chain(lost) {
            self.drop_one(key);
        }
    }

    fn buffered(&self) -> Vec<Range<Micros>> {
        // Rounding can put the first one a microsecond before the start of the film.
        let mut shown: Vec<Range<Micros>> =
            self.packets.values().map(|packet| packet.at.max(0)..packet.end().max(0)).collect();
        shown.sort_unstable_by_key(|range| range.start);
        let mut ranges: Vec<Range<Micros>> = Vec::new();
        for range in shown {
            match ranges.last_mut() {
                Some(last)
                    if range.start
                        <= last.end + 2 * (range.end - range.start).clamp(1_000, GAP / 2) =>
                {
                    last.end = last.end.max(range.end);
                }
                _ => ranges.push(range),
            }
        }
        ranges
    }

    fn end(&self) -> Micros {
        self.packets.values().rev().take(20).map(Packet::end).max().unwrap_or(0)
    }
}

pub struct Buffer {
    parser: Parser,
    lanes: Vec<Lane>,
    /// Got its first head.
    started: bool,
    pub sequence: bool,
    /// "Generate timestamps flag". Files without times of their own need it.
    pub offset: Micros,
    pub window: Range<Micros>,
    /// What the first head says about the length of the film.
    length: Option<Micros>,
    group_start: Option<Micros>,
    group_end: Micros,
}

/// Why a website can't put something into a buffer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refused {
    /// It has to wait, or take something out.
    Full,
    Broken(Broken),
}

impl Buffer {
    fn new(container: Container) -> Self {
        Self {
            parser: Parser::new(container),
            lanes: Vec::new(),
            started: false,
            sequence: false,
            offset: 0,
            window: 0..Micros::MAX,
            length: None,
            group_start: None,
            group_end: 0,
        }
    }

    fn head(&mut self, head: &Head) -> Result<(), Broken> {
        let tracks = [Kind::Picture, Kind::Sound].map(|kind| head.first(kind));
        if tracks.iter().all(Option::is_none) {
            return Err(Broken::Unknown);
        }
        if self.started {
            // The kinds have to stay the same. Everything else may change with the quality.
            for lane in &mut self.lanes {
                let Some(track) = tracks[lane.kind as usize] else {
                    return Err(Broken::File("another film than before"));
                };
                lane.track = Arc::new(track.clone());
                lane.needs_key = true;
            }
            if tracks.iter().flatten().count() != self.lanes.len() {
                return Err(Broken::File("another film than before"));
            }
        } else {
            self.lanes = tracks.into_iter().flatten().map(Lane::new).collect();
            self.length = head.length.filter(|length| *length > 0);
            self.started = true;
        }
        Ok(())
    }

    /// "Coded frame processing".
    fn packet(&mut self, mut packet: Packet) {
        let Some(index) = self.lanes.iter().position(|lane| lane.track.id == packet.track) else {
            return;
        };
        if self.sequence
            && let Some(start) = self.group_start.take()
        {
            self.offset = start - packet.at;
            self.group_end = start;
            for lane in &mut self.lanes {
                lane.needs_key = true;
            }
        }
        let shift = |packet: &mut Packet, by: Micros| {
            packet.at += by;
            packet.unpack_at += by;
            if packet.rest_from != Micros::MAX {
                packet.rest_from += by;
            }
        };
        shift(&mut packet, self.offset);
        if let Some((last, length)) = self.lanes[index].last
            && (packet.unpack_at < last
                || packet.unpack_at - last > 2 * length.max(packet.length).max(1_000))
        {
            // The film goes on somewhere else.
            if self.sequence {
                shift(&mut packet, -self.offset);
                self.offset = self.group_end - packet.at;
                shift(&mut packet, self.offset);
            } else {
                self.group_end = packet.at;
            }
            for lane in &mut self.lanes {
                (lane.last, lane.high, lane.needs_key) = (None, None, true);
            }
        }
        let lane = &mut self.lanes[index];
        let end = packet.end();
        // A bit of room, because numbers with a point are never exact.
        if packet.at < self.window.start.saturating_sub(1_000)
            || end > self.window.end.saturating_add(1_000)
        {
            lane.needs_key = true;
            return;
        }
        if lane.needs_key {
            if !packet.key {
                return;
            }
            lane.needs_key = false;
        }
        // What the website puts in replaces what was there.
        let from = match lane.high {
            Some(high) if high <= packet.at => high,
            Some(high) => high.min(end),
            // Two pieces often overlap by a tiny bit.
            None => packet.at - 1_000,
        };
        if from < end {
            lane.remove(from..end);
        }
        lane.last = Some((packet.unpack_at, packet.length));
        lane.high = Some(lane.high.map_or(end, |high| high.max(end)));
        self.group_end = self.group_end.max(end);
        packet.setup = Some(lane.track.clone());
        lane.insert(packet);
    }

    fn append(&mut self, data: &[u8]) -> Result<(), Broken> {
        let mut pieces = Vec::new();
        let result = self.parser.push(data, &mut pieces);
        for piece in pieces {
            match piece {
                Piece::Head(head) => self.head(&head)?,
                Piece::Packet(packet) => self.packet(packet),
            }
        }
        result
    }

    fn buffered(&self, ended: bool) -> Vec<Range<Micros>> {
        let last = self.lanes.iter().map(Lane::end).max().unwrap_or(0);
        let lanes = self.lanes.iter().map(|lane| {
            let mut ranges = lane.buffered();
            if ended && let Some(range) = ranges.last_mut() {
                range.end = range.end.max(last);
            }
            ranges
        });
        lanes.reduce(|a, b| both(&a, &b)).unwrap_or_default()
    }

    fn bytes(&self) -> usize {
        self.lanes.iter().map(|lane| lane.bytes).sum()
    }

    fn most(&self) -> usize {
        let pictures = self.lanes.iter().any(|lane| lane.kind == Kind::Picture);
        if pictures || self.lanes.is_empty() { MOST_PICTURES } else { MOST_SOUND }
    }

    /// Whether it knows its tracks.
    pub fn is_started(&self) -> bool {
        self.started
    }

    pub fn length(&self) -> Option<Micros> {
        self.length
    }

    /// Whether everything that came so far is whole.
    pub fn is_between(&self) -> bool {
        self.parser.is_between()
    }

    /// "Set mode": the next packets follow what came last.
    pub fn go_on_from_end(&mut self) {
        self.group_start = Some(self.group_end);
    }

    /// "Set timestampOffset" in sequence mode.
    pub fn start_group_at(&mut self, at: Micros) {
        self.group_start = Some(at);
    }
}

/// The times that are in both lists.
fn both(a: &[Range<Micros>], b: &[Range<Micros>]) -> Vec<Range<Micros>> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        let range = x.start.max(y.start)..x.end.min(y.end);
        if range.start < range.end {
            out.push(range);
        }
        if x.end < y.end { i += 1 } else { j += 1 }
    }
    out
}

type News = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    buffers: BTreeMap<u32, Buffer>,
    next: u32,
    ended: bool,
    closed: bool,
}

/// The film that a website builds.
#[derive(Default)]
pub struct Source {
    inner: Mutex<Inner>,
    changed: Condvar,
    news: Mutex<Option<Arc<News>>>,
}

impl Source {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        self.changed.notify_all();
        let news = self.news.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(news) = news {
            news();
        }
    }

    pub(crate) fn on_news(&self, news: News) {
        *self.news.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(news));
    }

    pub fn add(&self, container: Container) -> u32 {
        let mut inner = self.lock();
        let id = inner.next;
        inner.next += 1;
        inner.buffers.insert(id, Buffer::new(container));
        id
    }

    pub fn take_out(&self, id: u32) {
        self.lock().buffers.remove(&id);
        self.tell();
    }

    /// Changes one buffer, or asks it something.
    pub fn with<T>(&self, id: u32, work: impl FnOnce(&mut Buffer) -> T) -> Option<T> {
        self.lock().buffers.get_mut(&id).map(work)
    }

    pub fn change_type(&self, id: u32, container: Container) {
        self.with(id, |buffer| {
            buffer.parser = Parser::new(container);
            buffer
                .lanes
                .iter_mut()
                .for_each(|lane| (lane.last, lane.high, lane.needs_key) = (None, None, true));
        });
    }

    /// "Prepare append": makes room for `size` bytes, if that is possible. `now` is what people see.
    pub fn make_room(&self, id: u32, size: usize, now: Micros) -> Result<(), Refused> {
        let room = self.with(id, |buffer| {
            let most = buffer.most();
            if buffer.bytes() + size > most {
                for lane in &mut buffer.lanes {
                    lane.remove(Micros::MIN / 4..now - KEEP_BEHIND);
                }
            }
            // One piece alone may be larger, or some films would never play.
            buffer.bytes() + size <= most || buffer.bytes() == 0
        });
        if room == Some(false) { Err(Refused::Full) } else { Ok(()) }
    }

    pub fn append(&self, id: u32, data: &[u8]) -> Result<(), Refused> {
        let result = self.with(id, |buffer| buffer.append(data)).unwrap_or(Ok(()));
        self.tell();
        result.map_err(Refused::Broken)
    }

    /// "Reset parser state".
    pub fn reset(&self, id: u32) {
        self.with(id, |buffer| {
            buffer.parser.reset();
            buffer
                .lanes
                .iter_mut()
                .for_each(|lane| (lane.last, lane.high, lane.needs_key) = (None, None, true));
            if buffer.sequence {
                buffer.group_start = Some(buffer.group_end);
            }
        });
    }

    pub fn remove(&self, id: u32, range: Range<Micros>) {
        self.with(id, |buffer| buffer.lanes.iter_mut().for_each(|lane| lane.remove(range.clone())));
        self.tell();
    }

    pub fn set_ended(&self, ended: bool) {
        self.lock().ended = ended;
        self.tell();
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.tell();
    }

    pub fn buffered_in(&self, id: u32) -> Vec<Range<Micros>> {
        let inner = self.lock();
        inner.buffers.get(&id).map(|buffer| buffer.buffered(inner.ended)).unwrap_or_default()
    }

    pub fn buffered(&self) -> Vec<Range<Micros>> {
        let inner = self.lock();
        let all: Vec<_> = inner
            .buffers
            .values()
            .filter(|buffer| buffer.started)
            .map(|buffer| buffer.buffered(inner.ended))
            .collect();
        let last =
            all.iter().filter_map(|ranges| ranges.last()).map(|range| range.end).max().unwrap_or(0);
        let all = all.into_iter().map(|mut ranges| {
            if inner.ended
                && let Some(range) = ranges.last_mut()
            {
                range.end = last;
            }
            ranges
        });
        let mut all = all.reduce(|a, b| both(&a, &b)).unwrap_or_default();
        // A picture that is shown for no time at all is nothing to play.
        all.retain(|range| range.start < range.end);
        all
    }

    /// The end of the last packet, which `endOfStream` turns into the length of the film.
    pub fn end(&self) -> Micros {
        self.lock()
            .buffers
            .values()
            .flat_map(|buffer| &buffer.lanes)
            .map(Lane::end)
            .max()
            .unwrap_or(0)
    }

    /// When the last picture or sound starts.
    pub fn last_start(&self) -> Micros {
        let inner = self.lock();
        let lanes = inner.buffers.values().flat_map(|buffer| &buffer.lanes);
        let last =
            lanes.flat_map(|lane| lane.packets.values().rev().take(20)).map(|packet| packet.at);
        last.max().unwrap_or(0)
    }

    /// The tracks, once every buffer has a head.
    pub fn head(&self) -> Option<Head> {
        let inner = self.lock();
        if inner.buffers.is_empty() || inner.buffers.values().any(|buffer| !buffer.started) {
            return None;
        }
        let tracks = inner
            .buffers
            .values()
            .flat_map(|buffer| &buffer.lanes)
            .map(|lane| (*lane.track).clone());
        Some(Head { tracks: tracks.collect(), length: None })
    }

    pub(crate) fn open(self: &Arc<Self>, closed: &dyn Fn() -> bool) -> Result<Opened, Broken> {
        loop {
            if let Some(head) = self.head() {
                let feed = Pieces { source: self.clone(), places: [Place::Jump(0); 2] };
                return Ok(Opened { head, feed: Box::new(feed), cover: Cover::Even(None) });
            }
            if closed() || self.lock().closed {
                return Err(Broken::Stopped);
            }
            let inner = self.lock();
            drop(
                self.changed
                    .wait_timeout(inner, Duration::from_millis(500))
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }
}

#[derive(Clone, Copy)]
enum Place {
    /// Someone wants to be here.
    Jump(Micros),
    /// The last packet that was given out, by the time when it is unpacked, and when the film goes on.
    After(Micros, Micros),
}

struct Pieces {
    source: Arc<Source>,
    places: [Place; 2],
}

impl Feed for Pieces {
    fn next(&mut self, kind: Kind) -> Result<Next, Broken> {
        let inner = self.source.lock();
        let over = if inner.ended { Next::End } else { Next::Later };
        let Some(lane) =
            inner.buffers.values().flat_map(|buffer| &buffer.lanes).find(|lane| lane.kind == kind)
        else {
            return Ok(over);
        };
        let place = &mut self.places[kind as usize];
        let found = match *place {
            Place::Jump(to) => {
                // The last one that stands on its own and is shown by then.
                let near = lane.packets.range(..=to.saturating_add(2 * SECOND)).rev();
                let start =
                    near.filter(|(_, packet)| packet.key).find(|(_, packet)| packet.at <= to);
                let start = start.map(|(_, packet)| packet);
                // It only helps if nothing is missing between it and the place.
                let start = start.filter(|start| {
                    lane.packets
                        .range(start.unpack_at..)
                        .try_fold(start.end(), |end, (_, packet)| {
                            if end >= to {
                                // Far enough.
                                Err(true)
                            } else if packet.at > end + GAP {
                                Err(false)
                            } else {
                                Ok(end.max(packet.end()))
                            }
                        })
                        .map_or_else(|there| there, |end| end + GAP > to)
                });
                start.or_else(|| {
                    // It can be unpacked a moment before `to` and still be shown after it.
                    let next = lane
                        .packets
                        .range(to.saturating_sub(2 * SECOND)..)
                        .map(|(_, packet)| packet)
                        .find(|packet| packet.key && packet.at >= to)?;
                    let late = if to == 0 { LATE_START } else { GAP };
                    (next.at <= to + late).then_some(next)
                })
            }
            Place::After(last, end) => {
                let next = lane.packets.range(last + 1..).next().map(|(_, packet)| packet);
                // If someone replaced what we were in, the next one can need packets that we never had.
                let next = next.and_then(|next| {
                    if next.key || lane.packets.contains_key(&last) {
                        Some(next)
                    } else {
                        lane.packets
                            .range(last + 1..)
                            .map(|(_, packet)| packet)
                            .find(|packet| packet.key)
                    }
                });
                next.filter(|next| next.at.min(next.unpack_at) <= end + GAP)
            }
        };
        let Some(packet) = found else {
            let more = matches!(*place, Place::After(last, end) if lane.packets.range(last + 1..).any(|(_, packet)| packet.at > end));
            return Ok(if more { Next::Later } else { over });
        };
        let end = match *place {
            Place::After(_, end) => end.max(packet.end()),
            Place::Jump(_) => packet.end(),
        };
        *place = Place::After(packet.unpack_at, end);
        Ok(Next::Packet(packet.clone()))
    }

    fn seek(&mut self, to: Micros) -> Result<(), Broken> {
        self.places = [Place::Jump(to); 2];
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Codec;

    /// Films whose pictures need later ones start like this: the first is unpacked before the start of
    /// the film and shown a moment after it.
    #[test]
    fn a_film_starts_with_a_picture_that_is_unpacked_before_it() {
        let source = Arc::new(Source::default());
        let id = source.add(Container::Mp4);
        let track = Track::new(1, Kind::Picture, Codec::H264);
        source.with(id, |buffer| {
            buffer.head(&Head { tracks: vec![track], length: None }).unwrap();
            for number in 0..100 {
                buffer.packet(Packet {
                    track: 1,
                    at: 66_000 + number * 40_000,
                    unpack_at: number * 40_000 - 1,
                    length: 40_000,
                    key: number % 50 == 0,
                    rest_from: 0,
                    most: None,
                    data: Arc::new([0]),
                    setup: None,
                });
            }
        });
        let mut feed = Pieces { source, places: [Place::Jump(0); 2] };
        for number in 0..100 {
            let Ok(Next::Packet(packet)) = feed.next(Kind::Picture) else { panic!("{number}") };
            assert_eq!(packet.at, 66_000 + number * 40_000);
        }
    }
}
