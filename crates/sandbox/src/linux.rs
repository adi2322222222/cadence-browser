use std::io::{self, Error};

/// Without this, page processes stay when the browser is killed, with everything they know.
pub fn enter_page_process() -> io::Result<()> {
    // SAFETY: this only tells Linux which signal to send, and touches no memory of ours.
    let result = unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
    if result == 0 { Ok(()) } else { Err(Error::last_os_error()) }
}
