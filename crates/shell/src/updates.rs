//! Looks for a new version in the background, and installs it when the window closes.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use hedgewren_engine::EventLoopWaker;
use hedgewren_updater::{Error, Update};

/// Tests build versions with other numbers.
pub const VERSION: &str = match option_env!("HEDGEWREN_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
/// Only a build for a release has these two. Every other build looks for nothing.
const ADDRESS: Option<&str> = option_env!("HEDGEWREN_UPDATE_ADDRESS");
const KEY: Option<&str> = option_env!("HEDGEWREN_UPDATE_KEY");

/// The first check waits until the first page had its turn.
const FIRST_WAIT: Duration = Duration::from_secs(15);
/// How often to see whether the next check is due. That is no single long wait, because the
/// computer can sleep in between.
const WAIT: Duration = Duration::from_secs(60 * 60);

pub struct Updates {
    source: Option<Source>,
    waker: Box<dyn EventLoopWaker>,
    /// Missing while the person doesn't allow it.
    worker: Option<Worker>,
    ready: Option<Update>,
    problem: Option<Error>,
}

#[derive(Clone, Copy)]
struct Source {
    address: &'static str,
    key: &'static str,
}

struct Worker {
    /// The worker stops when this is gone.
    _stop: Sender<()>,
    news: Receiver<Result<Option<Update>, Error>>,
}

impl Updates {
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let source = ADDRESS.zip(KEY).filter(|_| is_installed());
        let source = source.map(|(address, key)| Source { address, key });
        Self { source, waker, worker: None, ready: None, problem: None }
    }

    /// Whether this copy can update itself.
    pub fn is_possible(&self) -> bool {
        self.source.is_some()
    }

    /// Starts or stops looking for new versions.
    pub fn allow(&mut self, allowed: bool) {
        if !allowed {
            self.worker = None;
            self.ready = None;
            self.problem = None;
        } else if let Some(source) = self.source
            && self.worker.is_none()
        {
            let (stop, stopped) = channel();
            let (sender, news) = channel();
            let waker = self.waker.clone_box();
            thread::spawn(move || {
                look(source, &stopped, |answer| {
                    let _ = sender.send(answer);
                    waker.wake();
                });
            });
            self.worker = Some(Worker { _stop: stop, news });
        }
    }

    /// Takes in what the worker found. Returns whether something changed.
    pub fn work(&mut self) -> bool {
        let Some(worker) = &self.worker else { return false };
        let mut changed = false;
        while let Ok(answer) = worker.news.try_recv() {
            changed = true;
            match answer {
                Ok(update) => {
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
fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|program| program.with_file_name("unins000.exe").exists())
}

fn folder() -> PathBuf {
    dirs::data_local_dir().unwrap_or_default().join("Hedgewren").join("update")
}

/// Checks whenever it is time, until there is a new version or someone stops it.
fn look(
    Source { address, key }: Source,
    stopped: &Receiver<()>,
    tell: impl Fn(Result<Option<Update>, Error>),
) {
    let updates = match hedgewren_updater::Updates::new(address, key, VERSION, folder()) {
        Ok(updates) => updates,
        Err(error) => return tell(Err(error)),
    };
    let mut wait = FIRST_WAIT;
    while stopped.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
        wait = WAIT;
        if !updates.wait().is_zero() {
            continue;
        }
        let answer = updates.check();
        let found = matches!(answer, Ok(Some(_)));
        tell(answer);
        if found {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_updates_off_stops_the_worker() {
        let key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let source = Source { address: "http://127.0.0.1:9", key };
        let (stop, stopped) = channel();
        drop(stop);
        look(source, &stopped, |_| panic!("it still asked"));
    }
}
