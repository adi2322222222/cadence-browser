use std::io::Error;

use crate::Lock;

pub fn lock_down_page_process() -> Vec<Lock> {
    vec![Lock { name: "ends with the browser", result: end_with_browser() }]
}

/// Without this, page processes stay when the browser is killed, with everything they know.
fn end_with_browser() -> Result<(), String> {
    // SAFETY: this only tells Linux which signal to send, and touches no memory of ours.
    let result = unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
    if result == 0 { Ok(()) } else { Err(Error::last_os_error().to_string()) }
}
