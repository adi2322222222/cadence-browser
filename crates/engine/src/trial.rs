//! Trial: orders from the script that measures memory. Never part of a release.
#![expect(unsafe_code, reason = "the allocators have no safe interface")]

use std::io::BufRead;
use std::sync::Mutex;

use servo::EventLoopWaker;

static ORDERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Reads orders from the standard input, one per line.
pub fn listen(waker: Box<dyn EventLoopWaker>) {
    if std::env::var_os("HEDGEWREN_TRY").is_none() {
        return;
    }
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.split_once(' ').unwrap_or((&line, "")) {
                ("heap", file) => {
                    let _ = std::fs::write(file, heap());
                }
                ("trim", _) => {
                    let start = std::time::Instant::now();
                    trim();
                    eprintln!("trial: trim took {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
                }
                _ => {
                    ORDERS.lock().unwrap().insert(0, line);
                    waker.wake();
                }
            }
        }
    });
}

pub fn next_order() -> Option<String> {
    ORDERS.lock().unwrap().pop()
}

pub fn pressure() {
    paint::TRY_PRESSURE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What the allocator holds, in bytes.
#[cfg(target_os = "linux")]
fn heap() -> String {
    let info = unsafe { libc::mallinfo2() };
    format!("used {}\nfree {}\nbig {}\n", info.uordblks, info.fordblks, info.hblkhd)
}

#[cfg(target_os = "linux")]
fn trim() {
    unsafe { libc::malloc_trim(0) };
}

#[cfg(windows)]
fn heaps() -> Vec<windows_sys::Win32::Foundation::HANDLE> {
    use windows_sys::Win32::System::Memory::GetProcessHeaps;
    let mut heaps = vec![std::ptr::null_mut(); 256];
    let count = unsafe { GetProcessHeaps(256, heaps.as_mut_ptr()) };
    heaps.truncate(count as usize);
    heaps
}

#[cfg(windows)]
fn heap() -> String {
    use windows_sys::Win32::System::Memory::{
        HEAP_SUMMARY, HeapSummary, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE,
        MEMORY_BASIC_INFORMATION, VirtualQuery,
    };
    let (mut used, mut committed, mut reserved) = (0, 0, 0);
    let mut each = String::new();
    for heap in heaps() {
        let mut summary = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
        if unsafe { HeapSummary(heap, 0, &mut summary) } != 0 {
            used += summary.cbAllocated;
            committed += summary.cbCommitted;
            reserved += summary.cbReserved;
            each += &format!("heap {} of {}\n", summary.cbAllocated, summary.cbCommitted);
        }
    }
    let (mut private, mut mapped, mut image) = (0, 0, 0);
    let mut place = 0_usize;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    while unsafe { VirtualQuery(place as *const _, &mut info, size_of_val(&info)) } != 0 {
        if info.State == MEM_COMMIT {
            match info.Type {
                MEM_PRIVATE => private += info.RegionSize,
                MEM_MAPPED => mapped += info.RegionSize,
                MEM_IMAGE => image += info.RegionSize,
                _ => {}
            }
        }
        place = info.BaseAddress as usize + info.RegionSize;
    }
    format!(
        "used {used}\ncommitted {committed}\nreserved {reserved}\nprivate {private}\nmapped {mapped}\nimage {image}\n{each}"
    )
}

#[cfg(windows)]
fn trim() {
    use windows_sys::Win32::System::Memory::{
        HeapCompact, HeapOptimizeResources, HeapSetInformation,
    };
    use windows_sys::Win32::System::SystemServices::HEAP_OPTIMIZE_RESOURCES_INFORMATION;
    let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: 1, Flags: 0 };
    unsafe {
        let done = HeapSetInformation(
            std::ptr::null_mut(),
            HeapOptimizeResources,
            (&raw const info).cast(),
            size_of_val(&info),
        );
        eprintln!("trial: optimize {done}");
        for heap in heaps() {
            HeapCompact(heap, 0);
        }
    }
}
