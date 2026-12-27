//! The container for the processes that run web pages.
//!
//! On Windows the browser starts each page process in an app container of its own, which can't
//! open files, use the network, start programs or reach other processes. The page process gets
//! nothing but the pipes to the browser. See phase 4 in `docs/PLAN.md`.
//!
//! Linux is there for development and has no container yet.

use std::io::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{MachineCode, PageProcess, PreciseTimer, enter_page_process, take_output};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{PreciseTimer, enter_page_process, take_output};

/// Ends the whole process after the work, also if that panics. Otherwise the other threads would
/// keep it alive.
fn work_and_end(work: impl FnOnce()) -> ! {
    let worked = catch_unwind(AssertUnwindSafe(work)).is_ok();
    process::exit(if worked { 0 } else { 1 })
}

fn cannot_start(error: &Error) -> ! {
    eprintln!("hedgewren: a page process can't start: {error}");
    process::exit(1)
}
