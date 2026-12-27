use std::fs::File;
use std::io::{self, Error};
use std::os::fd::{AsFd, AsRawFd};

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

/// Takes the output of this program away from everything else in it. What other code prints from now
/// on goes to the errors, also in page processes that start later.
///
/// A page process gets the output of the browser, and Servo prints the text of every message box
/// there. An agent that reads the output would take that for an answer of the browser.
pub fn take_output() -> io::Result<File> {
    let output = io::stdout().as_fd().try_clone_to_owned()?;
    // SAFETY: both numbers belong to files that stay open, and nobody owns the one that is replaced.
    if unsafe { libc::dup2(io::stderr().as_raw_fd(), io::stdout().as_raw_fd()) } < 0 {
        return Err(Error::last_os_error());
    }
    Ok(output.into())
}

/// Sleeps with high resolution. Linux's `thread::sleep` already uses high-resolution timers.
pub struct PreciseTimer;

impl PreciseTimer {
    pub fn new() -> Self {
        Self
    }

    pub fn sleep(&self, duration: std::time::Duration) {
        if !duration.is_zero() {
            std::thread::sleep(duration);
        }
    }
}

impl Default for PreciseTimer {
    fn default() -> Self {
        Self::new()
    }
}
