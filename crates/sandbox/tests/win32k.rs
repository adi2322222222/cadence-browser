//! Finds out whether a running page process can give up the window part of the Windows kernel.
#![cfg(windows)]

use std::env;
use std::ptr::null_mut;

use cadence_sandbox::PageProcess;
use ipc_channel::ipc::{IpcOneShotServer, IpcSender};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows_sys::Win32::System::Threading::{
    ProcessSystemCallDisablePolicy, SetProcessMitigationPolicy,
};

fn reaches_win32k() -> bool {
    // SAFETY: null stands for the whole screen, and the result is given back right away.
    unsafe {
        let screen = GetDC(null_mut());
        !screen.is_null() && ReleaseDC(null_mut(), screen) != 0
    }
}

fn probe(say: &mut dyn FnMut(String), first: bool) {
    if first {
        say(format!("reaches win32k: {}", reaches_win32k()));
    }
    let policy = 1_u32;
    // SAFETY: the pointer and the size describe `policy`, which has the size of this policy.
    let (done, error) = unsafe {
        let policy: *const u32 = &policy;
        (
            SetProcessMitigationPolicy(ProcessSystemCallDisablePolicy, policy.cast(), 4),
            GetLastError(),
        )
    };
    say(format!("win32k off: {done} {error}"));
    say(format!("reaches win32k: {}", reaches_win32k()));
    let thread = std::thread::spawn(reaches_win32k).join();
    say(format!("a new thread reaches win32k: {thread:?}"));
}

#[test]
fn win32k_can_be_switched_off() {
    if env::var("CADENCE_DESK").is_ok() {
        cadence_sandbox::enter_page_process().unwrap();
        let report: IpcSender<String> =
            IpcSender::connect(env::args().next_back().unwrap()).unwrap();
        return probe(
            &mut |line| report.send(line).unwrap(),
            env::args().any(|word| word == "first"),
        );
    }
    for first in ["--nocapture", "first"] {
        let (server, token) = IpcOneShotServer::<String>::new().unwrap();
        let test = "win32k_can_be_switched_off";
        let page = PageProcess::start(&["--exact", test, "--nocapture", first, &token], &token);
        let page = page.unwrap();
        let (receiver, line) = server.accept().unwrap();
        println!("{first} {line}");
        while let Ok(line) = receiver.recv() {
            println!("{first} {line}");
        }
        println!("{first} ended with {:#x}", page.wait().unwrap());
    }
}
