//! A page process keeps the list of switches that it read at its start, and not the token for it.
#![cfg(windows)]

use std::env;
use std::ffi::{CStr, c_void};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use hedgewren_sandbox::{MachineCode, PageProcess};
use ipc_channel::ipc::{IpcOneShotServer, IpcSender};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_NO_TOKEN, ERROR_SUCCESS, GetLastError,
};
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RegOpenKeyExA};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

/// How long Windows takes to answer whether a switch is on, and to subscribe to its changes.
fn times_for_a_switch() -> [Duration; 2] {
    type Ask = unsafe extern "system" fn(u32, i32, *mut u64, *mut [u32; 8]) -> i32;
    type Subscribe = unsafe extern "system" fn(
        unsafe extern "system" fn(*mut c_void),
        *mut c_void,
        *const u64,
        *mut *mut c_void,
    ) -> i32;
    unsafe extern "system" fn ignore(_: *mut c_void) {}
    let find = |name: &CStr| {
        // SAFETY: both names end with a zero. Every Windows on which this runs has the functions.
        unsafe {
            GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), name.as_ptr().cast())
        }
        .unwrap()
    };
    // SAFETY: this is the type of the function.
    let ask: Ask = unsafe { std::mem::transmute(find(c"RtlQueryFeatureConfiguration")) };
    let subscribe = find(c"RtlRegisterFeatureConfigurationChangeNotification");
    // SAFETY: as above.
    let subscribe: Subscribe = unsafe { std::mem::transmute(subscribe) };
    let rounds = (0..20).map(|_| {
        let start = Instant::now();
        for _ in 0..1000 {
            let (mut age, mut answer) = (0, [0; 8]);
            // SAFETY: both places are large enough.
            unsafe { ask(1, 0, &mut age, &mut answer) };
        }
        start.elapsed() / 1000
    });
    let subscriptions = (0..20).map(|_| {
        let start = Instant::now();
        for _ in 0..10 {
            let (age, mut subscription) = (0, null_mut());
            // SAFETY: both places are good, and `ignore` stays.
            let status = unsafe { subscribe(ignore, null_mut(), &age, &mut subscription) };
            assert_eq!(status, 0, "no subscription");
        }
        start.elapsed() / 10
    });
    // Other programs can only make it slower.
    [rounds.min().unwrap(), subscriptions.min().unwrap()]
}

/// The times for a switch, why this thread has no token of its own, and the answer when it wants to read
/// the settings of all programs. Normal containers can do that.
fn look() -> ([Duration; 2], u32, u32) {
    let times = times_for_a_switch();
    let mut token = null_mut();
    // SAFETY: `token` is a good place, and the number is only asked for after an error.
    let error = unsafe {
        match OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) {
            0 => GetLastError(),
            _ => ERROR_SUCCESS,
        }
    };
    let mut key = null_mut();
    // SAFETY: the name ends with a zero, and `key` is a good place.
    let settings = unsafe {
        RegOpenKeyExA(HKEY_LOCAL_MACHINE, c"SOFTWARE".as_ptr().cast(), 0, KEY_READ, &mut key)
    };
    (times, error, settings)
}

#[test]
fn pages_know_the_switches_of_windows() {
    if env::var("HEDGEWREN_DESK").is_ok() {
        hedgewren_sandbox::enter_page_process(|| {
            let report = IpcSender::connect(env::args().next_back().unwrap()).unwrap();
            report.send(look()).unwrap();
        });
    }
    for code in [MachineCode::OnlyFromFiles, MachineCode::New] {
        let (server, token) = IpcOneShotServer::<([Duration; 2], u32, u32)>::new().unwrap();
        let test = "pages_know_the_switches_of_windows";
        let page =
            PageProcess::start(&["--exact", test, "--nocapture", &token], &token, code).unwrap();
        let (_, (times, error, settings)) = server.accept().unwrap();
        assert_eq!(page.wait().unwrap(), 0);
        println!("{code:?}: {times:?} for a switch, {error}, {settings}");
        // Each question that goes to the kernel takes six times as long.
        assert!(times[0] < Duration::from_micros(1), "Windows asks its kernel each time");
        assert_eq!(error, ERROR_NO_TOKEN, "the page still has the token");
        assert_eq!(settings, ERROR_ACCESS_DENIED, "the page is in a normal container");
    }
}
