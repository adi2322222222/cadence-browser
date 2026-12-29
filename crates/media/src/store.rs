//! The parts of a file that arrived from the network. One thread puts them in, and another one reads them
//! and waits for those that are missing.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::track::Broken;

/// What the store asks from the network.
pub trait Network: Send + Sync {
    /// Go on with what comes next.
    fn more(&self);
    /// Stop for now. Whoever stops has to go on at the right place once `from` is called.
    fn enough(&self);
    /// Go on at this place, and call `Store::jumped` as soon as all that arrives comes from there.
    fn from(&self, at: u64);
}

/// How much we load in advance while a video plays, and before anyone pressed play.
const AHEAD: u64 = 16 << 20;
const AHEAD_AT_REST: u64 = 2 << 20;
/// How much stays that was read already, for a jump back.
const BEHIND: u64 = 8 << 20;
/// The most that is kept of a file that can't be loaded twice.
const MOST: u64 = 512 << 20;
/// What is this close arrives sooner by waiting than by asking for it.
const NEAR: u64 = 512 << 10;
const PART: usize = 256 << 10;
/// How often a file may stop in the middle.
const MOST_RETRIES: u32 = 4;

#[derive(Default)]
struct Inner {
    parts: BTreeMap<u64, Vec<u8>>,
    total: u64,
    /// Where the next bytes belong.
    write: u64,
    size: Option<u64>,
    /// The website can send any part of the file.
    seekable: bool,
    /// Nothing more arrives by itself.
    ended: bool,
    /// We asked the network to stop.
    full: bool,
    /// Where we asked it to go on, until it does.
    asked: Option<u64>,
    reading: u64,
    playing: bool,
    /// Whoever waits has to stop waiting.
    stopped: bool,
    retries: u32,
}

impl Inner {
    /// The end of what is here without a gap from `at` on.
    fn through(&self, at: u64) -> u64 {
        let mut end = at;
        if let Some((start, part)) = self.parts.range(..=at).next_back() {
            end = end.max(start + part.len() as u64);
        }
        for (start, part) in self.parts.range(at..) {
            if *start > end {
                break;
            }
            end = end.max(start + part.len() as u64);
        }
        end
    }

    fn read(&self, at: u64, out: &mut [u8]) -> usize {
        let Some((start, part)) = self.parts.range(..=at).next_back() else { return 0 };
        let Some(part) = usize::try_from(at - start).ok().and_then(|from| part.get(from..)) else {
            return 0;
        };
        let count = part.len().min(out.len());
        out[..count].copy_from_slice(&part[..count]);
        count
    }

    fn put(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            // Leave out what is here already.
            let here = self.through(self.write);
            let known = usize::try_from(here - self.write).unwrap_or(usize::MAX).min(bytes.len());
            self.write += known as u64;
            bytes = &bytes[known..];
            let room = self
                .parts
                .range(self.write..)
                .next()
                .map_or(u64::MAX, |(start, _)| start - self.write);
            let new = bytes.len().min(usize::try_from(room).unwrap_or(usize::MAX)).min(PART);
            if new == 0 {
                continue;
            }
            let (now, rest) = bytes.split_at(new);
            match self.parts.range_mut(..self.write).next_back() {
                Some((start, part))
                    if start + part.len() as u64 == self.write && part.len() + new <= PART =>
                {
                    part.extend_from_slice(now);
                }
                _ => {
                    self.parts.insert(self.write, now.to_vec());
                }
            }
            self.total += new as u64;
            self.write += new as u64;
            bytes = rest;
        }
    }

    /// Throws away what nobody needs soon.
    fn tidy(&mut self) {
        let most = if self.seekable { BEHIND + AHEAD + AHEAD / 2 } else { MOST };
        while self.total > most {
            let end = |(start, part): (&u64, &Vec<u8>)| *start + part.len() as u64;
            let first = self.parts.first_key_value().map(|part| (*part.0, end(part)));
            let last = self.parts.last_key_value().map(|part| *part.0);
            let gone = match (first, last) {
                (Some((start, end)), _) if end + BEHIND <= self.reading => start,
                (_, Some(last)) if last > self.reading + AHEAD * 2 && last != self.write => last,
                _ => break,
            };
            self.total -= self.parts.remove(&gone).map_or(0, |part| part.len() as u64);
        }
    }
}

pub struct Store {
    inner: Mutex<Inner>,
    news: Condvar,
    network: Box<dyn Network>,
}

/// What the network has to hear once nobody holds the lock.
#[derive(Default)]
struct Ask {
    enough: bool,
    from: Option<u64>,
}

impl Store {
    pub fn new(network: Box<dyn Network>) -> Arc<Self> {
        Arc::new(Self { inner: Mutex::default(), news: Condvar::new(), network })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn say(&self, ask: Ask) {
        if ask.enough {
            self.network.enough();
        }
        if let Some(at) = ask.from {
            self.network.from(at);
        }
    }

    /// The website answered, and we know whether it can send any part of the file.
    pub fn starts(&self, seekable: bool) {
        self.lock().seekable = seekable;
        self.news.notify_all();
        self.network.more();
    }

    pub fn set_size(&self, size: u64) {
        self.lock().size = (size > 0).then_some(size);
        self.news.notify_all();
    }

    pub fn size(&self) -> Option<u64> {
        self.lock().size
    }

    pub fn is_seekable(&self) -> bool {
        self.lock().seekable
    }

    pub fn put(&self, bytes: &[u8]) {
        let mut inner = self.lock();
        inner.put(bytes);
        inner.ended = false;
        inner.tidy();
        let ahead = inner.through(inner.reading) - inner.reading;
        let most = if inner.playing { AHEAD } else { AHEAD_AT_REST };
        let mut ask = Ask::default();
        if inner.seekable && !inner.full && inner.asked.is_none() && ahead >= most {
            inner.full = true;
            ask.enough = true;
        }
        drop(inner);
        self.news.notify_all();
        self.say(ask);
    }

    /// The network is done with the file, or with what we asked for.
    pub fn end(&self) {
        let mut inner = self.lock();
        inner.ended = true;
        if inner.size.is_none() {
            inner.size = Some(inner.write);
        }
        drop(inner);
        self.news.notify_all();
    }

    /// From now on, everything comes from the place that `Network::from` got.
    pub fn jumped(&self, at: u64, worked: bool) {
        let mut inner = self.lock();
        inner.asked = None;
        inner.ended = !worked;
        inner.full = false;
        inner.write = at;
        drop(inner);
        self.news.notify_all();
    }

    pub fn set_playing(&self, playing: bool) {
        let mut inner = self.lock();
        inner.playing = playing;
        let ask = Self::go_on(&mut inner);
        drop(inner);
        self.say(ask);
    }

    /// Lets everyone go on who waits, or lets them wait again.
    pub fn stop(&self, stopped: bool) {
        self.lock().stopped = stopped;
        self.news.notify_all();
    }

    /// The parts that are here.
    pub fn parts(&self) -> Vec<std::ops::Range<u64>> {
        let inner = self.lock();
        let mut parts: Vec<std::ops::Range<u64>> = Vec::new();
        for (start, part) in &inner.parts {
            let end = start + part.len() as u64;
            match parts.last_mut() {
                Some(last) if last.end >= *start => last.end = end,
                _ => parts.push(*start..end),
            }
        }
        parts
    }

    /// Loads more once less than half of what we want in advance is left.
    fn go_on(inner: &mut Inner) -> Ask {
        let through = inner.through(inner.reading);
        let most = if inner.playing { AHEAD } else { AHEAD_AT_REST };
        if inner.full
            && inner.asked.is_none()
            && through - inner.reading < most / 2
            && Some(through) != inner.size
        {
            inner.asked = Some(through);
            return Ask { from: Some(through), enough: false };
        }
        Ask::default()
    }

    /// Reads what comes at `at`, and waits until some of it is here. 0 means that the file ends there.
    pub fn read(&self, at: u64, out: &mut [u8]) -> Result<usize, Broken> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut inner = self.lock();
        loop {
            if inner.stopped {
                return Err(Broken::Stopped);
            }
            let count = inner.read(at, out);
            if count > 0 {
                inner.reading = at + count as u64;
                inner.retries = 0;
                let ask = Self::go_on(&mut inner);
                drop(inner);
                self.say(ask);
                return Ok(count);
            }
            if inner.size.is_some_and(|size| at >= size) {
                return Ok(0);
            }
            let comes =
                !inner.ended && !inner.full && at >= inner.write && at - inner.write <= NEAR;
            if !comes && inner.asked != Some(at) {
                if inner.seekable {
                    if inner.ended && at == inner.write {
                        inner.retries += 1;
                    }
                    if inner.retries > MOST_RETRIES {
                        return Err(Broken::Lost);
                    }
                    if inner.asked.is_none() {
                        inner.reading = at;
                        inner.asked = Some(at);
                        drop(inner);
                        self.network.from(at);
                        inner = self.lock();
                        continue;
                    }
                } else if inner.ended || at < inner.write {
                    return Err(Broken::Lost);
                }
            }
            inner = self.news.wait(inner).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn read_exact(&self, mut at: u64, mut out: &mut [u8]) -> Result<(), Broken> {
        while !out.is_empty() {
            let count = self.read(at, out)?;
            if count == 0 {
                return Err(Broken::Lost);
            }
            at += count as u64;
            out = &mut out[count..];
        }
        Ok(())
    }

    /// Waits for the answer of the website, which says whether we can jump.
    pub fn wait_for_start(&self) -> Result<(), Broken> {
        let mut inner = self.lock();
        while inner.parts.is_empty() && !inner.ended {
            if inner.stopped {
                return Err(Broken::Stopped);
            }
            inner = self.news.wait(inner).unwrap_or_else(PoisonError::into_inner);
        }
        Ok(())
    }
}

/// Reads a store like a file.
pub(crate) struct Reader {
    pub store: Arc<Store>,
    pub at: u64,
}

impl io::Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = self.store.read(self.at, out).map_err(io::Error::other)?;
        self.at += count as u64;
        Ok(count)
    }
}

impl io::Seek for Reader {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        let at = match to {
            io::SeekFrom::Start(at) => Some(at),
            io::SeekFrom::Current(by) => self.at.checked_add_signed(by),
            io::SeekFrom::End(by) => self.store.size().and_then(|size| size.checked_add_signed(by)),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl symphonia::core::io::MediaSource for Reader {
    fn is_seekable(&self) -> bool {
        self.store.is_seekable() && self.store.size().is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.store.size()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Weak;
    use std::thread;

    use super::*;

    /// A website with one file.
    pub(crate) struct Website {
        file: Vec<u8>,
        seekable: bool,
        store: Mutex<Weak<Store>>,
        /// Goes up with each request, so that older ones stop.
        current: Arc<Mutex<u64>>,
        pub asked: Arc<Mutex<Vec<u64>>>,
    }

    impl Website {
        pub fn store(file: Vec<u8>, seekable: bool) -> (Arc<Store>, Arc<Mutex<Vec<u64>>>) {
            let asked = Arc::<Mutex<Vec<u64>>>::default();
            let website = Arc::new(Self {
                file,
                seekable,
                store: Mutex::default(),
                current: Arc::default(),
                asked: asked.clone(),
            });
            let store = Store::new(Box::new(website.clone()));
            *website.store.lock().unwrap() = Arc::downgrade(&store);
            store.set_size(website.file.len() as u64);
            store.starts(seekable);
            website.send(0);
            (store, asked)
        }

        fn send(self: &Arc<Self>, at: u64) {
            let me = self.clone();
            let mine = {
                let mut current = self.current.lock().unwrap();
                *current += 1;
                *current
            };
            thread::spawn(move || {
                for piece in me.file[at as usize..].chunks(20_000) {
                    let current = me.current.lock().unwrap();
                    let Some(store) = me.store.lock().unwrap().upgrade() else { return };
                    if *current != mine {
                        return;
                    }
                    // `enough` wants this lock, too.
                    drop(current);
                    store.put(piece);
                }
                if let Some(store) = me.store.lock().unwrap().upgrade()
                    && *me.current.lock().unwrap() == mine
                {
                    store.end();
                }
            });
        }
    }

    impl Network for Arc<Website> {
        fn more(&self) {}

        fn enough(&self) {
            if self.seekable {
                *self.current.lock().unwrap() += 1;
            }
        }

        fn from(&self, at: u64) {
            self.asked.lock().unwrap().push(at);
            *self.current.lock().unwrap() += 1;
            let me = self.clone();
            thread::spawn(move || {
                // Whatever was on its way has arrived by now.
                thread::sleep(std::time::Duration::from_millis(20));
                if let Some(store) = me.store.lock().unwrap().upgrade() {
                    store.jumped(at, true);
                }
                me.send(at);
            });
        }
    }

    fn file(size: usize) -> Vec<u8> {
        (0..size).map(|index| (index / 7 % 251) as u8).collect()
    }

    #[test]
    fn reads_a_large_file_without_keeping_it() {
        let file = file(100 << 20);
        let (store, asked) = Website::store(file.clone(), true);
        store.set_playing(true);
        let mut room = vec![0; 1 << 20];
        let mut at = 0;
        loop {
            let count = store.read(at as u64, &mut room).unwrap();
            if count == 0 {
                break;
            }
            assert!(room[..count] == file[at..at + count]);
            at += count;
            assert!(store.lock().total <= BEHIND + AHEAD * 2);
        }
        assert_eq!(at, file.len());
        let asked = asked.lock().unwrap();
        assert!(asked.len() < 20 && asked.is_sorted(), "{asked:?}");
    }

    #[test]
    fn jumps_only_when_it_has_to() {
        let file = file(50 << 20);
        let (store, asked) = Website::store(file.clone(), true);
        let mut room = [0; 100];
        let mut check = |at: usize| {
            store.read_exact(at as u64, &mut room).unwrap();
            assert!(room[..] == file[at..at + 100]);
        };
        check(0);
        check(100_000);
        assert!(asked.lock().unwrap().is_empty());
        check(49 << 20);
        check(50_000);
        assert_eq!(asked.lock().unwrap().first(), Some(&(49 << 20)));
        assert_eq!(asked.lock().unwrap().len(), 1);
        check(20 << 20);
        assert_eq!(store.read(file.len() as u64, &mut room), Ok(0));
    }

    #[test]
    fn a_website_without_jumps_works_too() {
        let file = file(3 << 20);
        let (store, asked) = Website::store(file.clone(), false);
        let mut room = [0; 100];
        store.read_exact(2 << 20, &mut room).unwrap();
        assert!(room[..] == file[2 << 20..][..100]);
        store.read_exact(5, &mut room).unwrap();
        assert!(room[..] == file[5..105]);
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn stops_waiting_when_told() {
        let store = Store::new(Box::new(Arc::new(Website {
            file: Vec::new(),
            seekable: false,
            store: Mutex::default(),
            current: Arc::default(),
            asked: Arc::default(),
        })));
        let other = store.clone();
        let waiting = thread::spawn(move || other.read(0, &mut [0; 4]));
        thread::sleep(std::time::Duration::from_millis(20));
        store.stop(true);
        assert_eq!(waiting.join().unwrap(), Err(Broken::Stopped));
    }

    #[test]
    fn overlapping_parts_stay_right() {
        let file = file(1_000);
        let mut inner = Inner::default();
        for (at, length) in [(500, 100), (0, 50), (550, 200), (30, 600), (900, 100), (740, 260)] {
            inner.write = at as u64;
            inner.put(&file[at..at + length]);
        }
        assert_eq!(inner.through(0), 1_000);
        assert_eq!(inner.total, 1_000);
        let mut room = vec![0; 1_000];
        let mut at = 0;
        while at < 1_000 {
            let count = inner.read(at as u64, &mut room[at..]);
            assert!(count > 0);
            at += count;
        }
        assert!(room == file);
    }
}
