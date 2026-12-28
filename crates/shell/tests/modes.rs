//! Opens the window of the finished browser several times and looks at what each mode leaves on the
//! disk, and at what a website finds there the next time.
//!
//! Only Windows protects files without a passphrase, so everywhere else nothing may be left at all.
//! Without a screen there is no window, and then these tests do nothing. See `light.rs`.

mod common;

use std::env;
use std::fs;
use std::path::Path;
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

use common::{Site, page};

/// How long the browser gets to notice what the page stored.
const MOMENT: Duration = Duration::from_secs(3);
/// After this, everything is written down, even if the browser never closes.
const LONG: Duration = Duration::from_secs(25);

/// Tells the website what is there from the last time, and then stores something. It also says when
/// someone clicks.
const REMEMBER: &str =
    "<!DOCTYPE html><title>Secret page</title><body style='height: 90vh'><script>
    const cookies = document.cookie ? 'cookies' : 'no-cookies';
    const storage = localStorage.there ? 'storage' : 'no-storage';
    document.cookie = 'there=1; max-age=1000';
    localStorage.there = 1;
    addEventListener('mousedown', () => fetch('/used'));
    fetch(`/${cookies}/${storage}`);
    </script>";

#[test]
fn everyday_keeps_everything() {
    check("Everyday", &["history", "mode", "sites", "vault", "vault.lock"], true);
}

#[test]
fn short_memory_keeps_no_history() {
    check("ShortMemory", &["mode", "sites", "vault", "vault.lock"], true);
}

#[test]
fn a_clean_slate_keeps_nothing() {
    check("CleanSlate", &["mode"], false);
}

/// Opens the browser with this mode, closes it, opens it again and lets it crash.
fn check(mode: &str, files: &[&str], keeps_sites: bool) {
    let has_screen = ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| env::var_os(name).is_some());
    if cfg!(not(windows)) && !has_screen {
        println!("not tested, because there is no screen");
        return;
    }
    let (files, keeps_sites) =
        if cfg!(windows) { (files, keeps_sites) } else { (&["mode"][..], false) };
    let temporary = tempfile::tempdir().unwrap();
    let folder = temporary.path().join("remembered");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("mode"), format!(r#"{{"mode":"{mode}"}}"#)).unwrap();
    let site = Site::answering(|_| page(REMEMBER));
    let open = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hedgewren"));
        command.arg(site.address()).env("HEDGEWREN_FOLDER", &folder);
        for name in ["TMPDIR", "TMP", "TEMP"] {
            command.env(name, temporary.path());
        }
        command.env_remove("https_proxy").env_remove("HTTPS_PROXY").spawn().unwrap()
    };
    let (nothing, everything) = ("/no-cookies/no-storage", "/cookies/storage");
    let later = if keeps_sites { everything } else { nothing };

    let first = open();
    site.wait_for(nothing);
    #[cfg(windows)]
    click(&first, &site);
    thread::sleep(MOMENT);
    close(first);
    assert!(cfg!(not(windows)) || !folder.join("door").exists());
    assert_eq!(names(&folder), files, "{mode} after closing");

    let mut second = open();
    site.wait_for(later);
    thread::sleep(LONG);
    second.kill().unwrap();
    second.wait().unwrap();
    // What this mode doesn't keep was never there, so a crash leaves nothing either.
    assert_eq!(names(&folder), files, "{mode} after a crash");
    assert!(!has(&folder, b"Secret page") && !has(&folder, b"127.0.0.1"));

    let third = open();
    site.wait_for(later);
    close(third);
}

/// The files and folders of the browser, without the ones for updates. After a crash, there is also
/// the place where agents would have found the window. It says nothing about the person.
fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().file_name());
    let names = files.map(|name| name.into_string().unwrap());
    let mut names: Vec<_> = names.filter(|name| name != "door").collect();
    names.sort_unstable();
    names
}

/// Whether someone who has the disk can read this text in any of the files.
fn has(folder: &Path, text: &[u8]) -> bool {
    fs::read_dir(folder).unwrap().any(|file| {
        let path = file.unwrap().path();
        if path.is_dir() {
            has(&path, text)
        } else {
            fs::read(&path).unwrap().windows(text.len()).any(|part| part == text)
        }
    })
}

/// Clicks into the middle of the window until the page says so. A website that nobody uses keeps
/// nothing. The click goes to the window itself, because another one could be on top of it.
#[cfg(windows)]
fn click(browser: &Child, site: &Site) {
    for _ in 0..20 {
        common::powershell(&format!(
            "Add-Type -Namespace Native -Name Mouse -MemberDefinition '
                 public struct Area {{ public int Left; public int Top; public int X; public int Y; }}
                 [DllImport(\"user32.dll\")]
                 public static extern bool GetClientRect(IntPtr window, ref Area area);
                 [DllImport(\"user32.dll\")] public static extern bool PostMessageW(
                     IntPtr window, uint message, IntPtr buttons, IntPtr place);'
             $window = (Get-Process -Id {}).MainWindowHandle
             $area = New-Object Native.Mouse+Area
             [void][Native.Mouse]::GetClientRect($window, [ref]$area)
             $place = ([int]($area.Y / 2) -shl 16) -bor [int]($area.X / 2)
             $move, $press, $let_go = @(0x200, 0), @(0x201, 1), @(0x202, 0)
             foreach ($what in $move, $press, $let_go) {{
                 $sent = [Native.Mouse]::PostMessageW($window, $what[0], $what[1], $place)
                 if (-not $sent) {{ throw 'Windows refused' }}
             }}",
            browser.id()
        ));
        thread::sleep(Duration::from_millis(500));
        if site.paths().iter().any(|path| path == "/used") {
            return;
        }
    }
    panic!("the page got no click");
}

/// Closes the window, as a person does, and waits until the browser is gone.
#[cfg(windows)]
fn close(mut browser: Child) {
    let script =
        format!("if (-not (Get-Process -Id {}).CloseMainWindow()) {{ exit 1 }}", browser.id());
    let result = Command::new("powershell").args(["-NoProfile", "-Command", &script]).status();
    assert!(result.unwrap().success(), "the browser has no window");
    assert!(browser.wait().unwrap().success());
}

/// Nothing here can close a window, so the browser crashes.
#[cfg(not(windows))]
fn close(mut browser: Child) {
    browser.kill().unwrap();
    browser.wait().unwrap();
}
