//! The part in the browser: takes the sound of all pages, mixes it, and knows where it comes from.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use log::warn;
use servo_base::generic_channel::GenericSender;
use servo_base::id::WebViewId;

use crate::device::{self, Device};
use crate::{Answer, Frame, MOST_AT_ONCE, MOST_LINES, MOST_WAITING, Order, RATE, lock};

/// Anything quieter than this counts as silence: -60 dB.
const SILENCE: f32 = 0.001;
/// A tab still sounds this long after the last sound, or its sign would blink between two words.
const ECHO: Duration = Duration::from_millis(1500);
/// How long the loudspeakers stay open after the last sound. Opening them takes a moment.
const REST: Duration = Duration::from_secs(4);
/// How often someone looks after everything while something plays.
const ROUND: Duration = Duration::from_millis(200);
/// How long we wait after the loudspeakers couldn't open.
const RETRY: Duration = Duration::from_secs(3);

type Key = (u64, u32);
type OnChange = Arc<dyn Fn() + Send + Sync>;

static MIXER: LazyLock<Arc<Mixer>> = LazyLock::new(Arc::default);

#[derive(Default)]
pub(crate) struct Mixer {
    mix: Mutex<Mix>,
    news: Condvar,
}

#[derive(Default)]
pub(crate) struct Mix {
    lines: HashMap<Key, Line>,
    muted: HashSet<WebViewId>,
    /// The tabs that people were told about.
    sounding: HashSet<WebViewId>,
    /// When the newest frames went to the loudspeakers, and how long it takes until the last of them
    /// comes out.
    passed: Option<(Instant, Duration)>,
    is_awake: bool,
    on_change: Option<OnChange>,
}

#[derive(Default)]
struct Line {
    tab: Option<WebViewId>,
    waiting: VecDeque<Frame>,
    turn: u32,
    is_playing: bool,
    /// How many frames went to the loudspeakers.
    gone: u64,
    /// How loud it is now. It goes up and down bit by bit, or it clicks.
    loud: f32,
    /// When it wasn't silent the last time.
    sounded: Option<Instant>,
}

impl Mix {
    /// Fills `out` with the next frames. `delay` is how long it takes until the first one is heard.
    pub(crate) fn fill(&mut self, out: &mut [Frame], now: Instant, delay: Duration) {
        out.fill([0.0; 2]);
        if out.is_empty() {
            return;
        }
        let step = 1.0 / out.len() as f32;
        for line in self.lines.values_mut().filter(|line| line.is_playing) {
            let wanted =
                if line.tab.is_some_and(|tab| !self.muted.contains(&tab)) { 1.0 } else { 0.0 };
            let count = out.len().min(line.waiting.len());
            let mut loudest = 0_f32;
            for (index, (out, frame)) in out.iter_mut().zip(line.waiting.drain(..count)).enumerate()
            {
                let loud = line.loud + (wanted - line.loud) * index as f32 * step;
                loudest = loudest.max(frame[0].abs()).max(frame[1].abs());
                out[0] += frame[0] * loud;
                out[1] += frame[1] * loud;
            }
            line.loud = wanted;
            line.gone += count as u64;
            if loudest > SILENCE {
                line.sounded = Some(now);
            }
        }
        for frame in out.iter_mut() {
            *frame = frame.map(|sample| sample.clamp(-1.0, 1.0));
        }
        let length = Duration::from_secs_f64(out.len() as f64 / f64::from(RATE));
        self.passed = Some((now, delay + length));
    }

    /// How many frames of a line people have heard.
    fn heard(&self, line: &Line) -> u64 {
        let on_the_way =
            self.passed.map_or(Duration::ZERO, |(at, delay)| delay.saturating_sub(at.elapsed()));
        line.gone.saturating_sub((on_the_way.as_secs_f64() * f64::from(RATE)) as u64)
    }

    fn is_playing(&self) -> bool {
        self.lines.values().any(|line| line.is_playing)
    }

    /// Whether other tabs sound than the ones that people know of.
    fn is_news(&mut self, now: Instant) -> bool {
        let sounds =
            |line: &Line| line.sounded.is_some_and(|at| now.saturating_duration_since(at) < ECHO);
        let sounding = self.lines.values().filter(|line| line.is_playing && sounds(line));
        let sounding: HashSet<_> = sounding.filter_map(|line| line.tab).collect();
        let is_news = sounding != self.sounding;
        self.sounding = sounding;
        is_news
    }
}

impl Mixer {
    /// Something plays, so someone has to look after it.
    fn wake(self: &Arc<Self>, mix: &mut Mix) {
        self.news.notify_all();
        if std::mem::replace(&mut mix.is_awake, true) {
            return;
        }
        let mixer = self.clone();
        if let Err(error) = thread::Builder::new().name("Sound".into()).spawn(move || mixer.run()) {
            warn!("No sound, because no thread can start: {error}");
            mix.is_awake = false;
        }
    }

    /// Runs while something plays, and a bit longer.
    fn run(self: Arc<Self>) {
        let mut device: Option<Device> = None;
        let mut failed: Option<Instant> = None;
        let mut played = Instant::now();
        loop {
            let now = Instant::now();
            let mut mix = lock(&self.mix);
            if mix.is_playing() {
                played = now;
            } else if now - played > REST {
                mix.passed = None;
                mix.is_awake = false;
                return;
            }
            let on_change = mix.on_change.clone().filter(|_| mix.is_news(now));
            drop(mix);
            if let Some(on_change) = on_change {
                on_change();
            }
            if device.as_ref().is_some_and(Device::is_broken) {
                // Someone pulled out the headphones, for example. The next one is there at once.
                device = None;
                failed = None;
            }
            if device.is_none() && failed.is_none_or(|failed| failed.elapsed() > RETRY) {
                device = device::open(&self);
                failed = device.is_none().then(Instant::now);
            }
            if device.is_some() {
                let mix = lock(&self.mix);
                drop(self.news.wait_timeout(mix, ROUND).unwrap_or_else(PoisonError::into_inner));
            } else {
                // Without loudspeakers, films still go on.
                self.play_for_nobody(ROUND);
            }
        }
    }

    /// Takes as many frames as loudspeakers would.
    fn play_for_nobody(&self, length: Duration) {
        let start = Instant::now();
        let mut frames = [[0.0; 2]; MOST_AT_ONCE];
        let mut done = 0;
        while start.elapsed() < length {
            thread::sleep(Duration::from_millis(10));
            let due = (start.elapsed().as_secs_f64() * f64::from(RATE)) as usize;
            while done < due {
                let count = (due - done).min(frames.len());
                lock(&self.mix).fill(&mut frames[..count], Instant::now(), Duration::ZERO);
                done += count;
            }
        }
    }

    #[cfg(any(windows, test))]
    pub(crate) fn fill(&self, out: &mut [Frame], delay: Duration) {
        lock(&self.mix).fill(out, Instant::now(), delay);
    }

    fn take(
        self: &Arc<Self>,
        process: u64,
        order: Order,
        tab: impl FnOnce((u32, u32)) -> Option<WebViewId>,
    ) -> Option<Answer> {
        let mut mix = lock(&self.mix);
        match order {
            Order::Open { line, page } => {
                let mine = mix.lines.keys().filter(|(owner, _)| *owner == process).count();
                if mine < MOST_LINES {
                    let new = Line { tab: tab(page), ..Line::default() };
                    mix.lines.insert((process, line), new);
                }
            }
            Order::Write { line, frames } => {
                let line = mix.lines.get_mut(&(process, line))?;
                let room = MOST_WAITING.saturating_sub(line.waiting.len());
                // A hacked page could send noise that harms loudspeakers.
                let clean = |frame: Frame| {
                    frame.map(
                        |sample| if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 },
                    )
                };
                line.waiting.extend(frames.into_iter().take(room).map(clean));
            }
            Order::Play { line, play } => {
                let line = mix.lines.get_mut(&(process, line))?;
                line.is_playing = play;
                if play {
                    self.wake(&mut mix);
                }
            }
            Order::Clear { line, turn } => {
                let line = mix.lines.get_mut(&(process, line))?;
                line.waiting.clear();
                (line.gone, line.turn, line.loud) = (0, turn, 0.0);
            }
            Order::Ask { line: number } => {
                let Some(line) = mix.lines.get(&(process, number)) else {
                    return Some(Answer { line: number, turn: 0, heard: 0 });
                };
                return Some(Answer { line: number, turn: line.turn, heard: mix.heard(line) });
            }
            Order::Close { line } => {
                mix.lines.remove(&(process, line));
            }
        }
        None
    }
}

/// Where the sound of one page process arrives. When this goes, its sound ends.
pub struct Desk {
    process: u64,
    answers: GenericSender<Answer>,
    mixer: Arc<Mixer>,
}

impl Desk {
    /// `process` is a number that no other page process has.
    pub fn new(process: u64, answers: GenericSender<Answer>) -> Self {
        Self { process, answers, mixer: MIXER.clone() }
    }

    /// Does what the page asks for. `tab` knows in which tab a page is. Nobody hears a page that isn't
    /// in one.
    pub fn take(&self, order: Order, tab: impl FnOnce((u32, u32)) -> Option<WebViewId>) {
        if let Some(answer) = self.mixer.take(self.process, order, tab) {
            let _ = self.answers.send(answer);
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        lock(&self.mixer.mix).lines.retain(|(process, _), _| *process != self.process);
    }
}

/// `on_change` runs whenever a tab starts or stops to sound, on a thread of its own.
pub fn on_change(on_change: impl Fn() + Send + Sync + 'static) {
    lock(&MIXER.mix).on_change = Some(Arc::new(on_change));
}

/// Whether sound comes from a tab, also if it is muted.
pub fn is_sounding(tab: WebViewId) -> bool {
    lock(&MIXER.mix).sounding.contains(&tab)
}

pub fn is_muted(tab: WebViewId) -> bool {
    lock(&MIXER.mix).muted.contains(&tab)
}

pub fn mute(tab: WebViewId, mute: bool) {
    let mut mix = lock(&MIXER.mix);
    if mute {
        mix.muted.insert(tab);
    } else {
        mix.muted.remove(&tab);
    }
}

#[cfg(test)]
mod tests {
    use servo_base::id::{PainterId, PipelineNamespace, PipelineNamespaceId};

    use super::*;

    const PAGE: (u32, u32) = (1, 2);

    fn start(mixer: &Arc<Mixer>, process: u64, tab: Option<WebViewId>) {
        // Nobody has to look after these.
        lock(&mixer.mix).is_awake = true;
        mixer.take(process, Order::Open { line: 0, page: PAGE }, |page| {
            tab.filter(|_| page == PAGE)
        });
        mixer.take(process, Order::Play { line: 0, play: true }, |_| None);
    }

    fn write(mixer: &Arc<Mixer>, process: u64, sample: f32, count: usize) {
        mixer.take(process, Order::Write { line: 0, frames: vec![[sample; 2]; count] }, |_| None);
    }

    fn fill(mixer: &Mixer) -> Vec<Frame> {
        let mut out = vec![[9.0; 2]; 480];
        mixer.fill(&mut out, Duration::ZERO);
        out
    }

    #[test]
    fn mixes_and_mutes() {
        let mixer = Arc::new(Mixer::default());
        PipelineNamespace::install(PipelineNamespaceId(1));
        let (one, two) = (WebViewId::new(PainterId::next()), WebViewId::new(PainterId::next()));
        start(&mixer, 1, Some(one));
        start(&mixer, 2, Some(two));
        // Pages outside of tabs can't be heard, and neither can noise that isn't a number.
        start(&mixer, 3, None);
        write(&mixer, 1, 0.25, 4_800);
        write(&mixer, 2, 0.5, 4_800);
        write(&mixer, 3, 1.0, 4_800);
        let first = fill(&mixer);
        assert_eq!(first[0], [0.0; 2], "starts softly");
        assert_eq!(fill(&mixer)[100], [0.75; 2]);
        assert!(lock(&mixer.mix).is_news(Instant::now()));
        assert_eq!(lock(&mixer.mix).sounding, HashSet::from([one, two]));

        lock(&mixer.mix).muted.insert(two);
        fill(&mixer);
        assert_eq!(fill(&mixer)[100], [0.25; 2]);
        assert!(!lock(&mixer.mix).is_news(Instant::now()), "muted tabs still have a sign");

        // Too much at once doesn't get louder than loudspeakers can.
        lock(&mixer.mix).muted.clear();
        mixer.take(1, Order::Clear { line: 0, turn: 1 }, |_| None);
        mixer.take(2, Order::Clear { line: 0, turn: 1 }, |_| None);
        write(&mixer, 1, 7.0, 960);
        write(&mixer, 2, f32::NAN, 960);
        fill(&mixer);
        assert_eq!(fill(&mixer)[100], [1.0; 2]);
        assert_eq!(fill(&mixer)[100], [0.0; 2]);

        mixer.take(1, Order::Close { line: 0 }, |_| None);
        assert!(lock(&mixer.mix).is_news(Instant::now()));
        assert_eq!(lock(&mixer.mix).sounding, HashSet::from([two]));
    }

    #[test]
    fn counts_what_people_hear() {
        let mixer = Arc::new(Mixer::default());
        start(&mixer, 1, None);
        write(&mixer, 1, 0.5, 700);
        let ask = |mixer: &Arc<Mixer>| mixer.take(1, Order::Ask { line: 0 }, |_| None).unwrap();
        assert_eq!(ask(&mixer), Answer { line: 0, turn: 0, heard: 0 });
        lock(&mixer.mix).fill(&mut [[0.0; 2]; 480], Instant::now(), Duration::from_secs(1));
        assert_eq!(ask(&mixer).heard, 0, "it comes out only in a second");
        lock(&mixer.mix).fill(
            &mut [[0.0; 2]; 480],
            Instant::now() - Duration::from_secs(1),
            Duration::ZERO,
        );
        assert_eq!(ask(&mixer).heard, 700);
        mixer.take(1, Order::Clear { line: 0, turn: 5 }, |_| None);
        assert_eq!(ask(&mixer), Answer { line: 0, turn: 5, heard: 0 });
        // Nobody can fill the memory of the browser.
        for _ in 0..100 {
            write(&mixer, 1, 0.5, MOST_AT_ONCE);
        }
        assert_eq!(lock(&mixer.mix).lines[&(1, 0)].waiting.len(), MOST_WAITING);
        for line in 0..1_000 {
            mixer.take(1, Order::Open { line, page: PAGE }, |_| None);
        }
        assert_eq!(lock(&mixer.mix).lines.len(), MOST_LINES);
    }

    #[test]
    fn a_page_plays_through_the_whole_way() {
        let (connection, orders, answers) = crate::connect();
        crate::page::install(connection);
        let desk = Desk::new(77, answers);
        let watch = thread::spawn(move || {
            while let Ok(order) = orders.recv() {
                desk.take(order, |_| None);
            }
        });
        let mut line = crate::page::Line::new(PAGE);
        line.write(&vec![[0.5; 2]; 9_600]);
        line.play(true);
        let start = Instant::now();
        while line.heard() < 9_600 {
            assert!(start.elapsed() < Duration::from_secs(5), "heard {}", line.heard());
            thread::sleep(Duration::from_millis(5));
        }
        let took = start.elapsed();
        assert!((150..800).contains(&took.as_millis()), "{took:?}");
        line.clear();
        assert_eq!(line.heard(), 0);
        drop(line);
        drop(watch);
    }
}
