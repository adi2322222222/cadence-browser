//! Takes fresh block lists in the background, without a new version of the browser.

use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use hedgewren_engine::EventLoopWaker;
use hedgewren_lists::{Source, Store, check};

use crate::rules::Shield;
use crate::updates::VERSION;

/// Only a build for a release has it. Every other build takes no lists.
const ADDRESS: Option<&str> = option_env!("HEDGEWREN_LISTS_ADDRESS");

/// Every start asks, but only once the first page had its turn.
const FIRST_WAIT: Duration = Duration::from_secs(15);
/// How often to see whether the next check is due. That is no single long wait, because the
/// computer can sleep in between.
const WAIT: Duration = Duration::from_secs(60 * 60);
/// How long to wait after a check. Asking more often would tell the server more about when the
/// browser is in use.
const BETWEEN_CHECKS: Duration = Duration::from_secs(24 * 60 * 60);

/// What is known about the lists that the browser uses.
#[derive(Clone, Copy, Default)]
pub struct State {
    /// In seconds since 1970.
    pub made: u64,
    pub last_check: Option<SystemTime>,
}

pub struct Fresh {
    address: Option<&'static str>,
    shield: Arc<Shield>,
    waker: Box<dyn EventLoopWaker>,
    state: Arc<Mutex<State>>,
    /// Missing while the person doesn't allow it. Asks for a check right away.
    worker: Option<Sender<()>>,
}

impl Fresh {
    /// Takes the lists that came with an earlier check, if there are newer ones than the browser's
    /// own.
    pub fn new(shield: Arc<Shield>, waker: Box<dyn EventLoopWaker>) -> Self {
        let address = ADDRESS.filter(|_| crate::updates::is_installed());
        let state = Arc::new(Mutex::new(State::default()));
        let store = Store::new(folder(), VERSION);
        let loaded = store.load();
        use_logs(&store);
        *lock(&state) = State { made: store.made(), last_check: store.last_check() };
        match loaded {
            Some(blocker) => shield.use_lists(blocker),
            // The browser was updated, and its own rules have to be made again from the lists.
            None => {
                lock(&state).made = hedgewren_lists::built_in_made();
                let (shield, state, waker) = (shield.clone(), state.clone(), waker.clone_box());
                thread::spawn(move || match Store::new(folder(), VERSION).rebuild() {
                    Ok(Some(blocker)) => {
                        shield.use_lists(blocker);
                        lock(&state).made = Store::new(folder(), VERSION).made();
                        waker.wake();
                    }
                    Ok(None) => {}
                    Err(error) => eprintln!("hedgewren: {error}"),
                });
            }
        }
        Self { address, shield, waker, state, worker: None }
    }

    /// Whether this copy takes fresh lists.
    pub fn is_possible(&self) -> bool {
        self.address.is_some()
    }

    pub fn state(&self) -> State {
        *lock(&self.state)
    }

    /// Starts or stops asking for new lists.
    pub fn allow(&mut self, allowed: bool) {
        if !allowed {
            self.worker = None;
        } else if let Some(address) = self.address
            && self.worker.is_none()
        {
            let (ask, asked) = channel::<()>();
            let (shield, state, waker) =
                (self.shield.clone(), self.state.clone(), self.waker.clone_box());
            thread::spawn(move || {
                let store = Store::new(folder(), VERSION);
                let source = Source::new(address);
                let mut wait = FIRST_WAIT;
                let mut is_start = true;
                loop {
                    let is_asked = match asked.recv_timeout(wait) {
                        Ok(()) => true,
                        Err(RecvTimeoutError::Timeout) => false,
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    wait = WAIT;
                    let is_due = store.last_check().is_none_or(|last| {
                        // A time in the future comes from a wrong clock. Then it is safer to ask.
                        last.elapsed().map_or(true, |since| since >= BETWEEN_CHECKS)
                    });
                    if !(is_asked || is_start || is_due) {
                        continue;
                    }
                    is_start = false;
                    match check(&source, &store) {
                        Ok(Some(blocker)) => {
                            shield.use_lists(blocker);
                            use_logs(&store);
                        }
                        Ok(None) => {}
                        Err(error) => eprintln!("hedgewren: {error}"),
                    }
                    *lock(&state) = State { made: store.made(), last_check: store.last_check() };
                    waker.wake();
                }
            });
            self.worker = Some(ask);
        }
    }

    /// Looks for new lists right away.
    pub fn check_now(&self) {
        if let Some(worker) = &self.worker {
            let _ = worker.send(());
        }
    }
}

/// Uses the list of logs for certificates, if a newer one came with the block lists.
fn use_logs(store: &Store) {
    if let Some(logs) = store.logs() {
        hedgewren_transparency::use_list(&logs);
    }
}

fn folder() -> PathBuf {
    dirs::data_local_dir().unwrap_or_default().join(hedgewren_core::NAME).join("lists")
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}
