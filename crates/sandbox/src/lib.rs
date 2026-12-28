//! The container for the processes that run web pages.
//!
//! On Windows the browser starts each page process in an app container of its own, which can't
//! open files, use the network, start programs or reach other processes. The page process gets
//! nothing but the pipes to the browser. See phase 4 in `docs/PLAN.md`.
//!
//! Linux is there for development and has no container yet.
//!
//! [`Door`] is here too, because it leans on the same kernel: it lets other programs of the person
//! in, and page processes not.

use std::io::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process;

mod break_in;
#[cfg(windows)]
pub use break_in::break_in;
#[cfg(target_os = "linux")]
pub use break_in::rehearse_break_in;
pub use break_in::{ATTACKS, Attempt, hacked_page_token, play_hacked_page};

mod door;
pub use door::{Connection, Door, knock};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    Awake, MachineCode, PageProcess, PreciseTimer, enter_browser, enter_page_process,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Awake, PreciseTimer, enter_browser, enter_page_process};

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
