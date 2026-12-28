//! Looks for a new version in the background, and unpacks it next to this one. `ending.rs` puts it in
//! place when the window closes.

use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, SystemTime};

use hedgewren_core::IS_DEV;
use hedgewren_engine::EventLoopWaker;
use hedgewren_updater::{Error, Place, Step, Update};

use crate::fresh::Fresh;
use crate::rules::Shield;

/// Tests build versions with other numbers.
pub const VERSION: &str = match option_env!("HEDGEWREN_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
/// Only a build for a release has this. Every other build looks for nothing.
const ADDRESS: Option<&str> = option_env!("HEDGEWREN_UPDATE_ADDRESS");

/// Every start checks, but the window comes first.
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// How long to wait after a start without a connection, such as while Wi-Fi is still connecting. Each
/// time, it is twice as long.
const RETRY: Duration = Duration::from_secs(10);
/// How often to see whether the next check is due. That is no single long wait, because the
/// computer can sleep in between.
const WAIT: Duration = Duration::from_secs(60 * 60);

pub struct Updates {
    source: Option<Source>,
    waker: Box<dyn EventLoopWaker>,
    /// Missing while the person doesn't allow it.
    worker: Option<Worker>,
    last_check: Option<SystemTime>,
    /// How far the next version is.
    step: Option<Step>,
    ready: Option<Update>,
    problem: Option<Error>,
    /// The block lists, which change without a new version.
    lists: Option<Fresh>,
}

#[derive(Clone, Copy)]
struct Source {
    address: &'static str,
}

impl Source {
    fn updates(self, folder: PathBuf) -> Result<hedgewren_updater::Updates, Error> {
        let place = place().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        hedgewren_updater::Updates::new(self.address, IS_DEV, VERSION, folder, place)
    }
}

struct Worker {
    /// Asks for a check right away. The worker stops when this is gone.
    ask: Sender<()>,
    /// Someone asked, and there is no answer yet.
    is_checking: Cell<bool>,
    news: Receiver<News>,
}

enum News {
    Step(Step),
    Answer(Result<Option<Update>, Error>),
}

impl Updates {
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let source = ADDRESS.filter(|_| is_installed()).map(|address| Source { address });
        let last_check = source.and_then(|_| hedgewren_updater::last_check(&folder()));
        Self {
            source,
            waker,
            worker: None,
            last_check,
            step: None,
            ready: None,
            problem: None,
            lists: None,
        }
    }

    /// Keeps the block lists of `shield` fresh, too.
    pub fn with_lists(mut self, shield: Arc<Shield>) -> Self {
        self.lists = Some(Fresh::new(shield, self.waker.clone_box()));
        self
    }

    /// The block lists, if this copy keeps them fresh.
    pub fn lists(&self) -> Option<&Fresh> {
        self.lists.as_ref()
    }

    /// Whether this copy can update itself.
    pub fn is_possible(&self) -> bool {
        self.source.is_some()
    }

    /// Starts or stops looking for new versions.
    pub fn allow(&mut self, allowed: bool) {
        if let Some(lists) = &mut self.lists {
            lists.allow(allowed);
        }
        if !allowed {
            self.worker = None;
            self.step = None;
            self.ready = None;
            self.problem = None;
        } else if let Some(source) = self.source
            && self.worker.is_none()
        {
            let (ask, asked) = channel();
            let (sender, news) = channel();
            let waker = self.waker.clone_box();
            thread::spawn(move || {
                let tell = |news| {
                    let _ = sender.send(news);
                    waker.wake();
                };
                match source.updates(folder()) {
                    Ok(updates) => look(&updates, FIRST_WAIT, &asked, tell),
                    Err(error) => tell(News::Answer(Err(error))),
                }
            });
            self.worker = Some(Worker { ask, is_checking: Cell::new(false), news });
        }
    }

    /// Deletes a version that waits, because the person wants no new ones.
    pub fn forget_next(&self) {
        if self.source.is_some()
            && let Some(place) = place()
            && place.next().is_some()
            && let Err(error) = place.forget_next()
        {
            eprintln!("hedgewren: can't delete the new version: {error}");
        }
    }

    /// Looks for a new version right away.
    pub fn check_now(&self) {
        if let Some(lists) = &self.lists {
            lists.check_now();
        }
        if let Some(worker) = &self.worker {
            worker.is_checking.set(worker.ask.send(()).is_ok());
        }
    }

    /// Whether the answer to `check_now` is still to come.
    pub fn is_checking(&self) -> bool {
        self.worker.as_ref().is_some_and(|worker| worker.is_checking.get())
    }

    /// When the server last answered that there is nothing new.
    pub fn last_check(&self) -> Option<SystemTime> {
        self.last_check
    }

    /// Takes in what the worker found. Returns whether something changed.
    pub fn work(&mut self) -> bool {
        let Some(worker) = &self.worker else { return false };
        let mut changed = false;
        while let Ok(news) = worker.news.try_recv() {
            changed = true;
            let answer = match news {
                News::Step(step) => {
                    self.step = Some(step);
                    continue;
                }
                News::Answer(answer) => answer,
            };
            self.step = None;
            worker.is_checking.set(false);
            match answer {
                Ok(update) => {
                    self.last_check = hedgewren_updater::last_check(&folder());
                    self.ready = update;
                    self.problem = None;
                }
                Err(error) => {
                    eprintln!("hedgewren: {error}");
                    self.problem = Some(error);
                }
            }
        }
        changed
    }

    /// How far the next version is, while it is on its way.
    pub fn step(&self) -> Option<&Step> {
        self.step.as_ref()
    }

    /// The new version that goes in when the window closes.
    pub fn ready(&self) -> Option<&Update> {
        self.ready.as_ref()
    }

    /// Why the last check didn't work.
    pub fn problem(&self) -> Option<&Error> {
        self.problem.as_ref()
    }
}

/// Whether the setup program put this copy here. It leaves the program that removes it.
pub fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|program| program.with_file_name("unins000.exe").exists())
}

/// Where this copy is installed.
pub fn place() -> Option<Place> {
    Some(Place::new(std::env::current_exe().ok()?.parent()?.to_owned()))
}

fn folder() -> PathBuf {
    dirs::data_local_dir().unwrap_or_default().join(hedgewren_core::NAME).join("update")
}

/// Checks after `first_wait`, once a day, and whenever someone asks, until there is a new version or
/// someone stops it. Without a connection, it soon tries again.
fn look(
    updates: &hedgewren_updater::Updates,
    first_wait: Duration,
    asked: &Receiver<()>,
    tell: impl Fn(News),
) {
    let mut wait = first_wait;
    let mut retry = RETRY;
    // Whether the check at the start still needs an answer.
    let mut is_start = true;
    loop {
        match asked.recv_timeout(wait) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) if is_start || updates.wait().is_zero() => {}
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let last = Cell::new(None);
        let answer = updates.check(|step| {
            // Every part that arrives is a step, and nobody can see such a small one.
            let count = count(&step);
            if last.replace(Some(count)) != Some(count) {
                tell(News::Step(step));
            }
            !matches!(asked.try_recv(), Err(TryRecvError::Disconnected))
        });
        is_start &= matches!(answer, Err(Error::Network(_)));
        wait = WAIT;
        if is_start {
            wait = wait.min(retry);
            retry *= 2;
        }
        let found = matches!(answer, Ok(Some(_)));
        tell(News::Answer(answer));
        if found {
            return;
        }
    }
}

/// How far a new version is, out of 100.
pub fn count(step: &Step) -> u64 {
    match step {
        Step::Loading { loaded, all, .. } => loaded * 99 / (*all).max(1),
        Step::Unpacking { .. } => 100,
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    /// Nobody listens at this address.
    fn updates(folder: &tempfile::TempDir) -> hedgewren_updater::Updates {
        let source = Source { address: "http://127.0.0.1:9" };
        source.updates(folder.path().to_owned()).unwrap()
    }

    #[test]
    fn turning_updates_off_stops_the_worker() {
        let folder = tempfile::tempdir().unwrap();
        let (ask, asked) = channel();
        drop(ask);
        look(&updates(&folder), LONG, &asked, |_| panic!("it still asked"));
    }

    #[test]
    fn asking_checks_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let (ask, asked) = channel();
        let (sender, answers) = channel();
        ask.send(()).unwrap();
        drop(ask);
        look(&updates(&folder), LONG, &asked, |answer| sender.send(answer).unwrap());
        assert!(matches!(answers.try_recv(), Ok(News::Answer(Err(Error::Network(_))))));
        assert!(answers.try_recv().is_err(), "it asked twice");
    }

    #[test]
    fn every_start_checks_even_if_the_last_check_was_a_moment_ago() {
        let folder = tempfile::tempdir().unwrap();
        let updates = updates(&folder);
        File::create(folder.path().join("checked")).unwrap();
        assert!(!updates.wait().is_zero(), "that would be time for the daily check anyway");
        let (ask, asked) = channel();
        let (sender, answers) = channel();
        let worker = thread::spawn(move || {
            look(&updates, Duration::from_millis(1), &asked, |answer| sender.send(answer).unwrap());
        });
        assert!(matches!(answers.recv_timeout(LONG), Ok(News::Answer(Err(Error::Network(_))))));
        drop(ask);
        worker.join().unwrap();
        assert!(answers.try_recv().is_err(), "it asked twice");
    }
}
