use std::fs::read_to_string;
use std::io::Error;
use std::thread;
use std::time::Duration;

use crate::{Heap, Usage, cannot_start, work_and_end};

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

/// How much memory this process has for itself, in bytes. This takes some microseconds.
pub fn own_memory() -> u64 {
    // In pages of memory: the whole size, what is in RAM, and which part of that belongs to files.
    let sizes = read_to_string("/proc/self/statm").unwrap_or_default();
    let mut sizes = sizes.split_whitespace().skip(1).filter_map(|size| size.parse::<u64>().ok());
    let (Some(all), Some(shared)) = (sizes.next(), sizes.next()) else {
        return 0;
    };
    // SAFETY: this only asks for a number that never changes.
    let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    all.saturating_sub(shared) * page
}

/// Gives back to the system what the heap of this process has free. This takes a few milliseconds.
pub fn tidy_heap() {
    #[cfg(target_env = "gnu")]
    // SAFETY: this may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

pub fn usage(process: u32) -> Option<Usage> {
    let folder = format!("/proc/{process}");
    let sizes = read_to_string(format!("{folder}/smaps_rollup")).ok()?;
    let kilobytes = sizes.lines().filter_map(|line| {
        let size = line.strip_prefix("Private_Clean:").or(line.strip_prefix("Private_Dirty:"))?;
        size.trim().strip_suffix(" kB")?.parse::<u64>().ok()
    });
    // The name of the program comes in brackets, and anything can be in it. After it, the 12th and the
    // 13th word are the time for the program itself and the time in Linux for it.
    let status = read_to_string(format!("{folder}/stat")).ok()?;
    let mut words = status.rsplit_once(')')?.1.split_whitespace().skip(11);
    let ticks: u64 = words.next()?.parse::<u64>().ok()? + words.next()?.parse::<u64>().ok()?;
    // SAFETY: this only asks for a number that never changes.
    let ticks_a_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?.max(1);
    let work = Duration::from_millis(ticks * 1000 / ticks_a_second);
    Some(Usage { memory: kilobytes.sum::<u64>() * 1024, work })
}

pub fn heap() -> Heap {
    // SAFETY: this only asks for numbers.
    let heap = unsafe { libc::mallinfo2() };
    Heap { used: (heap.uordblks + heap.hblkhd) as u64, spare: heap.fordblks as u64 }
}
