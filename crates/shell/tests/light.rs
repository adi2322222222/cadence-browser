//! Opens the window of the finished browser and measures how much work it does. A browser that has
//! nothing to do has to rest, and one that shows something must not do it more often than anyone
//! can see.
//!
//! Without a screen there is no window, so on Linux without one these tests do nothing. `xvfb-run`
//! makes a screen that nobody sees.

mod common;

use std::fs::File;
use std::io::Write;
use std::net::TcpStream;
use std::process::{Child, Command};
use std::sync::{PoisonError, RwLock};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

#[cfg(windows)]
use common::powershell;
use common::{Process, Site, answer, end, page, path, processes};
use tempfile::TempDir;

/// How long the browser gets to start and to finish what it began.
const START: Duration = Duration::from_secs(8);
const MEASURE: Duration = Duration::from_secs(10);

/// All windows open in the same place. A page rests while something covers it, so the tests that
/// need one to move are alone.
static SCREEN: RwLock<()> = RwLock::new(());

/// Counts its pictures and tells the website once a second how many there were, and when.
const MOVING: &str = "<!DOCTYPE html><title>moving</title><p id=box>box</p><script>
    let pictures = 0;
    const move = () => {
        box.style.marginLeft = `${++pictures % 200}px`;
        requestAnimationFrame(move);
    };
    move();
    setInterval(() => fetch(`/pictures/${pictures}/${Math.round(performance.now())}`), 1000);
    </script>";

/// The browser with its window. Dropping it ends all its processes.
struct Browser {
    program: Child,
    temporary: TempDir,
}

/// How often the window was laid out, and how often it was drawn.
#[derive(Clone, Copy, Debug)]
struct Drawings {
    layouts: usize,
    pictures: usize,
}

/// What a browser used since it started, in all its processes.
#[derive(Debug)]
struct Used {
    processes: Vec<Process>,
}

impl Browser {
    /// Opens `address`, or the start page. Returns nothing if there is no screen.
    fn open(address: Option<&str>) -> Option<Self> {
        let has_screen =
            ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| env::var_os(name).is_some());
        if cfg!(not(windows)) && !has_screen {
            println!("not tested, because there is no screen");
            return None;
        }
        let temporary = tempfile::tempdir().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_hedgewren"));
        command.args(address).env_remove("https_proxy").env_remove("HTTPS_PROXY");
        for name in ["TMPDIR", "TMP", "TEMP"] {
            command.env(name, temporary.path());
        }
        command.env("HEDGEWREN_FOLDER", temporary.path().join("remembered"));
        let report = File::create(temporary.path().join("report")).unwrap();
        let program = command.env("HEDGEWREN_REPORT_DRAWINGS", "1").stderr(report).spawn().unwrap();
        Some(Self { program, temporary })
    }

    /// Everything that the window drew while `act` ran.
    fn drawings(&self, act: impl FnOnce()) -> Drawings {
        let count = || {
            let report = fs::read(self.temporary.path().join("report")).unwrap();
            let report = String::from_utf8_lossy(&report);
            let count = |what| report.lines().filter(|line| line.trim() == what).count();
            (count("hedgewren: layout"), count("hedgewren: picture"))
        };
        let before = count();
        act();
        let after = count();
        assert!(before.1 > 0, "the window doesn't say what it draws");
        Drawings { layouts: after.0 - before.0, pictures: after.1 - before.1 }
    }

    fn used(&self) -> Used {
        let processes = processes(self.program.id());
        assert!(!processes.is_empty(), "the browser ended by itself");
        Used { processes }
    }

    /// The share of one processor core that the browser needs from now on, in percent.
    fn load(&self) -> f64 {
        let (before, start) = (self.used().time(), Instant::now());
        thread::sleep(MEASURE);
        let time = self.used().time().saturating_sub(before);
        time.as_secs_f64() / start.elapsed().as_secs_f64() * 100.0
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let pages = processes(self.program.id());
        let _ = self.program.kill();
        let _ = self.program.wait();
        for page in pages {
            end(page.id);
        }
    }
}

impl Used {
    fn time(&self) -> Duration {
        self.processes.iter().map(|process| process.time).sum()
    }

    fn megabytes(&self) -> u64 {
        self.processes.iter().map(|process| process.bytes).sum::<u64>() / 1_000_000
    }

    /// What the browser itself needs, without its page processes.
    fn megabytes_of(&self, browser: &Browser) -> u64 {
        let own = self.processes.iter().find(|process| process.id == browser.program.id());
        own.unwrap().bytes / 1_000_000
    }
}

/// How many pictures a moving page made per second in the time that it told us about since the last
/// call.
fn pictures_per_second(site: &Site) -> f64 {
    let reports: Vec<_> = site
        .paths()
        .iter()
        .filter_map(|path| {
            let (pictures, time) = path.strip_prefix("/pictures/")?.split_once('/')?;
            Some((pictures.parse::<f64>().unwrap(), time.parse::<f64>().unwrap()))
        })
        .collect();
    let (Some(first), Some(last)) = (reports.first(), reports.last()) else {
        panic!("the page didn't tell us anything");
    };
    assert!(last.1 > first.1, "the page told us only once");
    (last.0 - first.0) / (last.1 - first.1) * 1000.0
}

#[test]
fn a_start_page_rests() {
    let _shared = SCREEN.read().unwrap_or_else(PoisonError::into_inner);
    let Some(browser) = Browser::open(None) else { return };
    thread::sleep(START);
    let load = browser.load();
    println!("start page: {load:.1} % of a core, {} MB", browser.used().megabytes());
    assert!(load < 2.0);
}

#[test]
fn a_page_that_stands_still_rests() {
    let _shared = SCREEN.read().unwrap_or_else(PoisonError::into_inner);
    let site = Site::new("<!DOCTYPE html><title>still</title><p>Nothing moves here.</p>");
    let Some(browser) = Browser::open(Some(&site.address())) else { return };
    thread::sleep(START);
    let load = browser.load();
    println!("page that stands still: {load:.1} % of a core, {} MB", browser.used().megabytes());
    assert!(load < 2.0);
}

#[test]
fn a_moving_page_makes_only_pictures_that_someone_can_see() {
    let _alone = SCREEN.write().unwrap_or_else(PoisonError::into_inner);
    let site = Site::new(MOVING);
    let Some(browser) = Browser::open(Some(&site.address())) else { return };
    thread::sleep(START);
    site.paths();
    let mut load = 0.0;
    let drawings = browser.drawings(|| load = browser.load());
    let pictures = pictures_per_second(&site);
    println!("moving page: {load:.1} % of a core, {pictures:.0} pictures per second");
    // Without a graphics card, there can be fewer.
    assert!((5.0..65.0).contains(&pictures));
    println!("moving page: {drawings:?}");
    // Only the number of its requests changes in the browser's own parts, once a second.
    assert!(drawings.layouts < 40 && drawings.pictures > drawings.layouts);
}

/// The row of the first tab in the sidebar.
const TAB: i32 = 185;

/// egui lays out everything three times for each move that it hears of.
#[test]
fn the_window_rests_while_the_pointer_stays_on_one_tab() {
    let _alone = SCREEN.write().unwrap_or_else(PoisonError::into_inner);
    let site = Site::new("<!DOCTYPE html><title>moving</title><p>Only the pointer moves.</p>");
    let Some(browser) = Browser::open(Some(&site.address())) else { return };
    thread::sleep(START);
    let Some(move_to) = pointer(browser.program.id()) else { return };
    move_to(&[(700, 500)]);
    thread::sleep(Duration::from_secs(1));
    // After a moment, its tip appears.
    let arrives = browser.drawings(|| {
        move_to(&[(60, TAB)]);
        thread::sleep(Duration::from_secs(2));
    });
    let along: Vec<_> = (0..60).map(|step| (60 + step * 2, TAB)).collect();
    let stays = browser.drawings(|| {
        move_to(&along);
        thread::sleep(Duration::from_secs(1));
    });
    println!("onto the tab: {arrives:?}, then {} moves on it: {stays:?}", along.len());
    assert!(arrives.pictures > 0 && arrives.layouts > 0, "the pointer didn't get there");
    // On a slow computer, the pointer often rests between two moves, and egui hears of it then.
    assert!(stays.layouts < along.len() && stays.pictures < 10);
}

/// Returns a function that moves the pointer to places in the window, one after the other.
#[cfg(not(windows))]
fn pointer(browser: u32) -> Option<impl Fn(&[(i32, i32)])> {
    let search = ["search", "--onlyvisible", "--pid", &browser.to_string()];
    let Ok(found) = Command::new("xdotool").args(search).output() else {
        println!("not tested, because xdotool isn't there");
        return None;
    };
    let window = String::from_utf8(found.stdout).unwrap().lines().next().unwrap().to_owned();
    Some(move |places: &[(i32, i32)]| {
        for (x, y) in places {
            let place = [x.to_string(), y.to_string()];
            let mut mover = Command::new("xdotool");
            let moved = mover.args(["mousemove", "--window", &window]).args(place).status();
            assert!(moved.unwrap().success());
            thread::sleep(Duration::from_millis(10));
        }
    })
}

/// Returns a function that moves the pointer to places in the window, one after the other.
#[cfg(windows)]
fn pointer(browser: u32) -> Option<impl Fn(&[(i32, i32)])> {
    let window = main_window(browser);
    Some(move |places: &[(i32, i32)]| {
        let places: Vec<_> = places.iter().map(|(x, y)| format!("@({x}, {y})")).collect();
        powershell(&format!(
            "Add-Type -Namespace Native -Name Pointer -MemberDefinition '
                 public struct Place {{ public int X; public int Y; }}
                 [DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int x, int y);
                 [DllImport(\"user32.dll\")]
                 public static extern bool ClientToScreen(IntPtr window, ref Place place);'
             $corner = New-Object Native.Pointer+Place
             [void][Native.Pointer]::ClientToScreen([IntPtr]{window}, [ref]$corner)
             foreach ($to in @({}, $null)) {{
                 if ($null -eq $to) {{ continue }}
                 $moved = [Native.Pointer]::SetCursorPos($corner.X + $to[0], $corner.Y + $to[1])
                 if (-not $moved) {{ throw 'no pointer' }}
                 [Threading.Thread]::Sleep(10)
             }}",
            places.join(", ")
        ));
    })
}

#[cfg(windows)]
#[test]
fn a_moving_page_rests_while_the_window_is_minimized() {
    let _alone = SCREEN.write().unwrap_or_else(PoisonError::into_inner);
    let site = Site::new(MOVING);
    let Some(browser) = Browser::open(Some(&site.address())) else { return };
    thread::sleep(START);
    let window = main_window(browser.program.id());
    minimize(window, true);
    thread::sleep(Duration::from_secs(3));
    site.paths();
    let load = browser.load();
    let pictures = pictures_per_second(&site);
    println!("minimized: {load:.1} % of a core, {pictures:.1} pictures per second");
    assert!(pictures < 0.5 && load < 2.0);

    minimize(window, false);
    thread::sleep(Duration::from_secs(3));
    site.paths();
    thread::sleep(Duration::from_secs(5));
    let pictures = pictures_per_second(&site);
    println!("open again: {pictures:.0} pictures per second");
    assert!(pictures > 5.0);
}

/// The window of the browser. Ask before it is minimized, because Windows then puts it behind an
/// invisible helper window of the same program, and names that one.
#[cfg(windows)]
fn main_window(browser: u32) -> u64 {
    let answer = powershell(&format!(
        "$browser = Get-Process -Id {browser}
         if ($browser.MainWindowTitle -ne 'moving') {{ throw 'this is not the window' }}
         $browser.MainWindowHandle"
    ));
    answer.trim().parse().unwrap()
}

/// Minimizes a window or opens it again, and checks that it did.
#[cfg(windows)]
fn minimize(window: u64, minimized: bool) {
    let how = if minimized { 6 } else { 9 };
    let answer = powershell(&format!(
        "Add-Type -Namespace Native -Name Window -MemberDefinition '
             [DllImport(\"user32.dll\")] public static extern bool ShowWindow(IntPtr window, int how);
             [DllImport(\"user32.dll\")] public static extern bool IsIconic(IntPtr window);'
         [void][Native.Window]::ShowWindow([IntPtr]{window}, {how})
         [Native.Window]::IsIconic([IntPtr]{window})"
    ));
    assert_eq!(answer.trim().eq_ignore_ascii_case("true"), minimized);
}

/// The browser keeps files for the next time, but a page with many big ones must not fill the memory.
#[test]
fn files_for_later_have_a_limit() {
    const FILES: usize = 30;
    const MEGABYTES: usize = 10;
    let _shared = SCREEN.read().unwrap_or_else(PoisonError::into_inner);
    let html = format!(
        "<!DOCTYPE html><title>files</title><script>(async () => {{
            await fetch('/until-done');
            for (let i = 0; i < {FILES}; i++) await (await fetch(`/file/${{i}}`)).text();
            await fetch('/ready');
         }})()</script>"
    );
    let file = "a".repeat(MEGABYTES * 1_000_000);
    let site = Site::answering(move |request| match path(request) {
        name if name.starts_with("/file/") => {
            answer(&["Content-Type: text/plain", "Cache-Control: max-age=3600"], &file)
        }
        _ => page(&html),
    });
    let Some(browser) = Browser::open(Some(&site.address())) else { return };
    site.wait_for("/until-done");
    thread::sleep(START);
    let before = browser.used().megabytes_of(&browser);
    let mut start = TcpStream::connect(("127.0.0.1", site.port)).unwrap();
    start.write_all(b"GET /done HTTP/1.1\r\n\r\n").unwrap();
    site.wait_for("/ready");
    thread::sleep(Duration::from_secs(2));
    let after = browser.used().megabytes_of(&browser);
    println!("{FILES} files of {MEGABYTES} MB: from {before} to {after} MB");
    assert!(after < before + 150);
}

/// Going back is quicker if the page is still there, but every page that waits needs memory, and a
/// process for its site.
#[test]
fn only_a_few_pages_wait_for_someone_to_come_back() {
    const SITES: u8 = 9;
    /// How many pages the last one goes back, which is too far for the page to be still there.
    const BACK: u8 = 5;
    let _shared = SCREEN.read().unwrap_or_else(PoisonError::into_inner);
    let mut next = None;
    let mut sites = Vec::new();
    for number in (1..=SITES).rev() {
        let script = match &next {
            Some(next) => format!("setTimeout(() => location.href = '{next}', 500)"),
            None => format!(
                "fetch('/ready').then(() => fetch('/until-done')).then(() => history.go(-{BACK}))"
            ),
        };
        let html =
            format!("<!DOCTYPE html><title>{number}</title><p>text<script>{script}</script>");
        let site = Site::at([127, 0, 0, number], move |_| page(&html));
        next = Some(site.address());
        sites.push(site);
    }
    let Some(browser) = Browser::open(next.as_deref()) else { return };
    sites[0].wait_for("/ready");
    // Pages that nobody can go back to need a moment to end.
    thread::sleep(START);
    let used = browser.used();
    let pages = used.processes.len() - 1;
    println!("after {SITES} sites: {pages} page processes, {} MB", used.megabytes());
    assert!((2..=4).contains(&pages));

    // A page that is gone loads again.
    let earlier = &sites[usize::from(BACK)];
    earlier.paths();
    let mut last = TcpStream::connect(("127.0.0.9", sites[0].port)).unwrap();
    last.write_all(b"GET /done HTTP/1.1\r\n\r\n").unwrap();
    earlier.wait_for("/");
}
