//! Remote agents: an AI program such as Claude on a phone uses this window from somewhere else.
//!
//! `hedgewren_frontdesk` lets it in, and `agent.rs` works for it like for any other agent, but only in
//! clean pages. This is what is between them: whether it is on and for how long, who is paired, and
//! what the person sees of it. It is off until the person turns it on, and Stop on the card turns it
//! off again.
//!
//! The choice is in a file of its own, because the browser needs it before someone types a passphrase.
//! It has no keys in it, only their fingerprints. Clean slate deletes it.

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::Duration;
use std::{fs, thread};

use hedgewren_core::Url;
use hedgewren_frontdesk::{Address, INVITED, News, Paired, Program, Reception, new_code};
use hedgewren_sandbox::{Awake, Connection};
use serde::{Deserialize, Serialize};

use crate::agent;
use crate::guest::{Handle, REMOTE, Wish as Question};
use crate::mode::{self, REMOTE as FILE};
use crate::window::Browser;

/// How long it stays on, unless the person wants it to stay until they turn it off.
const SHIFT: u64 = 8 * 60 * 60;
/// Stands for "until I turn it off".
const ALWAYS: u64 = u64::MAX;
/// How much a program can ask for in a day. That is a lot, and still not endless.
const MOST_CALLS: u32 = 2000;
const DAY: u64 = 24 * 60 * 60;
/// How many of the last websites the settings show.
const MOST_SITES: usize = 8;
/// How often to look whether the time is over, or another window turned it off.
const LOOKING: Duration = Duration::from_secs(5);
/// Where the port is. No other program of Windows usually has one there.
const PORTS: std::ops::Range<u64> = 20_000..40_000;

/// What stays from one start to the next.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Until when it is on, in seconds since 1970.
    until: u64,
    /// Where it listens on this computer. It stays the same, because another program leads there.
    port: u16,
    /// The address on the internet that leads there.
    address: String,
    /// Whether it stays on until the person turns it off.
    pub stays: bool,
    /// Whether this computer stays awake meanwhile.
    pub is_awake: bool,
    paired: Vec<Paired>,
}

impl Saved {
    /// Reads the file. If nobody can tell what the person chose, it is off, and nobody is paired.
    fn read(folder: &Path) -> Self {
        let file = fs::read(folder.join(FILE)).ok();
        file.and_then(|file| serde_json::from_slice(&file).ok()).unwrap_or_default()
    }

    fn write(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let text = serde_json::to_vec(self).expect("these are only words and numbers");
        hedgewren_vault::write(&folder.join(FILE), &text)
    }

    fn is_on(&self) -> bool {
        now() < self.until
    }

    pub fn address(&self) -> Option<Address> {
        Address::read(&self.address).ok()
    }
}

/// What the person wants in the settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    TurnOn,
    TurnOff,
    /// Uses this address from now on.
    Address(Address),
    /// Whether it stays on, and whether the computer stays awake.
    Choose {
        stays: bool,
        is_awake: bool,
    },
    /// Shows a code for a new program, or hides it.
    Invite(bool),
    Remove(Program),
}

pub enum State {
    Off,
    Starting,
    On(Arc<Reception>),
    /// Why it isn't on.
    Failed(String),
}

/// Everything about remote agents that belongs to a window.
pub struct Remote {
    window: Handle,
    folder: PathBuf,
    saved: Saved,
    /// Where to listen if no port is chosen yet.
    port: u16,
    pub state: State,
    /// The number of this start, so that nobody listens to an earlier one.
    round: u64,
    /// The thread that watches the time ends once this is gone.
    watcher: Option<Sender<()>>,
    /// The code in the window, and until when it works.
    code: Option<(String, u64)>,
    /// Whether the last code ended because of too many wrong ones.
    pub code_was_wrong: bool,
    guests: HashMap<Program, Guest>,
    /// Why the last change isn't saved.
    pub problem: Option<String>,
}

/// A program that came since this window is open.
struct Guest {
    /// The number that its agent has for the window.
    session: u64,
    /// Where its lines go. Without this, it isn't here at the moment.
    lines: Option<Sender<String>>,
    /// When it came last.
    last: u64,
    /// The day of that, and how much it asked for since then.
    day: u64,
    calls: u32,
    /// The websites that it opened, the newest first.
    sites: VecDeque<String>,
}

/// A program that is paired, for the settings.
pub struct Known<'a> {
    pub id: Program,
    pub name: &'a str,
    pub last: u64,
    pub sites: Vec<&'a str>,
}

/// The time in seconds since 1970.
fn now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_secs())
}

impl Remote {
    /// Goes on where the person left off.
    pub fn new(window: Handle) -> Self {
        let folder = mode::folder();
        let saved = Saved::read(&folder);
        let number = RandomState::new().hash_one(0) % (PORTS.end - PORTS.start);
        let port = u16::try_from(PORTS.start + number).expect("all of them are small enough");
        let mut remote = Self {
            window,
            folder,
            port: if saved.port == 0 { port } else { saved.port },
            saved,
            state: State::Off,
            round: 0,
            watcher: None,
            code: None,
            code_was_wrong: false,
            guests: HashMap::new(),
            problem: None,
        };
        if remote.saved.is_on() {
            remote.start();
        }
        remote
    }

    pub fn saved(&self) -> &Saved {
        &self.saved
    }

    /// Until when it is on, or nothing if it is on until the person turns it off.
    pub fn until(&self) -> Option<u64> {
        Some(self.saved.until).filter(|until| *until != ALWAYS)
    }

    /// The port on this computer, for the command that leads there.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The code to show, and until when.
    pub fn code(&self) -> Option<(&str, u64)> {
        let code = self.code.as_ref().filter(|(_, until)| now() < *until);
        code.map(|(code, until)| (code.as_str(), *until))
    }

    pub fn known(&self) -> Vec<Known<'_>> {
        let known = self.saved.paired.iter().map(|paired| {
            let guest = self.guests.get(&paired.id);
            Known {
                id: paired.id,
                name: &paired.name,
                last: guest.map_or(0, |guest| guest.last).max(paired.last),
                sites: guest
                    .map(|guest| guest.sites.iter().map(String::as_str).collect())
                    .unwrap_or_default(),
            }
        });
        known.collect()
    }

    /// Changes what is on the disk. Another window may have changed it too.
    fn save(&mut self, change: impl Fn(&mut Saved)) {
        self.saved = Saved::read(&self.folder);
        change(&mut self.saved);
        if self.saved.port == 0 {
            self.saved.port = self.port;
        }
        self.port = self.saved.port;
        let result = self.saved.write(&self.folder);
        self.problem = result.err().map(|error| format!("Hedgewren couldn't save this. {error}"));
    }

    fn turn_on(&mut self) {
        self.save(|saved| saved.until = if saved.stays { ALWAYS } else { now() + SHIFT });
        self.start();
    }

    /// Opens the front desk on a thread of its own, because that takes a moment.
    fn start(&mut self) {
        self.close();
        let Some(address) = self.saved.address() else {
            self.state = State::Off;
            return;
        };
        self.state = State::Starting;
        let round = self.round;
        self.watch();
        let (window, port, paired) = (self.window.clone(), self.port, self.saved.paired.clone());
        thread::spawn(move || {
            let teller = window.clone();
            let tell = move |news| {
                teller.ask(move |browser| browser.remote_news(round, news));
            };
            let result = Reception::open(port, &address, paired, tell).map(Arc::new);
            window.ask(move |browser| {
                let Some(remote) = browser.guests.remote.as_mut() else { return };
                if remote.round == round {
                    remote.state = match result {
                        Ok(reception) => State::On(reception),
                        Err(error) if error.kind() == io::ErrorKind::AddrInUse => State::Failed(
                            "Another window of Hedgewren does this already, or another program uses \
                             the same port."
                                .to_owned(),
                        ),
                        Err(error) => State::Failed(format!("It didn't start. {error}")),
                    };
                }
                browser.request_redraw();
            });
        });
    }

    /// Looks from time to time whether the time is over, and keeps the computer awake meanwhile.
    fn watch(&mut self) {
        let (sender, is_over) = channel();
        self.watcher = Some(sender);
        let (window, folder, round) = (self.window.clone(), self.folder.clone(), self.round);
        thread::spawn(move || {
            let mut awake = None;
            loop {
                let saved = Saved::read(&folder);
                if !saved.is_on() {
                    window.ask(move |browser| browser.remote_is_over(round));
                    return;
                }
                if saved.is_awake != awake.is_some() {
                    awake = saved.is_awake.then(Awake::stay);
                }
                if is_over.recv_timeout(LOOKING) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
    }

    /// Closes the front desk. Every program there loses its connection.
    fn close(&mut self) {
        self.round += 1;
        self.state = State::Off;
        self.watcher = None;
        self.code = None;
        for guest in self.guests.values_mut() {
            guest.lines = None;
        }
    }

    fn turn_off(&mut self) {
        self.save(|saved| saved.until = 0);
        self.close();
    }

    fn invite(&mut self, shows: bool) {
        self.code_was_wrong = false;
        let State::On(reception) = &self.state else { return };
        self.code = shows.then(|| (new_code(), now() + INVITED));
        reception.invite(self.code.as_ref().map(|(code, _)| code.clone()));
    }

    /// Whether the agent may ask for one more thing today.
    pub fn counts(&mut self, session: u64) -> bool {
        let Some(guest) = self.guests.values_mut().find(|guest| guest.session == session) else {
            return false;
        };
        let day = now() / DAY;
        if std::mem::replace(&mut guest.day, day) != day {
            guest.calls = 0;
        }
        guest.calls += 1;
        guest.calls <= MOST_CALLS
    }

    /// Notes that an agent opened a website, for the settings. That is nowhere on the disk.
    pub fn visits(&mut self, session: u64, address: &Url) {
        let guest = self.guests.values_mut().find(|guest| guest.session == session);
        let site = address.host_str().map(|host| host.trim_start_matches("www."));
        if let (Some(guest), Some(site)) = (guest, site) {
            guest.sites.retain(|other| other != site);
            guest.sites.push_front(site.to_owned());
            guest.sites.truncate(MOST_SITES);
        }
    }

    /// Passes a line of a program on to its agent, which starts with the first one.
    fn pass_on(&mut self, program: Program, line: String) {
        let State::On(reception) = &self.state else { return };
        let Some(paired) = self.saved.paired.iter().find(|paired| paired.id == program) else {
            return;
        };
        // Each start has a number of its own, so that what the person refused before is over.
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let new_session = || REMOTE + 1 + COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let guest = self.guests.entry(program).or_insert_with(|| Guest {
            session: 0,
            lines: None,
            last: 0,
            day: 0,
            calls: 0,
            sites: VecDeque::new(),
        });
        guest.last = now();
        if let Some(lines) = &guest.lines
            && lines.send(line.clone()).is_ok()
        {
            return;
        }
        let (sender, lines) = channel();
        let _ = sender.send(line);
        guest.lines = Some(sender);
        guest.session = new_session();
        let connection = Connection {
            input: Box::new(Lines { lines, left: VecDeque::new() }),
            output: Box::new(Answers { program, reception: Arc::downgrade(reception) }),
        };
        let (session, name, window) = (guest.session, paired.name.clone(), self.window.clone());
        thread::spawn(move || agent::serve_afar(session, name, connection, window));
    }
}

/// What a program says, as a connection.
struct Lines {
    lines: Receiver<String>,
    left: VecDeque<u8>,
}

impl Read for Lines {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            // Without anyone who sends more, this is the end.
            let Ok(line) = self.lines.recv() else { return Ok(0) };
            self.left.extend(line.into_bytes());
            self.left.push_back(b'\n');
        }
        self.left.read(buffer)
    }
}

/// The way back to a program. The front desk closes also if an agent still has this.
struct Answers {
    program: Program,
    reception: Weak<Reception>,
}

impl Write for Answers {
    /// Takes whole lines, as the agent writes them.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let reception = self.reception.upgrade().ok_or(io::ErrorKind::BrokenPipe)?;
        reception.send(self.program, String::from_utf8_lossy(bytes).into_owned());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Browser {
    /// Does what the person wants in the settings.
    pub fn change_remote(&mut self, wish: Wish) {
        let Some(remote) = self.guests.remote.as_mut() else { return };
        match wish {
            Wish::TurnOn => remote.turn_on(),
            Wish::TurnOff => return self.turn_remote_off(),
            Wish::Address(address) => {
                let is_on = remote.saved.is_on();
                remote.save(|saved| saved.address = address.host().to_owned());
                if is_on {
                    remote.start();
                }
            }
            Wish::Choose { stays, is_awake } => {
                let changes = remote.saved.stays != stays;
                remote.save(|saved| {
                    saved.is_awake = is_awake;
                    saved.stays = stays;
                    if changes && saved.is_on() {
                        saved.until = if stays { ALWAYS } else { now() + SHIFT };
                    }
                });
            }
            Wish::Invite(shows) => remote.invite(shows),
            Wish::Remove(program) => {
                if let State::On(reception) = &remote.state {
                    reception.remove(program);
                }
                remote.save(|saved| saved.paired.retain(|paired| paired.id != program));
                self.remote_leaves(program);
            }
        }
        self.request_redraw();
    }

    /// Ends remote agents until the person turns them on again.
    pub fn turn_remote_off(&mut self) {
        let Some(remote) = self.guests.remote.as_mut() else { return };
        remote.turn_off();
        self.remote_ends();
    }

    /// The time is over, or another window turned it off.
    fn remote_is_over(&mut self, round: u64) {
        let Some(remote) = self.guests.remote.as_mut() else { return };
        if remote.round == round {
            remote.saved = Saved::read(&remote.folder);
            remote.close();
            self.remote_ends();
        }
    }

    /// Takes everything from remote agents that they have in this window.
    fn remote_ends(&mut self) {
        let Some(remote) = &self.guests.remote else { return };
        let sessions: Vec<_> = remote.guests.values().map(|guest| guest.session).collect();
        self.no_one_waits_to_pair();
        sessions.into_iter().for_each(|session| self.forget(session));
        self.request_redraw();
    }

    /// A program isn't paired any more.
    fn remote_leaves(&mut self, program: Program) {
        let Some(remote) = self.guests.remote.as_mut() else { return };
        if let Some(guest) = remote.guests.remove(&program) {
            self.forget(guest.session);
        }
    }

    /// The person said whether a program may be paired.
    pub fn decide_on_remote(&mut self, allows: bool) {
        if let Some(remote) = &self.guests.remote
            && let State::On(reception) = &remote.state
        {
            reception.decide(allows);
        }
    }

    /// Does what the front desk says.
    fn remote_news(&mut self, round: u64, news: News) {
        let Some(remote) = self.guests.remote.as_mut().filter(|remote| remote.round == round)
        else {
            return;
        };
        match news {
            // Nobody can type a code that the window doesn't show.
            News::Asks(_) if remote.code().is_none() => self.decide_on_remote(false),
            News::Asks(name) => {
                remote.code = None;
                self.ask_person(REMOTE, name, Question::Pair);
            }
            News::AsksNoMore => self.no_one_waits_to_pair(),
            News::CodeIsOver => {
                remote.code = None;
                remote.code_was_wrong = true;
            }
            News::Paired(paired) => {
                let gone = remote.saved.paired.iter().map(|old| old.id);
                let gone: Vec<_> =
                    gone.filter(|id| paired.iter().all(|new| new.id != *id)).collect();
                remote.save(|saved| saved.paired.clone_from(&paired));
                gone.into_iter().for_each(|program| self.remote_leaves(program));
            }
            News::Line(program, line) => return remote.pass_on(program, line),
            News::Ended => {
                remote.close();
                remote.state = State::Failed("It stopped by itself.".to_owned());
                self.remote_ends();
            }
        }
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;

    #[test]
    fn a_choice_stays_and_a_damaged_file_is_off() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("Hedgewren");
        assert_eq!(Saved::read(&folder), Saved::default());
        assert!(!Saved::default().is_on());
        let saved = Saved {
            until: ALWAYS,
            port: 23_456,
            address: "my-pc.tail1234.ts.net".to_owned(),
            stays: true,
            is_awake: true,
            paired: Vec::new(),
        };
        saved.write(&folder).unwrap();
        assert_eq!(Saved::read(&folder), saved);
        assert!(saved.is_on() && saved.address().is_some());
        for text in ["", "{", r#"{"until":-1}"#, r#"{"until":"always"}"#] {
            fs::write(folder.join(FILE), text).unwrap();
            assert!(!Saved::read(&folder).is_on(), "{text}");
        }
    }

    #[test]
    fn lines_arrive_whole() {
        let (sender, lines) = channel();
        let mut input = BufReader::new(Lines { lines, left: VecDeque::new() });
        sender.send("one".to_owned()).unwrap();
        sender.send("x".repeat(100_000)).unwrap();
        drop(sender);
        let mut line = String::new();
        input.read_line(&mut line).unwrap();
        assert_eq!(line, "one\n");
        line.clear();
        input.read_line(&mut line).unwrap();
        assert_eq!(line.len(), 100_001);
        assert_eq!(input.read_line(&mut line).unwrap(), 0);
    }
}
