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
    let mut kinds = std::collections::BTreeMap::<String, (usize, usize)>::new();
    let mut parts = std::collections::BTreeMap::<usize, (usize, u32)>::new();
    let mut info = MEMORY_BASIC_INFORMATION::default();
    while unsafe { VirtualQuery(place as *const _, &mut info, size_of_val(&info)) } != 0 {
        if info.State == MEM_COMMIT {
            match info.Type {
                MEM_PRIVATE => {
                    private += info.RegionSize;
                    let kind = kinds.entry(format!("protection-{:#x}", info.Protect)).or_default();
                    *kind = (kind.0 + info.RegionSize, kind.1 + 1);
                    let part = parts.entry(info.AllocationBase as usize).or_default();
                    *part = (part.0 + info.RegionSize, info.Protect);
                }
                MEM_MAPPED => mapped += info.RegionSize,
                MEM_IMAGE => image += info.RegionSize,
                _ => {}
            }
        }
        place = info.BaseAddress as usize + info.RegionSize;
    }
    // The heaps say where their own parts are.
    // Nothing may be allocated while a heap is locked.
    let mut of_heaps = Vec::with_capacity(500_000);
    for heap in heaps() {
        let mut entry = windows_sys::Win32::System::Memory::PROCESS_HEAP_ENTRY::default();
        unsafe {
            windows_sys::Win32::System::Memory::HeapLock(heap);
            while windows_sys::Win32::System::Memory::HeapWalk(heap, &mut entry) != 0 {
                let mut info = MEMORY_BASIC_INFORMATION::default();
                if entry.wFlags & 1 != 0 || entry.cbData > 400_000 {
                    VirtualQuery(entry.lpData, &mut info, size_of_val(&info));
                    if of_heaps.len() < of_heaps.capacity() {
                        of_heaps.push(info.AllocationBase as usize);
                    }
                }
            }
            windows_sys::Win32::System::Memory::HeapUnlock(heap);
        }
    }
    let of_heaps: std::collections::BTreeSet<usize> = of_heaps.into_iter().collect();
    let mut sizes = std::collections::BTreeMap::<usize, (usize, usize)>::new();
    let mut others = 0;
    let mut largest = Vec::new();
    for (base, (size, protect)) in &parts {
        if of_heaps.contains(base) {
            continue;
        }
        others += size;
        largest.push((*size, *protect));
        let group = sizes.entry(size.next_power_of_two()).or_default();
        *group = (group.0 + size, group.1 + 1);
    }
    largest.sort_unstable();
    largest.reverse();
    largest.truncate(12);
    each += &format!("heap-others kinds {kinds:?}\nheap-others sizes {sizes:?}\nheap-others largest {largest:?}\noutside {others}\n");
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

/// Asks Direct3D to give back what it holds for later. The window has to be current.
#[cfg(windows)]
pub fn gpu() {
    use std::ffi::c_void;
    use std::mem::transmute;
    use std::ptr::null_mut;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    type P = *mut c_void;
    unsafe {
        let egl = GetModuleHandleA(c"libEGL.dll".as_ptr().cast());
        let find = |name: &std::ffi::CStr| GetProcAddress(egl, name.as_ptr().cast()).unwrap();
        let display: unsafe extern "system" fn() -> P = transmute(find(c"eglGetCurrentDisplay"));
        let get: unsafe extern "system" fn(*const i8) -> P = transmute(find(c"eglGetProcAddress"));
        let ask_display: unsafe extern "system" fn(P, i32, *mut isize) -> u32 =
            transmute(get(c"eglQueryDisplayAttribEXT".as_ptr()));
        let ask_device: unsafe extern "system" fn(P, i32, *mut isize) -> u32 =
            transmute(get(c"eglQueryDeviceAttribEXT".as_ptr()));
        let (mut device, mut d3d) = (0, 0);
        let one = ask_display(display(), 0x322C, &mut device);
        let two = ask_device(device as P, 0x33A1, &mut d3d);
        eprintln!("trial: device {one} {two} {}", d3d != 0);
        if d3d == 0 {
            return;
        }
        let d3d = d3d as P;
        let function = |object: P, index: usize| *(*(object as *const *const P)).add(index);
        // ID3D11DeviceContext::Flush
        let mut context: P = null_mut();
        let get_context: unsafe extern "system" fn(P, *mut P) = transmute(function(d3d, 40));
        get_context(d3d, &mut context);
        let flush: unsafe extern "system" fn(P) = transmute(function(context, 111));
        flush(context);
        let release: unsafe extern "system" fn(P) -> u32 = transmute(function(context, 2));
        release(context);
        // IDXGIDevice3::Trim
        let id: (u32, u16, u16, [u8; 8]) =
            (0x6007896c, 0x3244, 0x4afd, [0xbf, 0x18, 0xa6, 0xd3, 0xbe, 0xda, 0x50, 0x23]);
        let mut dxgi: P = null_mut();
        let query: unsafe extern "system" fn(P, *const c_void, *mut P) -> i32 =
            transmute(function(d3d, 0));
        let result = query(d3d, (&raw const id).cast(), &mut dxgi);
        eprintln!("trial: dxgi {result:#x}");
        if result == 0 {
            let start = std::time::Instant::now();
            let trim: unsafe extern "system" fn(P) = transmute(function(dxgi, 17));
            trim(dxgi);
            eprintln!("trial: gpu trim took {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
            let release: unsafe extern "system" fn(P) -> u32 = transmute(function(dxgi, 2));
            release(dxgi);
        }
    }
}

#[cfg(not(windows))]
pub fn gpu() {}
