use std::ffi::{c_void, CString};
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetProcessMitigationPolicy(p: i32, b: *const c_void, n: usize) -> i32;
    fn LoadLibraryA(n: *const u8) -> *mut c_void;
    fn GetModuleHandleA(n: *const u8) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, n: *const u8) -> *mut c_void;
    fn ExitThread(c: u32) -> !;
    fn GetCurrentThread() -> *mut c_void;
    fn GetCurrentProcess() -> *mut c_void;
    fn DuplicateHandle(a: *mut c_void, b: *mut c_void, c: *mut c_void, d: *mut *mut c_void, e: u32, f: i32, g: u32) -> i32;
    fn WaitForSingleObject(h: *mut c_void, t: u32) -> u32;
}
fn policy() -> String {
    let flags = 1u32;
    let ok = unsafe { SetProcessMitigationPolicy(4, (&flags as *const u32).cast(), 4) };
    if ok != 0 { "ok".into() } else { format!("{}", std::io::Error::last_os_error()) }
}
fn load(name: &str) -> String {
    let c = CString::new(name).unwrap();
    let m = unsafe { LoadLibraryA(c.as_ptr().cast()) };
    if m.is_null() { format!("{name}: {}", std::io::Error::last_os_error()) } else { format!("{name}: loaded") }
}
fn user32() -> bool { !unsafe { GetModuleHandleA(c"user32.dll".as_ptr().cast()) }.is_null() }
fn main() {
    let mode = std::env::args().nth(1).unwrap();
    println!("[{mode}] user32 at start: {}", user32());
    let rest: Vec<String> = std::env::args().skip(2).collect();
    match mode.as_str() {
        "clean" => {
            println!("[{mode}] policy: {}", policy());
            for n in &rest { println!("[{mode}] {}", load(n)); }
        }
        "after" => {
            for n in &rest { println!("[{mode}] {} (user32 now {})", load(n), user32()); }
            println!("[{mode}] policy same thread: {}", policy());
            println!("[{mode}] policy other thread: {}", std::thread::spawn(policy).join().unwrap());
        }
        "exit" => {
            for n in &rest { load(n); }
            let mut h = std::ptr::null_mut();
            unsafe { DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut h, 0, 0, 2) };
            let h = h as usize;
            std::thread::spawn(move || {
                let w = unsafe { WaitForSingleObject(h as _, u32::MAX) };
                println!("[exit] wait {w}, policy: {}", policy());
                std::process::exit(0)
            });
            unsafe { ExitThread(0) }
        }
        "calls" => {
            println!("[{mode}] {}", load("user32.dll"));
            let m = unsafe { GetModuleHandleA(c"user32.dll".as_ptr().cast()) };
            println!("[{mode}] GetProcAddress {}", !unsafe { GetProcAddress(m, c"GetDC".as_ptr().cast()) }.is_null());
        }
        _ => {}
    }
}
