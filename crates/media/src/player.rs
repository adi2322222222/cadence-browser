//! Plays one film or one sound.
//!
//! Four threads share the work, so that none has to wait for another: one reads packets, one unpacks
//! pictures, one unpacks sound and hands it on, and one shows each picture at its time.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::clock::Clock;
use crate::feed::{Cover, Feed, Next, open};
use crate::mse;
use crate::picture::Picture;
use crate::resample::{Frame, RATE};
use crate::slip::{Counts, Slip};
use crate::sound::{self, Sound};
use crate::store::Store;
use crate::stretch::Stretch;
use crate::track::{Broken, Head, Kind, Micros, Packet, SECOND, Track};
use crate::video::Video;

/// The threads of this crate have names that start with this. A broken film that stops one of them is
/// no crash of the page.
pub const THREAD: &str = "hedgewren-media";

/// Where the sound of a player goes.
pub trait Line: Send {
    fn write(&mut self, frames: &[Frame]);

    fn play(&mut self, play: bool);

    /// Throws away what nobody has heard yet, and counts from zero again.
    fn clear(&mut self);

    /// How many samples people have heard since the last `clear`.
    fn heard(&mut self) -> u64;
}

/// Where everything else goes.
pub trait Stage: Send + Sync {
    /// Blue, green, red and 255 for each point.
    fn show(&self, points: Vec<u8>, width: u32, height: u32);

    fn tell(&self, news: News);

    fn line(&self) -> Box<dyn Line>;
}

#[derive(Clone, Debug)]
pub enum News {
    Head(Head),
    Length(Option<Micros>),
    /// The time that people see and hear.
    At(Micros),
    /// The jump is over, and what belongs to its time is there.
    Jumped(Micros),
    /// Enough is there to play.
    Ready,
    /// Something is missing, so it stands still.
    Stalled,
    Ended,
    Broken(Broken),
}

/// How much is read in advance, in time and in bytes, while it plays and before.
const AHEAD: (Micros, usize) = (4 * SECOND, 24 << 20);
const AHEAD_AT_REST: (Micros, usize) = (SECOND, 8 << 20);
const MOST_PICTURES: usize = 3;
/// How much sound is on its way. Less, and other programs make it stutter.
const SOUND_AHEAD: Micros = 160_000;
/// How much has to be there to go on after a stop.
const ENOUGH: Micros = 300_000;
/// How late a picture may be before we call it a stop.
const LATE: Micros = 100_000;
const TICK: Duration = Duration::from_millis(40);
/// Sound at other speeds than these would only be noise.
const SPEEDS: Range<f64> = 0.24..4.01;

#[derive(Default)]
struct Queue {
    packets: VecDeque<Packet>,
    bytes: usize,
    ended: bool,
    /// The file has a track of this kind.
    used: bool,
}

impl Queue {
    fn push(&mut self, packet: Packet) {
        self.bytes += packet.data.len();
        self.packets.push_back(packet);
    }

    fn pop(&mut self) -> Option<Packet> {
        let packet = self.packets.pop_front()?;
        self.bytes -= packet.data.len();
        Some(packet)
    }

    fn clear(&mut self) {
        self.packets.clear();
        self.bytes = 0;
        self.ended = false;
    }

    fn length(&self) -> Micros {
        match (self.packets.front(), self.packets.back()) {
            (Some(first), Some(last)) => last.unpack_at - first.unpack_at + last.length,
            _ => 0,
        }
    }

    fn is_full(&self, (length, bytes): (Micros, usize)) -> bool {
        self.bytes >= bytes || (self.packets.len() > 3 && self.length() >= length)
    }
}

struct State {
    closed: bool,
    play: bool,
    /// It was played at least once.
    played: bool,
    speed: f64,
    /// 0 is silent, and 1 as loud as the file.
    loud: f32,
    /// Goes up with every jump, so that everyone notices.
    turn: u64,
    /// Where to go, until the reader is there.
    jump: Option<Micros>,
    /// The first picture after a jump is shown even if nothing plays.
    landing: Option<Micros>,
    /// The jump came from outside, and somebody waits for its end.
    told: bool,
    queues: [Queue; 2],
    pictures: VecDeque<Picture>,
    pictures_ended: bool,
    /// Up to when sound is ready, and whether that is all of it.
    sound_until: Micros,
    sound_ended: bool,
    clock: Clock,
    stalled: bool,
    ended: bool,
    /// The end of the last packet of all.
    end: Micros,
    head: Option<Head>,
    quarter_turns: u8,
    cover: Cover,
    broken: bool,
}

impl State {
    fn runs(&self) -> bool {
        self.play && !self.stalled && !self.ended && !self.broken && self.landing.is_none()
    }

    /// Lets the clock run or stand, whatever fits.
    fn settle(&mut self) {
        // With sound, the clock starts when the sound does.
        let run = self.runs() && (!self.has_voice() || !self.clock.is_free());
        if run != self.clock.is_running() {
            self.clock.run(run);
        }
    }

    /// Sound comes out, and so it sets the time.
    fn has_voice(&self) -> bool {
        self.queues[1].used && self.loud > 0.0 && !self.sound_ended && SPEEDS.contains(&self.speed)
    }

    fn end_known(&self) -> Option<Micros> {
        self.head.as_ref().and_then(|head| head.length)
    }
}

struct Shared {
    state: Mutex<State>,
    news: Condvar,
    stage: Box<dyn Stage>,
    store: Option<Arc<Store>>,
    source: Option<Arc<mse::Source>>,
    counts: Arc<Counts>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(
        &self,
        state: MutexGuard<'a, State>,
        most: Option<Duration>,
    ) -> MutexGuard<'a, State> {
        match most {
            Some(most) => {
                self.news.wait_timeout(state, most).unwrap_or_else(PoisonError::into_inner).0
            }
            None => self.news.wait(state).unwrap_or_else(PoisonError::into_inner),
        }
    }

    fn fail(&self, why: Broken) {
        let mut state = self.lock();
        let first = !state.broken && !state.closed;
        state.broken = true;
        state.settle();
        drop(state);
        self.news.notify_all();
        if first {
            log::debug!("A film or sound can't go on: {why}");
            self.stage.tell(News::Broken(why));
        }
    }
}

pub struct Player {
    shared: Arc<Shared>,
}

impl Player {
    /// One that plays a file from the network, or what a website puts together.
    pub fn new(stage: Box<dyn Stage>, store: Option<Arc<Store>>, slip: Slip) -> Self {
        let Slip { source, counts } = slip;
        let state = State {
            closed: false,
            play: false,
            played: false,
            speed: 1.0,
            loud: 1.0,
            turn: 0,
            jump: None,
            landing: Some(0),
            told: false,
            queues: Default::default(),
            pictures: VecDeque::new(),
            pictures_ended: false,
            sound_until: 0,
            sound_ended: false,
            clock: Clock::new(),
            stalled: true,
            ended: false,
            end: 0,
            head: None,
            quarter_turns: 0,
            cover: Cover::Even(None),
            broken: false,
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            news: Condvar::new(),
            stage,
            store,
            source,
            counts,
        });
        spawn(&shared, "file", read);
        Self { shared }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.shared.lock();
        change(&mut state);
        state.settle();
        drop(state);
        self.shared.news.notify_all();
    }

    pub fn play(&self, play: bool) {
        self.change(|state| {
            state.play = play;
            state.played |= play;
        });
        if let Some(store) = &self.shared.store {
            store.set_playing(play);
        }
    }

    pub fn is_paused(&self) -> bool {
        !self.shared.lock().play
    }

    pub fn set_loudness(&self, loud: f64) {
        self.change(|state| state.loud = loud.clamp(0.0, 1.0) as f32);
    }

    pub fn set_speed(&self, speed: f64) {
        // Zero would never end, and nothing plays backwards.
        let speed = if speed.is_finite() { speed.clamp(0.0, 16.0) } else { 1.0 };
        self.change(|state| {
            state.speed = speed;
            state.clock.set_speed(speed);
        });
    }

    pub fn jump(&self, to: Micros) {
        self.change(|state| {
            let to = to.max(0);
            state.turn += 1;
            state.jump = Some(to);
            state.landing = Some(to);
            state.told = true;
            state.queues.iter_mut().for_each(Queue::clear);
            state.pictures.clear();
            state.pictures_ended = !state.queues[0].used;
            state.sound_ended = !state.queues[1].used;
            state.sound_until = to;
            state.ended = false;
            state.clock.run(false);
            state.clock.set(to);
            if let Some(store) = &self.shared.store {
                store.stop(true);
            }
        });
    }

    pub fn now(&self) -> Micros {
        self.shared.lock().clock.now()
    }

    /// Which times are here already.
    pub fn buffered(&self) -> Vec<Range<Micros>> {
        if let Some(source) = &self.shared.source {
            return source.buffered();
        }
        let Some(store) = &self.shared.store else { return Vec::new() };
        let state = self.shared.lock();
        if matches!(state.cover, Cover::Even(None)) {
            // Nobody knows how long it is, so this is all that is certain.
            return Some(0..state.end).filter(|all| !all.is_empty()).into_iter().collect();
        }
        let cover = state.cover.clone();
        drop(state);
        cover.times(&store.parts(), store.size())
    }

    pub fn can_jump(&self) -> bool {
        self.shared.store.as_ref().is_none_or(|store| store.is_seekable())
    }

    pub fn length(&self) -> Option<Micros> {
        self.shared.lock().end_known()
    }

    pub fn close(&self) {
        self.shared.lock().closed = true;
        self.shared.news.notify_all();
        if let Some(store) = &self.shared.store {
            store.stop(true);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.close();
    }
}

fn spawn(shared: &Arc<Shared>, name: &str, work: fn(&Arc<Shared>)) {
    let mine = shared.clone();
    let thread = thread::Builder::new().name(format!("{THREAD} {name}")).spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&mine))).is_err() {
            mine.fail(Broken::File("something in it that we didn't expect"));
        }
    });
    if thread.is_err() {
        shared.fail(Broken::File("no room for another player"));
    }
}

fn part<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    shared: &'scope Shared,
    name: &str,
    work: impl FnOnce() + Send + 'scope,
) {
    let thread =
        thread::Builder::new().name(format!("{THREAD} {name}")).spawn_scoped(scope, move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
                shared.fail(Broken::File("something in it that we didn't expect"));
            }
        });
    if thread.is_err() {
        shared.fail(Broken::File("no room for another player"));
    }
}

/// Reads packets from the file.
fn read(shared: &Arc<Shared>) {
    let opened = match (&shared.store, &shared.source) {
        (Some(store), _) => loop {
            match open(store) {
                // A jump before the start. It counts once the file is open.
                Err(Broken::Stopped) if !shared.lock().closed => store.stop(false),
                opened => break opened,
            }
        },
        (None, Some(source)) => {
            let awake = Arc::downgrade(shared);
            source.on_news(Box::new(move || {
                if let Some(shared) = awake.upgrade() {
                    // Whoever looks right now has the lock, and would miss it.
                    drop(shared.lock());
                    shared.news.notify_all();
                }
            }));
            source.open(&|| shared.lock().closed)
        }
        (None, None) => return,
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(Broken::Stopped) => return,
        Err(why) => return shared.fail(why),
    };
    let mut feed = opened.feed;

    let video = opened.head.first(Kind::Picture).map(Video::new).transpose();
    let voice = opened.head.first(Kind::Sound).map(Sound::new).transpose();
    let (video, voice) = match (video, voice) {
        // One of them is better than nothing.
        (Err(why), Err(_)) | (Err(why), Ok(None)) | (Ok(None), Err(why)) => {
            return shared.fail(why);
        }
        (video, voice) => (video.ok().flatten(), voice.ok().flatten()),
    };
    let mut state = shared.lock();
    state.queues[0].used = video.is_some();
    state.queues[1].used = voice.is_some();
    state.pictures_ended = video.is_none();
    state.sound_ended = voice.is_none();
    state.quarter_turns = video.as_ref().map_or(0, |video| video.track().quarter_turns);
    state.cover = opened.cover;
    state.head = Some(opened.head.clone());
    drop(state);
    shared.stage.tell(News::Head(opened.head));
    // Each part gets a thread of its own only if the film has that part.
    thread::scope(|scope| {
        if let Some(video) = video {
            part(scope, shared, "pictures", move || unpack_pictures(shared, video));
        }
        if let Some(voice) = voice {
            part(scope, shared, "sound", move || unpack_sound(shared, voice));
        }
        part(scope, shared, "show", move || show(shared));
        if let Err(why) = read_on(shared, &mut *feed) {
            shared.fail(why);
            // The others end once the player is closed.
        }
    });
}

fn read_on(shared: &Shared, feed: &mut dyn Feed) -> Result<(), Broken> {
    let mut turn = 0;
    let mut later = [false; 2];
    let mut state = shared.lock();
    loop {
        if state.closed {
            return Ok(());
        }
        if let Some(to) = state.jump.take() {
            turn = state.turn;
            later = [false; 2];
            if let Some(store) = &shared.store {
                store.stop(false);
            }
            drop(state);
            let there = feed.seek(to);
            state = shared.lock();
            match there {
                Err(Broken::Stopped) => {}
                other => other?,
            }
            continue;
        }
        let most = if state.played { AHEAD } else { AHEAD_AT_REST };
        // The kind with less in its queue comes first.
        let wanted = |kind: usize| {
            let queue = &state.queues[kind];
            queue.used && !queue.ended && !queue.is_full(most)
        };
        let mut kinds = [Kind::Picture, Kind::Sound];
        kinds.sort_by_key(|kind| {
            state.queues[*kind as usize].packets.back().map_or(Micros::MIN, |last| last.unpack_at)
        });
        let Some(kind) =
            kinds.into_iter().find(|kind| wanted(*kind as usize) && !later[*kind as usize])
        else {
            // Ask again once something changes.
            let asked = std::mem::take(&mut later);
            let most = if asked != [false; 2] { Some(Duration::from_millis(500)) } else { None };
            state = shared.wait(state, most);
            continue;
        };
        drop(state);
        let next = feed.next(kind);
        state = shared.lock();
        if state.turn != turn && state.jump.is_some() {
            // Someone jumped away while we read.
            match next {
                Err(Broken::Stopped) | Ok(_) => continue,
                Err(why) => return Err(why),
            }
        }
        match next {
            Ok(Next::Packet(packet)) => {
                state.end = state.end.max(packet.end());
                state.queues[kind as usize].push(packet);
                shared.news.notify_all();
            }
            Ok(Next::End) => {
                state.queues[kind as usize].ended = true;
                shared.news.notify_all();
            }
            Ok(Next::Later) => later[kind as usize] = true,
            Err(Broken::Stopped) if state.closed => return Ok(()),
            Err(Broken::Stopped) => {}
            Err(why) => return Err(why),
        }
    }
}

fn unpack_pictures(shared: &Shared, mut video: Video) {
    let mut turn = 0;
    let mut spare = None;
    let mut current: Option<Arc<Track>> = None;
    let mut state = shared.lock();
    loop {
        if state.closed {
            return;
        }
        if state.turn != turn {
            turn = state.turn;
            spare = None;
            drop(state);
            if let Err(why) = video.reset() {
                return shared.fail(why);
            }
            state = shared.lock();
            continue;
        }
        if state.pictures_ended || state.pictures.len() >= MOST_PICTURES {
            state = shared.wait(state, None);
            continue;
        }
        // Far behind? Then go on with the next picture that can be unpacked alone.
        let now = state.clock.now();
        let queue = &mut state.queues[0];
        if queue.packets.front().is_some_and(|packet| packet.at < now - SECOND / 2)
            && let Some(key) =
                queue.packets.iter().rposition(|packet| packet.key && packet.at <= now)
        {
            for _ in 0..key {
                queue.pop();
            }
        }
        let Some(packet) = queue.pop() else {
            if queue.ended {
                video.finish();
                state.pictures.extend(std::iter::from_fn(|| video.next()));
                // Behind the last picture, people still see it.
                if state.pictures.is_empty() && state.landing.is_some() {
                    state.pictures.extend(spare.take());
                }
                state.pictures_ended = true;
                shared.news.notify_all();
            } else {
                state = shared.wait(state, None);
            }
            continue;
        };
        let from = state.landing.unwrap_or(Micros::MIN);
        drop(state);
        shared.news.notify_all();
        if let Some(track) = packet
            .setup
            .as_ref()
            .filter(|track| current.as_ref().is_none_or(|now| !Arc::ptr_eq(now, track)))
        {
            // A website can change its mind about the quality before the first packet.
            if (current.is_some() || !video.track().is_unpacked_like(track))
                && let Err(why) = video.change(track)
            {
                return shared.fail(why);
            }
            current = Some(track.clone());
        }
        if let Err(why) = video.unpack(&packet) {
            return shared.fail(why);
        }
        state = shared.lock();
        if state.turn == turn {
            // Those before the place of a jump are only there to build the others.
            while let Some(picture) = video.next() {
                if picture.at + picture.length > from || picture.at >= from {
                    spare = None;
                    state.pictures.push_back(picture);
                } else {
                    spare = Some(picture);
                }
            }
            shared.news.notify_all();
        }
    }
}

/// The sound that is on its way to people.
#[derive(Default)]
struct Sent {
    /// How many samples there are in all, since the line was cleared.
    count: u64,
    /// The time in the film for some of them, oldest first.
    marks: VecDeque<(u64, Micros)>,
}

impl Sent {
    fn push(&mut self, frames: usize, at: Micros) {
        self.marks.push_back((self.count, at));
        self.count += frames as u64;
    }

    /// The time in the film of one sample. `until` is the time after the last one.
    fn time(&mut self, heard: u64, until: Micros) -> Option<Micros> {
        while self.marks.len() > 1 && self.marks[1].0 <= heard {
            self.marks.pop_front();
        }
        let (count, at) = *self.marks.front()?;
        let (next_count, next_at) = self.marks.get(1).copied().unwrap_or((self.count, until));
        let part = (heard.min(next_count) - count) as f64 / (next_count - count).max(1) as f64;
        Some(at + ((next_at - at) as f64 * part) as Micros)
    }
}

fn unpack_sound(shared: &Shared, mut voice: Sound) {
    let mut turn = u64::MAX;
    let mut line: Option<Box<dyn Line>> = None;
    let mut sent = Sent::default();
    let mut stretch = Stretch::default();
    // When the first sample in `stretch` is due, and whether anything is in there.
    let mut next: Option<Micros> = None;
    let mut start = 0;
    let mut playing = false;
    let mut loud = 0.0;
    let mut current: Option<Arc<Track>> = None;
    let mut state = shared.lock();
    loop {
        if state.closed {
            return;
        }
        let silent = state.loud <= 0.0 || !SPEEDS.contains(&state.speed);
        if state.turn != turn || silent != line.is_none() {
            // Start again: after a jump, or because someone turned the sound on or off. Without sound, the
            // pictures don't wait for us, and may have arrived already.
            start = state.landing.unwrap_or(state.clock.now());
            turn = state.turn;
            if let Some(line) = &mut line {
                line.clear();
                line.play(false);
            }
            if silent {
                line = None;
            } else if line.is_none() {
                line = Some(shared.stage.line());
            }
            (sent, next, playing) = (Sent::default(), None, false);
            stretch.reset();
            voice.reset(start);
            state.sound_until = start;
            state.sound_ended = false;
            let run = state.clock.is_running();
            state.clock.set(start);
            state.clock.run(run);
            state.settle();
            shared.news.notify_all();
        }
        let ended = state.queues[1].ended && state.queues[1].packets.is_empty();

        let Some(out) = &mut line else {
            // Nobody hears it, so don't unpack it. Only keep up with the clock.
            let now = state.clock.now();
            let queue = &mut state.queues[1];
            let mut gone = false;
            while queue.packets.len() > 1 && queue.packets[1].at <= now {
                queue.pop();
                gone = true;
            }
            if gone {
                shared.news.notify_all();
            }
            let until = queue.packets.back().map_or(now, Packet::end);
            state.sound_until = until;
            let over = ended || (state.queues[1].ended && now >= until);
            if over && !state.sound_ended {
                state.sound_ended = true;
                shared.news.notify_all();
            }
            let rest = state.runs().then_some(Duration::from_millis(100));
            state = shared.wait(state, rest);
            continue;
        };

        let runs = state.runs();
        if runs != playing {
            playing = runs;
            out.play(runs);
        }
        // Tell the clock what people hear.
        let heard = out.heard();
        if playing && heard > 0 && !state.sound_ended {
            let until = state.sound_until;
            if let Some(time) = sent.time(heard, until) {
                state.clock.hear(time, until);
                state.settle();
            }
        }
        let on_the_way = sound::length((sent.count - heard.min(sent.count)) as usize);
        if on_the_way >= SOUND_AHEAD || state.sound_ended {
            let rest = if playing { Some(Duration::from_millis(15)) } else { None };
            state = shared.wait(state, rest);
            continue;
        }
        let speed = state.speed;
        let wanted = state.loud;
        if let Some((mut frames, step)) = stretch.take(speed, !ended) {
            let at = next.unwrap_or(state.sound_until);
            // Louder or quieter bit by bit, or it clicks.
            let count = frames.len() as f32;
            for (index, frame) in frames.iter_mut().enumerate() {
                let loud = loud + (wanted - loud) * index as f32 / count;
                *frame = frame.map(|sample| (sample * loud).clamp(-1.0, 1.0));
            }
            loud = wanted;
            let until = at + (step * SECOND as f64 / f64::from(RATE)).round() as Micros;
            sent.push(frames.len(), at);
            out.write(&frames);
            next = Some(until);
            state.sound_until = until;
            // The one who shows pictures waits for the first sound.
            shared.news.notify_all();
            continue;
        }
        if ended {
            if heard >= sent.count || !playing {
                state.sound_ended = heard >= sent.count;
                if state.sound_ended {
                    // The pictures may go on longer.
                    state.clock.free();
                    state.settle();
                    shared.news.notify_all();
                }
            }
            let rest = if playing { Some(Duration::from_millis(5)) } else { None };
            if !state.sound_ended {
                state = shared.wait(state, rest);
            }
            continue;
        }
        let Some(packet) = state.queues[1].pop() else {
            let rest = if playing { Some(Duration::from_millis(15)) } else { None };
            state = shared.wait(state, rest);
            continue;
        };
        drop(state);
        shared.news.notify_all();
        if let Some(track) = packet
            .setup
            .as_ref()
            .filter(|track| current.as_ref().is_none_or(|now| !Arc::ptr_eq(now, track)))
        {
            // A website can change its mind about the quality before the first packet.
            if (current.is_some() || !voice.track().is_unpacked_like(track))
                && let Err(why) = voice.change(track)
            {
                return shared.fail(why);
            }
            current = Some(track.clone());
        }
        match voice.unpack(&packet) {
            Ok(ready) => {
                if !ready.frames.is_empty() && next.is_none() {
                    // The pictures can start first.
                    let silence =
                        (ready.at - start).clamp(0, 10 * SECOND) * Micros::from(RATE) / SECOND;
                    stretch.push(&vec![[0.0; 2]; silence as usize]);
                    next = Some(ready.at - silence * SECOND / Micros::from(RATE));
                }
                stretch.push(&ready.frames);
            }
            Err(why) => return shared.fail(why),
        }
        state = shared.lock();
    }
}

fn show(shared: &Shared) {
    let mut state = shared.lock();
    let mut last_end = 0;
    let mut told = Micros::MIN / 2;
    loop {
        if state.closed || state.broken {
            return;
        }
        let now = state.clock.now();
        let film = state.queues[0].used;

        if let Some(to) = state.landing {
            // Nothing moves before the first picture is there, and some sound with it.
            let picture = if film { state.pictures.pop_front() } else { None };
            let sound = !state.has_voice() || state.sound_until > to || state.queues[1].ended;
            let ready = picture.is_some() || (state.pictures_ended && state.pictures.is_empty());
            if ready
                && !sound
                && let Some(picture) = picture
            {
                state.pictures.push_front(picture);
                state = shared.wait(state, None);
                continue;
            }
            if !ready || !sound {
                state = shared.wait(state, None);
                continue;
            }
            let (turn, turns) = (state.turn, state.quarter_turns);
            if let Some(picture) = picture {
                last_end = picture.at + picture.length;
                drop(state);
                shared.news.notify_all();
                put(shared, &picture, turns);
                state = shared.lock();
            } else {
                last_end = to;
            }
            if state.turn != turn {
                continue;
            }
            state.landing = None;
            let told = std::mem::take(&mut state.told);
            let was = std::mem::replace(&mut state.stalled, false);
            state.settle();
            drop(state);
            shared.news.notify_all();
            if told {
                shared.stage.tell(News::Jumped(to));
            }
            if was || told {
                shared.stage.tell(News::Ready);
            }
            state = shared.lock();
            continue;
        }

        // Is something missing?
        let missing = |state: &State, kind: usize| {
            let queue = &state.queues[kind];
            queue.used && queue.packets.is_empty() && !queue.ended
        };
        if state.stalled {
            let enough = |queue: &Queue| {
                !queue.used || queue.ended || queue.length() >= ENOUGH || queue.bytes > AHEAD.1 / 2
            };
            let there = !state.pictures.is_empty() || !missing(&state, 0);
            let voice = !state.has_voice() || state.sound_until > now + SECOND / 50;
            if there && voice && state.queues.iter().all(enough) {
                state.stalled = false;
                state.settle();
                drop(state);
                shared.news.notify_all();
                shared.stage.tell(News::Ready);
                state = shared.lock();
            } else {
                state = shared.wait(state, None);
            }
            continue;
        }
        if state.runs() {
            let picture = state.pictures.is_empty()
                && !state.pictures_ended
                && missing(&state, 0)
                && now > last_end + LATE;
            let voice = missing(&state, 1)
                && if state.has_voice() {
                    now >= state.sound_until - 1_000
                } else {
                    now > state.sound_until + LATE
                };
            if picture || voice {
                state.stalled = true;
                state.settle();
                drop(state);
                shared.news.notify_all();
                shared.stage.tell(News::Stalled);
                state = shared.lock();
                continue;
            }
        }

        // Those that are late already don't get shown.
        while state.pictures.len() > 1 && state.pictures[1].at <= now {
            state.pictures.pop_front();
            shared.counts.dropped.fetch_add(1, Ordering::Relaxed);
        }
        if state.runs() && state.pictures.front().is_some_and(|picture| picture.at <= now) {
            let Some(picture) = state.pictures.pop_front() else { continue };
            last_end = picture.at + picture.length;
            let turns = state.quarter_turns;
            drop(state);
            shared.news.notify_all();
            put(shared, &picture, turns);
            state = shared.lock();
            continue;
        }

        let over = state.pictures_ended && state.pictures.is_empty() && state.sound_ended;
        if state.runs() && over && now >= last_end.max(state.sound_until.min(state.end)) {
            state.ended = true;
            let end = match &shared.source {
                // The website knows this end already.
                Some(source) => source.end(),
                None => state.end.max(now.min(state.end + SECOND)),
            };
            state.settle();
            state.clock.set(end);
            let known = state.end_known();
            let length = known.is_none_or(|known| known != end);
            if let Some(head) = &mut state.head {
                head.length = Some(end);
            }
            drop(state);
            if length && shared.source.is_none() {
                shared.stage.tell(News::Length(Some(end)));
            }
            shared.stage.tell(News::At(end));
            shared.stage.tell(News::Ended);
            state = shared.lock();
            continue;
        }

        if !state.runs() {
            state = shared.wait(state, None);
            continue;
        }
        if (now - told).abs() >= TICK.as_micros() as Micros {
            told = now;
            drop(state);
            shared.stage.tell(News::At(now));
            state = shared.lock();
        }
        let next = state.pictures.front().map(|picture| {
            let left = (picture.at - now).max(0) as f64 / state.speed.max(0.01);
            Duration::from_micros(left as u64 + 200)
        });
        state = shared.wait(state, Some(next.unwrap_or(TICK).min(TICK)));
    }
}

fn put(shared: &Shared, picture: &Picture, quarter_turns: u8) {
    let (points, width, height) = picture.to_screen(quarter_turns);
    if let (Ok(width), Ok(height), false) = (width.try_into(), height.try_into(), points.is_empty())
    {
        shared.counts.shown.fetch_add(1, Ordering::Relaxed);
        shared.stage.show(points, width, height);
    }
}
