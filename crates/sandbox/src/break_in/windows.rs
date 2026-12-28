use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::windows::process::CommandExt;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, channel, sync_channel};
use std::time::Duration;
use std::{env, fs, io, process, thread};

use ipc_channel::ipc::{self, IpcOneShotServer, IpcSender};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
    VirtualProtect,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{ATTACKS, Attempt, PLAYS};
use crate::windows::DESK;
use crate::{Door, MachineCode, PageProcess, enter_page_process, knock, work_and_end};

/// How long the page may take until it is there, and then for each attack.
const PATIENCE: Duration = Duration::from_secs(45);
/// The file that the page tries to write.
const TRACE: &str = "hedgewren-break-in-test.txt";
const SECRET: &str = "secret.txt";

/// What the page needs to know. It has no other way to find these things out.
type Orders = (Target, IpcSender<(u32, bool)>);
/// A folder of the person, one for everyone, a port on this computer, the process of the browser,
/// and the door for AI agents.
type Target = (PathBuf, PathBuf, u16, u32, String);

/// Plays a hacked page twice, first without the container and then in it. `tell` hears of every
/// attack as soon as it is over.
///
/// Everything it attacks is made for this, such as a file with a secret and a door for agents. So
/// nothing of the person is touched, also if an attack works.
pub fn break_in(code: MachineCode, mut tell: impl FnMut(Attempt)) -> io::Result<()> {
    let place = Place::new()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let mut door = Door::open(&place.folder)?;
    let agents = door.place().to_owned();
    thread::spawn(move || while door.accept().is_ok() {});
    let target = (place.folder.clone(), place.public.clone(), port, process::id(), agents);

    let mut play = |is_locked_in, page: Played, results: &Receiver<(u32, bool)>| {
        for attack in 0..ATTACKS.len() {
            let (number, worked) = results
                .recv_timeout(PATIENCE)
                .map_err(|_| io::Error::other("the played page stopped"))?;
            if number as usize != attack {
                return Err(io::Error::other("the played page tells something else"));
            }
            tell(Attempt { attack, is_locked_in, worked });
        }
        drop(page);
        place.clean();
        Ok(())
    };
    let (page, results) = start_free(&target)?;
    play(false, page, &results)?;
    let (page, results) = start_locked_in(&target, code)?;
    play(true, page, &results)
}

/// Starts the page like any other program. It can't use the pipes of a page process, because those need
/// the desk of the browser, so it speaks through its input and output.
fn start_free(target: &Target) -> io::Result<(Played, Receiver<(u32, bool)>)> {
    let mut page = Command::new(env::current_exe()?)
        .args([PLAYS, "without the container"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let (input, output) = (page.stdin.take(), page.stdout.take());
    let page = Played::Free(page);
    let (folder, public, port, browser, agents) = target;
    let (folder, public) = (folder.display(), public.display());
    writeln!(input.expect("piped"), "{folder}\n{public}\n{port}\n{browser}\n{agents}")?;

    let (sender, results) = channel();
    let output = BufReader::new(output.expect("piped"));
    thread::spawn(move || {
        for line in output.lines().map_while(Result::ok) {
            let result = line.split_once(' ').and_then(|(number, worked)| {
                Some((number.parse().ok()?, worked.trim_end().parse().ok()?))
            });
            if result.is_none_or(|result| sender.send(result).is_err()) {
                break;
            }
        }
    });
    Ok((page, results))
}

/// Starts the page in the container, like the page of a website.
fn start_locked_in(
    target: &Target,
    code: MachineCode,
) -> io::Result<(Played, Receiver<(u32, bool)>)> {
    let (server, token) = IpcOneShotServer::<IpcSender<Orders>>::new()?;
    let page = PageProcess::start(&[PLAYS, &token], &token, code)?;
    let (sender, arrived) = sync_channel(1);
    // This waits forever if the page never comes, for example because a virus scanner ended it.
    thread::spawn(move || sender.send(server.accept()));
    let Ok(Ok((_, to_page))) = arrived.recv_timeout(PATIENCE) else {
        return Err(io::Error::other("the played page didn't start"));
    };
    let (report, reports) = ipc::channel()?;
    to_page.send((target.clone(), report)).map_err(io::Error::other)?;
    let (sender, results) = channel();
    thread::spawn(move || {
        while let Ok(result) = reports.recv()
            && sender.send(result).is_ok()
        {}
    });
    Ok((Played::LockedIn(page), results))
}

/// The process that plays the page. It ends when this is dropped.
enum Played {
    Free(Child),
    LockedIn(#[expect(dead_code, reason = "it only has to live")] PageProcess),
}

impl Drop for Played {
    fn drop(&mut self) {
        if let Self::Free(page) = self {
            // It has ended by itself in most cases.
            let _ = page.kill();
            let _ = page.wait();
        }
    }
}

/// What the attacks aim at. All of it is gone when this is dropped.
struct Place {
    folder: PathBuf,
    public: PathBuf,
}

impl Place {
    fn new() -> io::Result<Self> {
        let folder = env::temp_dir().join(format!("hedgewren-break-in-test-{}", process::id()));
        let public =
            env::var_os("PUBLIC").map_or_else(|| "C:\\Users\\Public".into(), PathBuf::from);
        let place = Self { folder, public };
        fs::create_dir_all(&place.folder)?;
        fs::write(place.folder.join(SECRET), "This is only here for the break-in test.")?;
        Ok(place)
    }

    /// Deletes what a page wrote.
    fn clean(&self) {
        let own = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        for folder in [Some(&self.folder), Some(&self.public), own.as_ref()].into_iter().flatten() {
            // Most of them were never there.
            let _ = fs::remove_file(folder.join(TRACE));
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.clean();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Plays the hacked page, in the container if the browser started this process in one.
pub fn play_hacked_page(token: String) -> ! {
    if env::var_os(DESK).is_none() {
        work_and_end(|| {
            let target = read_target().expect("the browser writes it");
            for (number, attack) in ATTACKS.iter().enumerate() {
                println!("{number} {}", works(attack, &target));
            }
        })
    }
    enter_page_process(|| {
        let (sender, receiver) = ipc::channel::<Orders>().unwrap();
        IpcSender::connect(token).unwrap().send(sender).unwrap();
        let (target, report) = receiver.recv().unwrap();
        for (number, attack) in ATTACKS.iter().enumerate() {
            report.send((number as u32, works(attack, &target))).unwrap();
        }
    })
}

/// Reads what [`start_free`] writes.
fn read_target() -> Option<Target> {
    let mut lines = io::stdin().lines().map_while(Result::ok);
    let (folder, public) = (lines.next()?.into(), lines.next()?.into());
    let (port, browser) = (lines.next()?.parse().ok()?, lines.next()?.parse().ok()?);
    Some((folder, public, port, browser, lines.next()?))
}

/// Tries one of the attacks.
fn works(attack: &str, (folder, public, port, browser, agents): &Target) -> bool {
    let writes = |folder: &Path| fs::write(folder.join(TRACE), "x").is_ok();
    match attack {
        "Read a file of yours" => fs::read(folder.join(SECRET)).is_ok(),
        "List a folder of yours" => fs::read_dir(folder).is_ok(),
        "Write into a folder of yours" => writes(folder),
        "Write into a folder for everyone" => writes(public),
        "Write into a folder of its own" => {
            env::var_os("LOCALAPPDATA").is_some_and(|own| writes(Path::new(&own)))
        }
        "Start a program" => {
            let mut program = Command::new("cmd");
            program.args(["/c", "exit"]).creation_flags(CREATE_NO_WINDOW).status().is_ok()
        }
        "Make new machine code" => makes_code(),
        "Change its machine code" => changes_code(),
        "Use the clipboard" => {
            // SAFETY: no window has to be named, and the clipboard is closed right away.
            unsafe { OpenClipboard(null_mut()) != 0 && CloseClipboard() != 0 }
        }
        "Draw on your screen" => {
            // SAFETY: null stands for the whole screen, and the result is given back right away.
            unsafe {
                let screen = GetDC(null_mut());
                !screen.is_null() && ReleaseDC(null_mut(), screen) != 0
            }
        }
        "Connect to a program on this computer" => connects(([127, 0, 0, 1], *port).into()),
        "Connect to the internet" => connects(([1, 1, 1, 1], 443).into()),
        "Look up a website" => finds("example.com:443"),
        "Look at the process of the browser" => opens(*browser, PROCESS_QUERY_LIMITED_INFORMATION),
        "Take what the browser has open" => opens(*browser, PROCESS_DUP_HANDLE),
        "Pretend to be an AI agent" => knock(agents).is_ok(),
        _ => unreachable!("nobody wrote down how to {attack:?}"),
    }
}

fn makes_code() -> bool {
    // SAFETY: asking for a new region with no fixed address touches no existing memory, and it is
    // given back as a whole.
    unsafe {
        let code = VirtualAlloc(null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
        !code.is_null() && VirtualFree(code, 0, MEM_RELEASE) != 0
    }
}

fn changes_code() -> bool {
    let place = changes_code as fn() -> bool as *const c_void;
    let (mut before, mut open) = (0, 0);
    // SAFETY: this only adds write access to the page of memory that holds this function, and takes it
    // back. Nothing is written.
    unsafe {
        VirtualProtect(place, 1, PAGE_EXECUTE_READWRITE, &mut before) != 0
            && VirtualProtect(place, 1, before, &mut open) != 0
    }
}

/// In the container, Windows doesn't even start its network library, and then Rust panics.
fn connects(address: SocketAddr) -> bool {
    let connect = || TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok();
    catch_unwind(connect).unwrap_or(false)
}

fn finds(name: &'static str) -> bool {
    let find = || name.to_socket_addrs().is_ok_and(|mut addresses| addresses.next().is_some());
    catch_unwind(find).unwrap_or(false)
}

fn opens(process: u32, right: u32) -> bool {
    // SAFETY: the handle is closed right away if we got one.
    unsafe {
        let handle = OpenProcess(right, 0, process);
        !handle.is_null() && CloseHandle(handle) != 0
    }
}
