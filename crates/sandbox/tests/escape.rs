//! Runs a hostile program inside a locked-down process and checks what it can still do.
#![cfg(windows)]

use std::ffi::c_void;
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::ptr::null;
use std::{env, fs};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE};

const PORT: &str = "CADENCE_TEST_PORT";
const PARENT: &str = "CADENCE_TEST_PARENT";

/// What the hostile process tries, and whether today's locks have to stop it.
fn attacks() -> Vec<(&'static str, bool, bool)> {
    let parent: u32 = env::var(PARENT).unwrap().parse().unwrap();
    let port: u16 = env::var(PORT).unwrap().parse().unwrap();
    let file = env::temp_dir().join(format!("cadence-escape-{}", std::process::id()));

    let started = Command::new("cmd").args(["/c", "exit"]).status().is_ok();
    // SAFETY: asking for a new region with no fixed address touches no existing memory.
    let new_code = unsafe {
        !VirtualAlloc(null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).is_null()
    };
    let mut old = 0;
    // SAFETY: this only adds write access to the page that holds `attacks`; we never write.
    let changed_code = unsafe {
        VirtualProtect(attacks as *const c_void, 1, PAGE_EXECUTE_READWRITE, &mut old) != 0
    };
    let wrote_file = fs::write(&file, "x").is_ok();
    let _ = fs::remove_file(&file);
    let connected = TcpStream::connect(("127.0.0.1", port)).is_ok();
    // SAFETY: the handle is closed right away if we got one.
    let opened_browser = unsafe {
        let handle = OpenProcess(PROCESS_DUP_HANDLE, 0, parent);
        !handle.is_null() && CloseHandle(handle) != 0
    };

    vec![
        ("start a program", started, true),
        ("create new machine code", new_code, true),
        ("change existing machine code", changed_code, true),
        // Phase 4 has to turn these three into `true`.
        ("write a file", wrote_file, false),
        ("open a network connection", connected, false),
        ("open the browser process", opened_browser, false),
    ]
}

#[test]
fn hostile_page_process() {
    if env::var_os(PORT).is_some() {
        for lock in cadence_sandbox::lock_down_page_process() {
            println!("lock: {}: {:?}", lock.name, lock.result);
            assert_eq!(lock.result, Ok(()), "{}", lock.name);
        }
        let attacks = attacks();
        for (name, worked, _) in &attacks {
            println!("attack: {name}: {}", if *worked { "WORKED" } else { "blocked" });
        }
        for (name, worked, must_block) in attacks {
            assert!(!(worked && must_block), "a locked-down process could {name}");
        }
        return;
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "hostile_page_process", "--nocapture"])
        .env(PORT, listener.local_addr().unwrap().port().to_string())
        .env(PARENT, std::process::id().to_string())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    println!("{text}{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "the hostile process got out or didn't start");
    assert!(text.contains("attack: start a program: blocked"), "the attacks didn't run");
}
