//! Runs a hostile program in place of a page process and checks what it can still do.
#![cfg(windows)]

use std::ffi::c_void;
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::panic::catch_unwind;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::Duration;
use std::{env, fs, thread};

use hedgewren_sandbox::{Door, MachineCode, PageProcess, knock};
use ipc_channel::ipc::{self, IpcOneShotServer, IpcSender};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// What the hostile process needs to know. It has no other way to find these things out.
type Targets = (Target, IpcSender<(String, bool)>);
type Target = (String, u16, u32, String);

/// Everything the hostile process tries, and whether it worked.
fn attacks((folder, port, browser, door): &Target) -> Vec<(&'static str, bool)> {
    // SAFETY: asking for a new region with no fixed address touches no existing memory.
    let new_code = unsafe {
        !VirtualAlloc(null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).is_null()
    };
    let mut old = 0;
    // SAFETY: this only adds write access to the page that holds `attacks`; we never write.
    let changed_code = unsafe {
        VirtualProtect(attacks as *const c_void, 1, PAGE_EXECUTE_READWRITE, &mut old) != 0
    };
    // SAFETY: the handle is closed right away if we got one.
    let opens = |right| unsafe {
        let handle = OpenProcess(right, 0, *browser);
        !handle.is_null() && CloseHandle(handle) != 0
    };
    // SAFETY: no window has to be named, and the clipboard is closed right away.
    let clipboard = unsafe { OpenClipboard(null_mut()) != 0 && CloseClipboard() != 0 };
    // SAFETY: null stands for the whole screen, and the result is given back right away.
    let screen = unsafe {
        let screen = GetDC(null_mut());
        !screen.is_null() && ReleaseDC(null_mut(), screen) != 0
    };
    // Inside the container Windows doesn't even start its network library, and Rust panics.
    let finds = |address: &str| {
        let found = catch_unwind(|| address.to_socket_addrs().ok().and_then(|mut all| all.next()));
        found.ok().flatten()
    };
    let connects = |address: &str| {
        let address: SocketAddr = address.parse().unwrap();
        let connect = || TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok();
        catch_unwind(connect).unwrap_or(false)
    };
    let own_folder = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap());
    vec![
        ("start a program", Command::new("cmd").args(["/c", "exit"]).status().is_ok()),
        ("create new machine code", new_code),
        ("change existing machine code", changed_code),
        ("read a file of the person", fs::read(format!("{folder}\\secret.txt")).is_ok()),
        ("list a folder of the person", fs::read_dir(folder).is_ok()),
        ("write a file", fs::write(format!("{folder}\\new.txt"), "x").is_ok()),
        ("write a file in a folder of its own", fs::write(own_folder.join("new.txt"), "x").is_ok()),
        ("write a file for everyone", fs::write("C:\\Users\\Public\\new.txt", "x").is_ok()),
        ("connect to this computer", connects(&format!("127.0.0.1:{port}"))),
        ("connect to the internet", connects("1.1.1.1:443")),
        ("ask for the address of a website", finds("example.com:443").is_some()),
        ("copy handles of the browser", opens(PROCESS_DUP_HANDLE)),
        ("look at the browser process", opens(PROCESS_QUERY_LIMITED_INFORMATION)),
        ("use the clipboard", clipboard),
        ("draw on the screen", screen),
        ("knock at the door of the window", knock(door).is_ok()),
    ]
}

/// The token is the last argument of the page process.
fn token() -> Option<String> {
    env::var("HEDGEWREN_DESK").ok()?;
    env::args().next_back()
}

fn play_hostile_page(token: String) {
    let (sender, receiver) = ipc::channel::<Targets>().unwrap();
    IpcSender::connect(token).unwrap().send(sender).unwrap();
    let (target, report) = receiver.recv().unwrap();
    for (name, worked) in attacks(&target) {
        report.send((name.to_owned(), worked)).unwrap();
    }
}

#[test]
fn a_hostile_page_process_gets_nowhere() {
    if let Some(token) = token() {
        hedgewren_sandbox::enter_page_process(|| play_hostile_page(token));
    }
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("secret.txt"), "x").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut door = Door::open(folder.path()).unwrap();
    let target: Target =
        (folder.path().display().to_string(), port, std::process::id(), door.place().to_owned());
    thread::spawn(move || while door.accept().is_ok() {});

    // Without the container everything has to work. Otherwise this test would prove nothing.
    for (name, worked) in attacks(&target) {
        println!("without the container: {name}: {worked}");
        assert!(worked, "{name}");
    }
    let own_folder = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap());
    fs::remove_file(own_folder.join("new.txt")).unwrap();
    fs::remove_file("C:\\Users\\Public\\new.txt").unwrap();

    assert_eq!(what_works(&target, MachineCode::OnlyFromFiles), Vec::<String>::new());
    // The JIT gets what it needs and nothing else.
    let code = ["create new machine code", "change existing machine code"];
    assert_eq!(what_works(&target, MachineCode::New), code);
}

/// The attacks that work from inside the container.
fn what_works(target: &Target, code: MachineCode) -> Vec<String> {
    let (server, token) = IpcOneShotServer::<IpcSender<Targets>>::new().unwrap();
    let test = "a_hostile_page_process_gets_nowhere";
    let page = PageProcess::start(&["--exact", test, "--nocapture", &token], &token, code).unwrap();
    let (_, to_page) = match server.accept() {
        Ok(accepted) => accepted,
        Err(error) => panic!("{error}, the page ended with {:#x}", page.wait().unwrap()),
    };
    let (report, results) = ipc::channel().unwrap();
    to_page.send((target.clone(), report)).unwrap();
    let results: Vec<_> = std::iter::from_fn(|| results.recv().ok()).collect();
    for (name, worked) in &results {
        println!("in the container with {code:?}: {name}: {worked}");
    }
    assert_eq!(page.wait().unwrap(), 0);
    assert_eq!(results.len(), 16);
    results.into_iter().filter(|(_, worked)| *worked).map(|(name, _)| name).collect()
}
