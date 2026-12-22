//! Locks down the processes that run web pages.
//!
//! This is only the first layer. A page process applies these locks to itself
//! before any page code runs. It can then no longer start programs or create new
//! machine code, but it can still read files and use the network. The full
//! sandbox (phase 4 in `docs/PLAN.md`) has to be set up by the browser process.

#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
mod linux;

/// One lock, and whether the operating system accepted it.
#[derive(Debug)]
pub struct Lock {
    pub name: &'static str,
    pub result: Result<(), String>,
}

/// Applies every lock to the current process and reports each result.
///
/// The locks can't be undone, so call this only in a page process. Linux has only the first
/// lock, because it is there for development.
pub fn lock_down_page_process() -> Vec<Lock> {
    #[cfg(windows)]
    return windows::lock_down_page_process();
    #[cfg(target_os = "linux")]
    return linux::lock_down_page_process();
    #[cfg(not(any(windows, target_os = "linux")))]
    return Vec::new();
}
