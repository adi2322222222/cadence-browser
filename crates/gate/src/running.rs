//! Knows which page processes run and asks them what they use their memory for.
//!
//! Servo's own memory profiler tells whoever asks how much every open page takes, together with its
//! address. So a page process only gets to its own [`Gate`], which listens to where it can be asked
//! and to nothing else.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use log::warn;
use profile_traits::mem::{ProcessReports, ProfilerMsg, Reporter, ReporterRequest, ReportsChan};
use servo_base::generic_channel::{GenericReceiver, ReceiveError, TryReceiveError, channel};
use servo_base::id::WebViewId;

use crate::Gate;
use crate::gate::lock;

/// A page process has one for its pages and one for every worker. Whoever wants more doesn't get to
/// fill up the memory of the browser.
const MOST_REPORTERS: usize = 32;

/// How long a page may take to answer. After that it is busy with its scripts.
const PATIENCE: Duration = Duration::from_secs(2);

static RUNNING: LazyLock<Mutex<HashMap<u64, Entry>>> = LazyLock::new(Mutex::default);

struct Entry {
    gate: Gate,
    /// The number that the system gave the process, once it runs.
    process: Option<u32>,
    reporters: Vec<(String, Reporter)>,
    /// Whether it still has a question that it didn't answer.
    is_asked: bool,
}

/// A process with pages of one website.
#[derive(Clone, Debug)]
pub struct Running {
    /// For [`ask`]. No other process ever has it.
    pub number: u64,
    /// The number that the system gave it. Later, another program can get the same one.
    pub process: u32,
    /// The website, or `None` for pages without an address, such as `data:` pages.
    pub site: Option<String>,
    /// Whether the pages filled a tab. Otherwise they are parts of a page of another website.
    pub fills_tab: bool,
    /// The website that is or was in the tab around them. Pages without an address have a made-up one.
    pub tab_site: String,
    /// The tabs that its pages are or were in, also those that are closed.
    pub tabs: HashSet<WebViewId>,
}

/// What the pages in one process use memory for, in bytes. They say so themselves, so it may be wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The scripts and everything that they remember.
    pub scripts: u64,
    /// The texts and elements that the page consists of.
    pub contents: u64,
    /// Where everything goes and how it looks.
    pub layout: u64,
    pub pictures: u64,
    /// Whether some scripts were too busy to answer in time, so that their part is missing.
    pub is_busy: bool,
}

/// All page processes that run now.
pub fn running() -> Vec<Running> {
    let entries: Vec<_> = {
        let running = lock(&RUNNING);
        running.values().filter_map(|entry| Some((entry.gate.clone(), entry.process?))).collect()
    };
    let describe = |(gate, process): (Gate, u32)| Running {
        number: gate.number,
        process,
        site: gate.site(),
        fills_tab: gate.fills_tab(),
        tab_site: gate.tab().site.to_string(),
        tabs: gate.tabs(),
    };
    entries.into_iter().map(describe).collect()
}

/// Asks the process with this [`Running::number`] what it uses memory for. `answer` gets `None` if it is
/// too busy to say so, or gone.
pub fn ask(number: u64, answer: impl FnOnce(Option<Parts>) + Send + 'static) {
    let (requests, receiver) = {
        let mut running = lock(&RUNNING);
        let Some(entry) = running.get_mut(&number).filter(|entry| !entry.is_asked) else {
            drop(running);
            return answer(None);
        };
        let (sender, receiver) = channel().expect("can create a channel");
        let request = |(_, Reporter(ask)): &(String, Reporter)| {
            (ask.clone(), ReporterRequest { reports_channel: ReportsChan(sender.clone()) })
        };
        entry.is_asked = true;
        let requests: Vec<_> = entry.reporters.iter().map(request).collect();
        (requests, receiver)
    };
    let count = requests.len();
    let wait = move || {
        // A hacked page may never take this, and then only this thread waits. It ends with the page.
        for (ask, request) in requests {
            let _ = ask.send(request);
        }
        answer(collect(&receiver, count, Instant::now() + PATIENCE));
        // The page takes it badly if nobody is there any more to hear what it has to say.
        while !receiver.recv().is_err_and(|error| is_over(&error)) {}
        if let Some(entry) = lock(&RUNNING).get_mut(&number) {
            entry.is_asked = false;
        }
    };
    thread::Builder::new().name("Memory of a page".into()).spawn(wait).expect("can start a thread");
}

/// Adds up the `count` answers that arrive until `end`.
fn collect(answers: &GenericReceiver<ProcessReports>, count: usize, end: Instant) -> Option<Parts> {
    let mut parts = Parts::default();
    let mut knows_something = false;
    for _ in 0..count {
        match answers.try_recv_timeout(end.saturating_duration_since(Instant::now())) {
            // One of them always answers at once, but only with what the whole process takes.
            Ok(answer) => knows_something |= parts.add(&answer),
            Err(TryReceiveError::Empty) => {
                parts.is_busy = true;
                break;
            }
            Err(TryReceiveError::ReceiveError(error)) if is_over(&error) => break,
            Err(TryReceiveError::ReceiveError(_)) => {}
        }
    }
    knows_something.then_some(parts)
}

/// Whether nothing can come any more.
fn is_over(error: &ReceiveError) -> bool {
    !matches!(error, ReceiveError::DeserializationFailed(_))
}

impl Parts {
    /// Returns whether there was something in the answer that has a place here.
    fn add(&mut self, answer: &ProcessReports) -> bool {
        let mut has_known = false;
        for report in &answer.reports {
            let path: Vec<_> = report.path.iter().map(String::as_str).collect();
            // Each path begins with the addresses of the pages.
            let part = match path.get(1..).unwrap_or_default() {
                // This is only an area without any memory behind it.
                ["js", "gc-heap", "decommitted", ..] => continue,
                ["js", "dom", ..] => &mut self.contents,
                ["js", ..] => &mut self.scripts,
                ["layout-thread", ..] => &mut self.layout,
                ["image-cache", ..] => &mut self.pictures,
                _ => continue,
            };
            *part = part.saturating_add(report.size as u64);
            has_known = true;
        }
        has_known
    }

    /// All of it together.
    pub fn sum(&self) -> u64 {
        [self.contents, self.layout, self.pictures]
            .into_iter()
            .fold(self.scripts, u64::saturating_add)
    }
}

/// Announces the process behind this gate.
pub(crate) fn begin(gate: &Gate) {
    let entry = Entry { gate: gate.clone(), process: None, reporters: Vec::new(), is_asked: false };
    lock(&RUNNING).insert(gate.number, entry);
}

/// The process behind the gate with this number has ended.
pub(crate) fn end(number: u64) {
    lock(&RUNNING).remove(&number);
}

/// The process behind the gate has got this number from the system.
pub(crate) fn note_process(gate: u64, process: u32) {
    if let Some(entry) = lock(&RUNNING).get_mut(&gate) {
        entry.process = Some(process);
    }
}

/// Takes what a page process tells its memory profiler.
pub(crate) fn hear(gate: u64, message: ProfilerMsg) {
    let mut running = lock(&RUNNING);
    let Some(entry) = running.get_mut(&gate) else { return };
    match message {
        ProfilerMsg::RegisterReporter(name, reporter) => {
            entry.reporters.retain(|(other, _)| *other != name);
            if entry.reporters.len() < MOST_REPORTERS {
                entry.reporters.push((name, reporter));
            }
        }
        ProfilerMsg::UnregisterReporter(name) => {
            entry.reporters.retain(|(other, _)| *other != name)
        }
        // Only the browser may ask, and the page process doesn't decide about other processes.
        ProfilerMsg::Report(_) | ProfilerMsg::Exit => {
            warn!("Refused what a page asked the memory profiler for");
        }
    }
}
