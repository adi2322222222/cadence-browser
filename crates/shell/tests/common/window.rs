//! The mouse and keyboard of a person in the window of the browser.

// Not every test file uses all of it.
#![allow(dead_code)]

use std::thread;
use std::time::{Duration, Instant};

/// The window of the browser, as someone uses it with a mouse. Places are in pixels from the upper
/// left corner of what is inside.
pub struct Window {
    #[cfg(windows)]
    program: u32,
    #[cfg(not(windows))]
    id: String,
}

impl Window {
    pub fn has(&self, title: &str, within: Duration) -> bool {
        let start = Instant::now();
        while self.title() != title {
            if start.elapsed() > within {
                return false;
            }
            thread::sleep(Duration::from_millis(100));
        }
        true
    }

    pub fn wait_for(&self, title: &str) {
        assert!(self.has(title, Duration::from_secs(10)), "it still shows {}", self.title());
    }

    /// Clicks there until the window shows the page with this title.
    pub fn click_until(&self, place: (i32, i32), title: &str) {
        for _ in 0..10 {
            self.click(place);
            if self.has(title, Duration::from_secs(2)) {
                return;
            }
        }
        panic!("it still shows {}", self.title());
    }
}

#[cfg(not(windows))]
impl Window {
    pub fn of(program: u32) -> Option<Self> {
        let program = program.to_string();
        let Some(found) = xdotool(&["search", "--onlyvisible", "--pid", &program]) else {
            println!("not tested, because xdotool isn't there");
            return None;
        };
        Some(Self { id: found.lines().next().unwrap().to_owned() })
    }

    pub fn title(&self) -> String {
        xdotool(&["getwindowname", &self.id]).unwrap().trim().to_owned()
    }

    pub fn click(&self, (x, y): (i32, i32)) {
        let (x, y) = (x.to_string(), y.to_string());
        xdotool(&["mousemove", "--window", &self.id, &x, &y]).unwrap();
        thread::sleep(Duration::from_millis(200));
        xdotool(&["click", "1"]).unwrap();
    }
}

#[cfg(not(windows))]
impl Window {
    /// Types small letters with the keyboard.
    pub fn write(&self, letters: &str) {
        xdotool(&["type", "--delay", "50", letters]).unwrap();
    }

    /// Turns the wheel down by one notch.
    pub fn scroll(&self, (x, y): (i32, i32)) {
        let (x, y) = (x.to_string(), y.to_string());
        xdotool(&["mousemove", "--window", &self.id, &x, &y]).unwrap();
        thread::sleep(Duration::from_millis(200));
        xdotool(&["click", "5"]).unwrap();
    }
}

#[cfg(not(windows))]
fn xdotool(what: &[&str]) -> Option<String> {
    let output = std::process::Command::new("xdotool").args(what).output().ok()?;
    Some(String::from_utf8(output.stdout).unwrap())
}

#[cfg(windows)]
impl Window {
    pub fn of(program: u32) -> Option<Self> {
        Some(Self { program })
    }

    pub fn title(&self) -> String {
        let script = format!("(Get-Process -Id {}).MainWindowTitle", self.program);
        super::powershell(&script).trim().to_owned()
    }

    pub fn click(&self, (x, y): (i32, i32)) {
        let place = (y << 16) | x;
        self.send(&[(0x200, 0, place), (0x201, 1, place), (0x202, 0, place)]);
    }

    /// Types small letters with the keyboard.
    pub fn write(&self, letters: &str) {
        for letter in letters.to_uppercase().bytes() {
            // Windows makes the letter out of the key.
            let key = i32::from(letter);
            self.send(&[(0x100, key, 1), (0x101, key, 0xC000_0001_u32 as i32)]);
        }
    }

    /// Turns the wheel down by one notch. After a click, Windows says again where the real pointer
    /// is, and that can be outside of the page. So the pointer has to move first.
    pub fn scroll(&self, (x, y): (i32, i32)) {
        self.send(&[(0x200, 0, (y << 16) | x), (0x20A, -120 << 16, 0)]);
    }

    /// Everything goes to the window itself, because another one could be on top of it.
    fn send(&self, messages: &[(u32, i32, i32)]) {
        let messages: Vec<_> = messages
            .iter()
            .map(|(name, what, place)| format!("@({name}, {what}, {place})"))
            .collect();
        super::powershell(&format!(
            "Add-Type -Namespace Native -Name Input -MemberDefinition '
                 [DllImport(\"user32.dll\")] public static extern bool PostMessageW(
                     IntPtr window, uint message, IntPtr what, IntPtr place);'
             $window = (Get-Process -Id {}).MainWindowHandle
             foreach ($message in @({},$null)) {{
                 if ($null -eq $message) {{ continue }}
                 $sent = [Native.Input]::PostMessageW($window, $message[0], $message[1], $message[2])
                 if (-not $sent) {{ throw 'Windows refused' }}
                 [Threading.Thread]::Sleep(150)
             }}",
            self.program,
            messages.join(",")
        ));
    }
}
