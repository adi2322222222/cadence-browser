use std::io::Error;
use std::thread;
use std::time::Duration;

use crate::{cannot_start, work_and_end};

/// Ties the page process to the browser and then lets it `work`. Has to run first.
///
/// Without this, page processes stay when the browser is killed, with everything they know.
pub fn enter_page_process(work: impl FnOnce() + Send + 'static) -> ! {
    // SAFETY: this only tells Linux which signal to send, and touches no memory of ours.
    if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) } != 0 {
        cannot_start(&Error::last_os_error());
    }
    work_and_end(work)
}

/// Windows needs this. Linux is there for development.
pub fn enter_browser() {}

/// Sleeps with high resolution. Linux's `thread::sleep` already uses high-resolution timers.
#[derive(Default)]
pub struct PreciseTimer;

impl PreciseTimer {
    pub fn new() -> Self {
        Self
    }

    pub fn sleep(&self, duration: Duration) {
        if !duration.is_zero() {
            thread::sleep(duration);
        }
    }
}

/// Keeps the computer awake on Windows. Linux is there for development.
pub struct Awake;

impl Awake {
    pub fn stay() -> Self {
        Self
    }
}
