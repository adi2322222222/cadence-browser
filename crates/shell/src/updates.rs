//! Looks for a new version in the background, and installs it when the window closes.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, SystemTime};

use hedgewren_core::IS_DEV;
use hedgewren_engine::EventLoopWaker;
use hedgewren_updater::{Error, Update};

use crate::fresh::Fresh;
use crate::rules::Shield;

/// Tests build versions with other numbers.
pub const VERSION: &str = match option_env!("HEDGEWREN_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
/// Only a build for a release has these two. Every other build looks for nothing.
const ADDRESS: Option<&str> = option_env!("HEDGEWREN_UPDATE_ADDRESS");
const KEY: Option<&str> = option_env!("HEDGEWREN_UPDATE_KEY");

/// Every start checks, but only once the first page had its turn.
const FIRST_WAIT: Duration = Duration::from_secs(5);
/// How often to see whether the next check is due. That is no single long wait, because the
/// computer can sleep in between.
const WAIT: Duration = Duration::from_secs(60 * 60);

pub struct Updates {
    source: Option<Source>,
    waker: Box<dyn EventLoopWaker>,
    /// Missing while the person doesn't allow it.
    worker: Option<Worker>,
    last_check: Option<SystemTime>,
    ready: Option<Update>,
    problem: Option<Error>,
    /// The block lists, which change without a new version.
    lists: Option<Fresh>,
}

#[derive(Clone, Copy)]
struct Source {
    address: &'static str,
    key: &'static str,
}

impl Source {
    fn updates(self, folder: PathBuf) -> Result<hedgewren_updater::Updates, Error> {
        hedgewren_updater::Updates::new(self.address, self.key, IS_DEV, VERSION, folder)
    }
}

struct Worker {
    /// Asks for a check right away. The worker stops when this is gone.
    ask: Sender<()>,
    /// Someone asked, and there is no answer yet.
    is_checking: Cell<bool>,
    news: Receiver<Result<Option<Update>, Error>>,
}

impl Updates {
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let source = ADDRESS.zip(KEY).filter(|_| is_installed());
        let source = source.map(|(address, key)| Source { address, key });
        let last_check = source.and_then(|_| hedgewren_updater::last_check(&folder()));
        Self { source, waker, worker: None, last_check, ready: None, problem: None, lists: None }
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
            self.ready = None;
            self.problem = None;
        } else if let Some(source) = self.source
            && self.worker.is_none()
        {
            let (ask, asked) = channel();
            let (sender, news) = channel();
            let waker = self.waker.clone_box();
            thread::spawn(move || {
                let tell = |answer| {
                    let _ = sender.send(answer);
                    waker.wake();
                };
                match source.updates(folder()) {
                    Ok(updates) => look(&updates, FIRST_WAIT, &asked, tell),
                    Err(error) => tell(Err(error)),
                }
            });
            self.worker = Some(Worker { ask, is_checking: Cell::new(false), news });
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
        while let Ok(answer) = worker.news.try_recv() {
            changed = true;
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

    /// The new version that is installed when the window closes.
    pub fn ready(&self) -> Option<&Update> {
        self.ready.as_ref()
    }

    /// Why the last check didn't work.
    pub fn problem(&self) -> Option<&Error> {
        self.problem.as_ref()
    }

    /// Installs the new version, if there is one, as soon as this program has ended.
    pub fn install(&self, start_again: bool) {
        if let Some(update) = &self.ready
            && let Err(error) = update.install(start_again)
        {
            eprintln!("hedgewren: can't install the update: {error}");
        }
    }
}

/// Whether the setup program put this copy here. It leaves the program that removes it.
pub fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|program| program.with_file_name("unins000.exe").exists())
}

fn folder() -> PathBuf {
    dirs::data_local_dir().unwrap_or_default().join(hedgewren_core::NAME).join("update")
}

/// Checks after `first_wait`, once a day, and whenever someone asks, until there is a new version or
/// someone stops it.
fn look(
    updates: &hedgewren_updater::Updates,
    first_wait: Duration,
    asked: &Receiver<()>,
    tell: impl Fn(Result<Option<Update>, Error>),
) {
    let mut wait = first_wait;
    let mut is_start = true;
    loop {
        match asked.recv_timeout(wait) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) if is_start || updates.wait().is_zero() => {}
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        }
        is_start = false;
        wait = WAIT;
        let is_wanted = || !matches!(asked.try_recv(), Err(TryRecvError::Disconnected));
        let answer = updates.check(is_wanted);
        let found = matches!(answer, Ok(Some(_)));
        tell(answer);
        if found {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    /// Nobody listens at this address.
    fn updates(folder: &tempfile::TempDir) -> hedgewren_updater::Updates {
        let key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let source = Source { address: "http://127.0.0.1:9", key };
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
        assert!(matches!(answers.try_recv(), Ok(Err(Error::Network(_)))));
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
        assert!(matches!(answers.recv_timeout(LONG), Ok(Err(Error::Network(_)))));
        drop(ask);
        worker.join().unwrap();
        assert!(answers.try_recv().is_err(), "it asked twice");
    }
}
