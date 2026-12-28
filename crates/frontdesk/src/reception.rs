//! The part of the front desk that is in the browser. It starts the process, listens on this computer,
//! and passes bytes on without a look at them.
//!
//! Whoever breaks into the process can send anything here. So this keeps what it says within what the
//! person agreed to: no program that they didn't allow, and no line in the name of one.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ipc_channel::ipc::{IpcOneShotServer, IpcSender};

use crate::address::Address;
use crate::desk::FLAG;
use crate::keys::{MOST_PROGRAMS, Paired};
use crate::message::{FromDesk, Hello, Program, ToDesk, Visitor};

/// How long the process may take to start.
const STARTING: Duration = Duration::from_secs(45);
/// How many connections there can be at once.
const MOST_VISITORS: usize = 64;
/// How long someone may take to read a part of their answer.
const READING: Duration = Duration::from_secs(30);
/// How much to pass on at once.
const PIECE: usize = 64 << 10;

/// What the front desk tells the browser. Everything comes from a thread of its own, one thing after
/// the other.
#[derive(Debug)]
pub enum News {
    /// Someone typed the code for this program, and waits for a yes.
    Asks(String),
    /// They don't wait any more.
    AsksNoMore,
    /// The code in the window is worth nothing now, because of too many wrong ones.
    CodeIsOver,
    /// These programs are paired now. Has to be on the disk before the next news.
    Paired(Vec<Paired>),
    /// A program wants this. It is one line of the Model Context Protocol.
    Line(Program, String),
    /// The process stopped.
    Ended,
}

/// An open front desk. It closes when this is dropped.
pub struct Reception {
    shared: Arc<Shared>,
    listening: Option<JoinHandle<()>>,
    port: u16,
    _process: Process,
}

struct Shared {
    desk: Mutex<IpcSender<ToDesk>>,
    visitors: Mutex<HashMap<Visitor, Caller>>,
    known: Mutex<Known>,
    is_over: AtomicBool,
}

/// What the person agreed to.
struct Known {
    paired: Vec<Paired>,
    /// How many more programs they allowed than are paired.
    expected: usize,
}

/// A connection from the internet.
struct Caller {
    stream: TcpStream,
    /// Lets it send more.
    more: Sender<()>,
    /// What it gets.
    bytes: Sender<Vec<u8>>,
}

impl Reception {
    /// Opens it at this port of this computer. Takes a moment.
    pub fn open(
        port: u16,
        address: &Address,
        paired: Vec<Paired>,
        mut tell: impl FnMut(News) + Send + 'static,
    ) -> io::Result<Self> {
        // Nobody else in the network of this computer gets there, only a program on it that leads there.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        let (process, Hello { to_desk, from_desk }) = Process::start()?;
        let start = ToDesk::Start { host: address.host().to_owned(), paired: paired.clone() };
        to_desk.send(start).map_err(io::Error::other)?;
        let shared = Arc::new(Shared {
            desk: Mutex::new(to_desk),
            visitors: Mutex::default(),
            known: Mutex::new(Known { paired, expected: 0 }),
            is_over: AtomicBool::new(false),
        });
        thread::spawn({
            let shared = shared.clone();
            move || {
                while let Ok(message) = from_desk.recv() {
                    if let Some(news) = shared.take_in(message) {
                        tell(news);
                    }
                }
                if !shared.is_over.load(Ordering::Relaxed) {
                    shared.hang_up();
                    tell(News::Ended);
                }
            }
        });
        let listening = thread::spawn({
            let shared = shared.clone();
            move || shared.listen(&listener)
        });
        Ok(Self { shared, listening: Some(listening), port, _process: process })
    }

    /// The port on this computer.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The window shows this code from now on, or none any more.
    pub fn invite(&self, code: Option<String>) {
        self.shared.send(ToDesk::Invite(code));
    }

    /// The person says yes or no to whoever typed the code.
    pub fn decide(&self, allows: bool) {
        self.shared.known().expected = allows.into();
        self.shared.send(ToDesk::Decided(allows));
    }

    /// Takes the keys of a program away.
    pub fn remove(&self, program: Program) {
        self.shared.known().paired.retain(|paired| paired.id != program);
        self.shared.send(ToDesk::Remove(program));
    }

    /// Sends a program the answer to one of its lines.
    pub fn send(&self, program: Program, line: String) {
        self.shared.send(ToDesk::Line(program, line));
    }
}

impl Drop for Reception {
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Relaxed);
        // That wakes the thread that listens, so that the port is free afterwards.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(listening) = self.listening.take() {
            let _ = listening.join();
        }
        self.shared.hang_up();
    }
}

impl Shared {
    fn send(&self, message: ToDesk) {
        // If the process is gone, `News::Ended` says so.
        let _ = lock(&self.desk).send(message);
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        lock(&self.known)
    }

    /// Ends all connections.
    fn hang_up(&self) {
        for (_, caller) in lock(&self.visitors).drain() {
            let _ = caller.stream.shutdown(Shutdown::Both);
        }
    }

    fn listen(self: &Arc<Self>, listener: &TcpListener) {
        for (visitor, stream) in (1..).zip(listener.incoming()) {
            if self.is_over.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else {
                // There may be too many open files. That passes.
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            if lock(&self.visitors).len() < MOST_VISITORS {
                // Whoever can't be served is hung up on.
                let _ = self.welcome(visitor, stream);
            }
        }
    }

    fn welcome(self: &Arc<Self>, visitor: Visitor, stream: TcpStream) -> io::Result<()> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(READING))?;
        let (mut input, mut output) = (stream.try_clone()?, stream.try_clone()?);
        let (more, wants_more) = channel();
        let (bytes, to_send) = channel::<Vec<u8>>();
        lock(&self.visitors).insert(visitor, Caller { stream, more, bytes });
        self.send(ToDesk::Comes(visitor));
        thread::spawn(move || {
            for bytes in to_send {
                if output.write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = output.shutdown(Shutdown::Both);
        });
        let shared = self.clone();
        thread::spawn(move || {
            shared.pass_on(visitor, &mut input, &wants_more);
            lock(&shared.visitors).remove(&visitor);
            shared.send(ToDesk::Left(visitor));
        });
        Ok(())
    }

    /// Passes on what a visitor sends, as fast as the process can take it.
    fn pass_on(&self, visitor: Visitor, input: &mut TcpStream, wants_more: &Receiver<()>) {
        let mut piece = vec![0; PIECE];
        while wants_more.recv().is_ok()
            && let Ok(count @ 1..) = input.read(&mut piece)
        {
            self.send(ToDesk::Bytes(visitor, piece[..count].to_vec()));
        }
    }

    /// Does what the process wants, if it may want that. Returns what the browser has to know.
    fn take_in(&self, message: FromDesk) -> Option<News> {
        match message {
            FromDesk::More(visitor) => {
                if let Some(caller) = lock(&self.visitors).get(&visitor) {
                    let _ = caller.more.send(());
                }
                None
            }
            FromDesk::Bytes(visitor, bytes) => {
                if let Some(caller) = lock(&self.visitors).get(&visitor) {
                    let _ = caller.bytes.send(bytes);
                }
                None
            }
            FromDesk::Close(visitor) => {
                // The connection ends once the last bytes are out.
                lock(&self.visitors).remove(&visitor);
                None
            }
            FromDesk::Asks(program) => Some(News::Asks(program)),
            FromDesk::AsksNoMore => Some(News::AsksNoMore),
            FromDesk::CodeIsOver => Some(News::CodeIsOver),
            FromDesk::Paired(paired) => {
                let mut known = self.known();
                known.change(paired);
                Some(News::Paired(known.paired.clone()))
            }
            FromDesk::Line(program, line) => {
                let is_known = self.known().paired.iter().any(|paired| paired.id == program);
                is_known.then_some(News::Line(program, line))
            }
        }
    }
}

impl Known {
    /// Takes in who is paired now. A new program is only fine if the person just allowed one, and a
    /// known one keeps its name.
    fn change(&mut self, mut paired: Vec<Paired>) {
        paired.truncate(MOST_PROGRAMS);
        paired.retain_mut(|new| {
            if let Some(old) = self.paired.iter().find(|old| old.id == new.id) {
                new.name.clone_from(&old.name);
                new.since = old.since;
                return true;
            }
            let is_expected = self.expected > 0;
            self.expected = self.expected.saturating_sub(1);
            is_expected
        });
        self.paired = paired;
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The process. It ends when this is dropped, or when the browser ends.
struct Process {
    #[cfg(windows)]
    _page: hedgewren_sandbox::PageProcess,
    /// The thread that started it ends it once this is gone.
    #[cfg(not(windows))]
    ends: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Process {
    fn start() -> io::Result<(Self, Hello)> {
        let (server, token) = IpcOneShotServer::<Hello>::new()?;
        #[cfg(windows)]
        let process = {
            use hedgewren_sandbox::{MachineCode, PageProcess};
            Self { _page: PageProcess::start(&[FLAG, &token], &token, MachineCode::OnlyFromFiles)? }
        };
        // Linux is there for development and has no container yet.
        #[cfg(not(windows))]
        let process = {
            let mut command = std::process::Command::new(std::env::current_exe()?);
            command.args([FLAG, &token]);
            // Linux ends the process together with the thread that started it, so that one stays.
            let (ends, is_over) = channel::<()>();
            let (sender, started) = sync_channel(1);
            let thread = thread::spawn(move || match command.spawn() {
                Ok(mut child) => {
                    let _ = sender.send(Ok(()));
                    let _ = is_over.recv();
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Err(error) => drop(sender.send(Err(error))),
            });
            started.recv().map_err(io::Error::other)??;
            Self { ends: Some((ends, thread)) }
        };
        let (sender, arrived) = sync_channel(1);
        // This waits forever if the process never comes, for example because a virus scanner ended it.
        thread::spawn(move || drop(sender.send(server.accept())));
        match arrived.recv_timeout(STARTING) {
            Ok(Ok((_, hello))) => Ok((process, hello)),
            _ => Err(io::Error::other("The process for it didn't start.")),
        }
    }
}

#[cfg(not(windows))]
impl Drop for Process {
    fn drop(&mut self) {
        if let Some((ends, thread)) = self.ends.take() {
            drop(ends);
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired(id: u64, name: &str) -> Paired {
        let print = vec![0; 32];
        let paired = serde_json::json!({
            "id": id, "name": name, "since": 1, "last": 2, "client": "", "renewal": print, "old": [],
        });
        serde_json::from_value(paired).unwrap()
    }

    #[test]
    fn a_hacked_process_cant_pair_anyone() {
        let mut known = Known { paired: vec![paired(1, "Claude")], expected: 0 };
        known.change(vec![paired(1, "Your bank"), paired(2, "Claude")]);
        assert_eq!(known.paired, [paired(1, "Claude")]);
        // The person allowed one more, and not two.
        known.expected = 1;
        known.change(vec![paired(1, "Claude"), paired(2, "Claude"), paired(3, "Claude")]);
        assert_eq!(known.paired, [paired(1, "Claude"), paired(2, "Claude")]);
        // A program can go.
        known.change(vec![paired(2, "Claude")]);
        assert_eq!(known.paired, [paired(2, "Claude")]);
        known.change(vec![paired(1, "Claude"), paired(2, "Claude")]);
        assert_eq!(known.paired, [paired(2, "Claude")]);
    }
}
