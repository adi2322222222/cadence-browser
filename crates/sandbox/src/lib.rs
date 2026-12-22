//! The container for the processes that run web pages.
//!
//! On Windows the browser starts each page process in an app container of its own, which can't
//! open files, use the network, start programs or reach other processes. The page process gets
//! nothing but the pipes to the browser. See phase 4 in `docs/PLAN.md`.
//!
//! Linux is there for development and has no container yet.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{PageProcess, enter_page_process};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::enter_page_process;
