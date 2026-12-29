//! Works for an AI agent in the window.
//!
//! Each agent has a thread here that does what it asks for, step by step, waits until the page is
//! ready, and words the answers. Everything that touches the window or a page goes through
//! `guest.rs`. The protections for websites hold here too, because the agent uses the same pages as
//! the person.
//!
//! Every clean page has a thread of its own, so an agent can do something in several at once. Pages
//! that it only reads are in `many.rs`.

mod collect;
mod fetch;
mod files;
mod film;
mod many;
mod mouse;
mod picture;
mod queue;
mod script;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hedgewren_agent::{
    Answer, Call, Direction, Incoming, Move, Order, Outline, Reference, Scroll, Step, TabId, Tool,
    page_block,
};
use hedgewren_core::{Url, parse_address};
use hedgewren_engine::{Failure, Later, NoAnswer, Page, leads_home};
use hedgewren_sandbox::Connection;
use serde_json::Value;
use winit::dpi::PhysicalSize;

use self::collect::Collected;
use self::files::Files;
use self::film::Film;
use self::many::Memory;
use crate::aside::MOST_PAGES;
use crate::guest::{COMMANDS, Entry, Gone, Handle, Look, NoPage, Opening, Pass, Seat, State};
use crate::mode;
use crate::rights::Rights;
use crate::tab::Tab;
use crate::window::Browser;

const MOST_TITLE: usize = 300;
const MOST_NAME: usize = 40;

/// How long a page may take to load.
const LOADING: Duration = Duration::from_secs(30);
/// How long a page may take to answer a question.
const ANSWERING: Duration = Duration::from_secs(10);
/// A page is quiet if nothing new happens for this long, and it has nothing left to do.
const QUIET: Duration = Duration::from_millis(60);
/// The same between two steps, where the agent doesn't look at the page.
const BRIEF: Duration = Duration::from_millis(30);
/// A page that did nothing for this long was quiet before the agent came.
const REST: Duration = Duration::from_millis(500);
/// Some pages are never quiet.
const RESTLESS: Duration = Duration::from_secs(4);
/// A page that draws nothing new for this long doesn't move. That is three pictures.
const STILL: Duration = Duration::from_millis(50);
/// How long to wait for a page that moves. Most menus take less than this to open, and some pages
/// move all the time.
const MOVING: Duration = Duration::from_millis(400);
/// How long a page gets to show anything at all after a click. Many search fields wait for a moment
/// after the last key.
const REACTING: Duration = Duration::from_millis(400);
/// How long to look at a field that has another text than the agent typed.
const DOUBT: Duration = Duration::from_millis(200);
/// How long a text has to stay in a field before it is sent.
const STAYING: Duration = Duration::from_millis(100);
/// How long several steps in one call can take. Most programs wait a minute for an answer.
const STEPPING: Duration = Duration::from_secs(30);
const MOST_WAITING: Duration = Duration::from_secs(30);
/// How long the person gets to decide whether an agent may start. Most programs wait a minute for an
/// answer, and the page has to load in that time too.
const DECIDING: Duration = Duration::from_secs(30);
/// The same for a command in a terminal, where nothing but the person waits.
const DECIDING_ON_COMMANDS: Duration = Duration::from_secs(120);
/// How long a command waits until another agent is done. An agent that does nothing for a minute has to
/// make way, so this is always enough then.
const QUEUING: Duration = Duration::from_secs(90);
/// How long an agent waits for the person to be done with something else.
const PATIENCE: Duration = Duration::from_secs(20);
/// How often to look whether the person changed what agents may do, while one is at work.
const LOOKING: Duration = Duration::from_millis(500);
/// How often to look what the page does.
const TICK: Duration = Duration::from_millis(16);

/// Works for an AI program that is somewhere else, until that is gone. See `remote.rs`.
pub fn serve_afar(number: u64, program: String, connection: Connection, window: Handle) {
    let input = BufReader::new(connection.input);
    let guest = Guest { number, program, is_command: false, is_afar: true };
    work_for(guest, input, connection.output, window);
}

/// Works for one AI program, or for one command in a terminal, until that closes the line. `number` is
/// one that no other has.
pub fn serve(number: u64, connection: Connection, window: Handle) {
    /// One command after the other works here, because they are all the same guest for the window.
    static COMMAND: Mutex<()> = Mutex::new(());
    let mut input = BufReader::new(connection.input);
    let mut hello = String::new();
    if !matches!(input.read_line(&mut hello), Ok(1..)) {
        return;
    }
    let hello: Value = serde_json::from_str(&hello).unwrap_or_default();
    let program = hello["program"].as_str().unwrap_or("An AI program");
    let program = clean(program).chars().take(MOST_NAME).collect();
    let is_command = hello["command"] == true;
    let number = if is_command { COMMANDS } else { number };
    let _turn = is_command.then(|| COMMAND.lock().unwrap_or_else(PoisonError::into_inner));
    let guest = Guest { number, program, is_command, is_afar: false };
    work_for(guest, input, connection.output, window);
}

/// Who an agent is for the window.
struct Guest {
    number: u64,
    program: String,
    is_command: bool,
    is_afar: bool,
}

fn work_for(
    Guest { number, program, is_command, is_afar }: Guest,
    mut input: BufReader<Box<dyn Read + Send>>,
    output: Box<dyn Write + Send>,
    window: Handle,
) {
    let line = Arc::new(Line {
        output: Mutex::new(output),
        waiting: Mutex::default(),
        ended: AtomicBool::new(false),
    });
    let (sender, calls) = channel();
    thread::spawn({
        let line = line.clone();
        move || line.listen(&mut input, is_afar, |call| drop(sender.send(call)))
    });
    let settings = mode::folder();
    let agent = Agent {
        number,
        is_command,
        is_afar,
        program,
        window,
        line,
        files: Mutex::new(if is_afar { Files::none(&settings) } else { Files::new(&settings) }),
        collected: Mutex::default(),
        settings,
        next: AtomicU32::new(1),
        has_worked: AtomicBool::new(false),
        desks: Mutex::default(),
        memory: Mutex::default(),
    };
    let agent = Arc::new(agent);
    agent.work(calls);
    agent.window.ask(move |browser| match is_command {
        true => browser.command_ends(),
        false => browser.forget(number),
    });
}

/// What all threads of an agent share.
struct Agent {
    number: u64,
    /// Whether this is a command in a terminal. Those only work in clean pages.
    is_command: bool,
    /// Whether this is a remote agent. Those get real tabs only if the person chose that, and nothing
    /// of this computer.
    is_afar: bool,
    program: String,
    window: Handle,
    line: Arc<Line>,
    /// The folder where the person's choice is.
    settings: PathBuf,
    /// The number of the next new element, in whatever page. So a reference to something in a page
    /// that is gone never means something else in the next page.
    next: AtomicU32,
    /// Whether the person ever let it in.
    has_worked: AtomicBool,
    desks: Mutex<Desks>,
    /// What it read lately, without the tabs and clean pages.
    memory: Mutex<Memory>,
    /// The rows that it collected last.
    collected: Mutex<Option<Collected>>,
    files: Mutex<Files>,
}

/// The threads for clean pages.
#[derive(Default)]
struct Desks {
    /// The one that reads many pages at once. There is only one, so that a website doesn't get more
    /// questions from an agent that does this several times.
    reading: Option<u32>,
    /// How to reach each of them.
    calls: HashMap<u32, Sender<Call>>,
    /// Which one has which page.
    pages: HashMap<TabId, u32>,
    count: u32,
}

impl Agent {
    /// Why an address of this computer or the home network doesn't open.
    fn at_home(&self) -> &'static str {
        if self.is_afar { AT_HOME_FROM_AFAR } else { AT_HOME }
    }

    fn explain(&self, address: &Url, why: Failure) -> String {
        match why {
            Failure::Blocked if leads_home(address) => self.at_home().to_owned(),
            _ => explain(address, why),
        }
    }

    /// Whether it gets real tabs, and not only clean pages.
    fn has_tabs(&self, rights: Rights) -> bool {
        if self.is_afar { rights.tabs_afar } else { rights.tabs }
    }

    /// Whether an address opens in a clean page, if the agent asks for one or for none. Commands hear
    /// that they have to ask for it.
    fn opens_aside(&self, clean: bool) -> bool {
        clean || !self.is_command && !self.has_tabs(Rights::read(&self.settings))
    }

    /// Passes every call on to the thread that has the page, until there are no more.
    fn work(self: &Arc<Self>, calls: Receiver<Call>) {
        let (main, own) = channel();
        let mut threads = vec![self.start(None, own)];
        for call in calls {
            let Some(call) = self.pass_aside(call, &mut threads) else { continue };
            if main.send(call).is_err() {
                break;
            }
        }
        drop(main);
        self.desks().calls.clear();
        for thread in threads {
            let _ = thread.join();
        }
    }

    /// Passes a call on that is about a clean page. Returns it if it isn't, or if nobody has such a
    /// page. The person's tabs then say that there is none.
    fn pass_aside(self: &Arc<Self>, call: Call, threads: &mut Vec<JoinHandle<()>>) -> Option<Call> {
        let mut desks = self.desks();
        let desk = match &call.order {
            Ok(Order { tab: Some(tab), .. }) => desks.pages.get(tab).copied(),
            Ok(Order { tab: None, tool }) => {
                let reads = tool.reads_aside();
                let known = desks.reading.filter(|desk| reads && desks.calls.contains_key(desk));
                let opens = match tool {
                    Tool::OpenPage { clean, .. } => self.opens_aside(*clean),
                    _ => false,
                };
                if !reads && !opens {
                    None
                } else if known.is_some() {
                    known
                } else {
                    let desk = desks.new_desk();
                    let (sender, own) = channel();
                    desks.calls.insert(desk, sender);
                    threads.retain(|thread| !thread.is_finished());
                    threads.push(self.start(Some(desk), own));
                    if reads {
                        desks.reading = Some(desk);
                    }
                    Some(desk)
                }
            }
            _ => None,
        };
        match desk.and_then(|desk| desks.calls.get(&desk)) {
            Some(sender) => sender.send(call).err().map(|back| back.0),
            None => Some(call),
        }
    }

    /// Starts a thread that does one call after the other.
    fn start(self: &Arc<Self>, desk: Option<u32>, calls: Receiver<Call>) -> JoinHandle<()> {
        let mut session = Session::new(self.clone(), desk);
        thread::spawn(move || {
            for call in &calls {
                session.serve(call);
                if !session.is_needed() {
                    break;
                }
            }
            // Nobody finds this thread from now on, but a call may have come in the meantime.
            if let Some(desk) = desk {
                session.agent.desks().leave(desk);
                calls.try_iter().for_each(|call| session.serve(call));
            }
        })
    }

    fn desks(&self) -> MutexGuard<'_, Desks> {
        self.desks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Desks {
    fn new_desk(&mut self) -> u32 {
        self.count += 1;
        self.count
    }

    fn leave(&mut self, desk: u32) {
        self.calls.remove(&desk);
        self.pages.retain(|_, other| *other != desk);
    }
}

/// The connection to the program of the agent.
struct Line {
    output: Mutex<Box<dyn Write + Send>>,
    /// The numbers of the calls that the agent still waits for.
    waiting: Mutex<Vec<String>>,
    ended: AtomicBool,
}

impl Line {
    /// Reads what the agent says until it closes the line.
    fn listen(&self, input: &mut impl BufRead, is_afar: bool, mut pass_on: impl FnMut(Call)) {
        let read = if is_afar { hedgewren_agent::read_from_afar } else { hedgewren_agent::read };
        let mut bytes = Vec::new();
        while !self.ended.load(Ordering::Relaxed) {
            bytes.clear();
            if !matches!(input.read_until(b'\n', &mut bytes), Ok(1..)) {
                break;
            }
            match read(&String::from_utf8_lossy(&bytes)) {
                Incoming::Reply(reply) => self.send(&reply),
                Incoming::Call(call) => {
                    self.waiting().push(call.id.to_string());
                    pass_on(call);
                }
                Incoming::Cancelled(id) => {
                    self.stop_waiting(&id.to_string());
                }
                Incoming::Nothing => {}
            }
        }
        self.ended.store(true, Ordering::Relaxed);
    }

    fn send(&self, line: &str) {
        let mut output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        if output.write_all(format!("{line}\n").as_bytes()).is_err() {
            // Nobody listens any more.
            self.ended.store(true, Ordering::Relaxed);
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Vec<String>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether the agent was waiting for this call.
    fn stop_waiting(&self, id: &str) -> bool {
        let mut waiting = self.waiting();
        let place = waiting.iter().position(|other| other == id);
        place.map(|place| waiting.remove(place)).is_some()
    }

    fn is_wanted(&self, id: &str) -> bool {
        !self.ended.load(Ordering::Relaxed) && self.waiting().iter().any(|other| other == id)
    }
}

/// Works in one place, which is the person's tabs or a clean page with everything that it opened.
struct Session {
    agent: Arc<Agent>,
    seat: Seat,
    /// The number of the call that it works on.
    call: Option<String>,
    /// What the agent gave the call to hear how far it is.
    progress: Option<Value>,
    /// What the agent knows about its tabs.
    tabs: HashMap<TabId, Known>,
    /// The tab that the call is about.
    tab: TabId,
    /// When it last did something in a page.
    acted: Instant,
    /// When it began to do that. What the page asks its website for can come before the end.
    began: Instant,
    /// Until when that may show nothing yet.
    patient_until: Instant,
    /// The field that it typed into, if that was the last thing it did.
    typed: Option<Reference>,
    rights: Rights,
    /// When it last looked at that choice.
    looked: Instant,
    /// How long a page may take to load. After that, the agent gets what is there.
    opening: Duration,
    /// Whether it only reads, so that nobody draws its pages and nothing has to stand still.
    only_reads: bool,
    /// The film that it takes at the moment.
    film: Option<Film>,
}

/// What an agent knows about a tab.
#[derive(Default)]
struct Known {
    /// What it saw last, and in which visit.
    seen: Option<(usize, Outline)>,
    /// The title and the address that it saw last.
    title: String,
    place: String,
    /// The size of its last screenshot, and how many pixels of the page one pixel of that shows. There
    /// is none if that showed more than what was in sight.
    picture: Option<((u32, u32), f32, PhysicalSize<u32>)>,
    /// Whether the page didn't answer. Such a page may not even leave for another one.
    is_stuck: bool,
}

/// Why a call stopped before it was done.
enum Stop {
    /// The agent gets this text instead of an answer.
    Because(String),
    /// The page did something that comes first, such as showing a message box.
    Look,
    /// The agent doesn't want an answer any more, or the window is closed.
    Unwanted,
}

impl From<String> for Stop {
    fn from(reason: String) -> Self {
        Self::Because(reason)
    }
}

impl From<&str> for Stop {
    fn from(reason: &str) -> Self {
        Self::Because(reason.to_owned())
    }
}

type Done<T = Answer> = Result<T, Stop>;

impl Session {
    fn new(agent: Arc<Agent>, desk: Option<u32>) -> Self {
        Self {
            seat: Seat { session: agent.number, desk },
            agent,
            call: None,
            progress: None,
            tabs: HashMap::new(),
            tab: TabId::NONE,
            acted: Instant::now(),
            began: Instant::now(),
            patient_until: Instant::now(),
            typed: None,
            rights: Rights::default(),
            looked: Instant::now(),
            opening: LOADING,
            only_reads: false,
            film: None,
        }
    }

    /// Whether there can be another call for this place.
    fn is_needed(&self) -> bool {
        let seat = self.seat;
        seat.desk.is_none()
            || self.agent.window.ask(move |browser| browser.agent_has_pages(seat)) == Some(true)
    }

    fn serve(&mut self, call: Call) {
        let id = call.id.to_string();
        if !self.agent.line.is_wanted(&id) {
            return;
        }
        self.call = Some(id.clone());
        self.film = None;
        self.progress.clone_from(&call.progress);
        let result = match call.order.clone() {
            Ok(order) => self.obey(order),
            Err(wrong) => Err(wrong.into()),
        };
        let result = match result {
            Err(Stop::Look) => self.describe(None),
            result => result,
        };
        let seat = self.seat;
        self.agent.window.ask(move |browser| browser.agent_ends(seat));
        self.call = None;
        let answer = match result {
            Ok(answer) => answer,
            Err(Stop::Because(text)) => {
                let text = if self.agent.is_command { for_command(text) } else { text };
                Answer { text, failed: true, ..Answer::default() }
            }
            Err(Stop::Look | Stop::Unwanted) => return,
        };
        if self.agent.line.stop_waiting(&id) {
            self.agent.line.send(&hedgewren_agent::answer(&call, answer));
        }
    }

    /// Runs this in the window.
    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Browser, Seat) -> T + Send + 'static,
    ) -> Done<T> {
        let seat = self.seat;
        self.agent.window.ask(move |browser| job(browser, seat)).ok_or(Stop::Unwanted)
    }

    /// The same for something that only works with a tab or a clean page.
    fn ask_there<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Browser, Seat) -> Result<T, Gone> + Send + 'static,
    ) -> Done<T> {
        let is_clean = self.seat.desk.is_some();
        self.ask(job)?.map_err(|gone| match gone {
            Gone::Stopped if is_clean => STOPPED_ASIDE.into(),
            Gone::Stopped => STOPPED.into(),
            Gone::NotAllowed => NOT_ALLOWED.into(),
            Gone::Closed if is_clean => LOST_ASIDE.into(),
            Gone::Closed => LOST.into(),
        })
    }

    /// Runs this with the page of the agent.
    fn page<T: Send + 'static>(&self, job: impl FnOnce(&Page) -> T + Send + 'static) -> Done<T> {
        self.ask_there(move |browser, seat| browser.with_agent_page(seat, job))
    }

    /// The same for what only works in front of the person: `pointer` goes there, if there is one.
    fn hands<T: Send + 'static>(
        &self,
        pointer: Option<(f32, f32)>,
        job: impl FnOnce(&Page) -> T + Send + 'static,
    ) -> Done<T> {
        let job = move |browser: &mut Browser, seat| browser.with_agent_hands(seat, pointer, job);
        self.ask_there(job)?.ok_or_else(|| ELSEWHERE.into())
    }

    fn note(&self, note: impl Into<String>) -> Done<()> {
        let note = note.into();
        self.ask(move |browser, seat| browser.agent_notes(seat, note))
    }

    /// Goes on in this tab, because a page can open another one.
    fn go_to_tab(&mut self, tab: TabId) {
        if std::mem::replace(&mut self.tab, tab) != tab
            && let Some(desk) = self.seat.desk
        {
            self.agent.desks().pages.insert(tab, desk);
        }
    }

    fn known(&mut self) -> &mut Known {
        self.tabs.entry(self.tab).or_default()
    }

    /// Finds out what agents may do now, and stops this one if that is nothing.
    fn look_at_rights(&mut self) -> Done<()> {
        self.looked = Instant::now();
        let before = std::mem::replace(&mut self.rights, Rights::read(&self.agent.settings));
        // Someone who turned this on for a program on this computer didn't mean one that is far away.
        self.rights.home &= !self.agent.is_afar;
        if !self.rights.allowed {
            self.ask(|browser, seat| browser.forget(seat.session))?;
            return Err(TURNED_OFF.into());
        }
        if before != self.rights {
            let rights = self.rights;
            self.ask(move |browser, seat| browser.agent_may(seat.session, rights))?;
        }
        Ok(())
    }

    /// Waits until the agent may start.
    fn come_in(&mut self) -> Done<()> {
        let is_command = self.agent.is_command;
        let deciding = if is_command { DECIDING_ON_COMMANDS } else { DECIDING };
        let (start, mut is_said) = (Instant::now(), false);
        loop {
            // The person allowed a remote agent when they paired it.
            let asks = self.rights.asks && !self.agent.is_afar;
            let program = self.agent.program.clone();
            match self.ask(move |browser, seat| browser.let_in(seat.session, &program, asks))? {
                Entry::Open => {
                    self.agent.has_worked.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                Entry::Refused if self.agent.has_worked.load(Ordering::Relaxed) => {
                    return Err(STOPPED.into());
                }
                Entry::Refused => return Err(REFUSED.into()),
                Entry::Taken(_) if is_command && start.elapsed() < QUEUING => {}
                Entry::Taken(other) => {
                    return Err(format!(
                        "{other} is using the browser at the moment, and only one agent can do that \
                         at a time. Try again in a minute."
                    )
                    .into());
                }
                Entry::Asking if start.elapsed() > deciding => return Err(UNDECIDED.into()),
                Entry::Asking => {
                    if let Some(token) = self.progress.as_ref().filter(|_| !is_said) {
                        self.agent.line.send(&hedgewren_agent::progress(token, 0, 1, PRESS_ALLOW));
                        is_said = true;
                    }
                }
            }
            self.still_wanted()?;
            thread::sleep(TICK * 6);
            if self.looked.elapsed() >= LOOKING {
                self.look_at_rights()?;
            }
        }
    }

    fn still_wanted(&self) -> Done<()> {
        match &self.call {
            Some(call) if !self.agent.line.is_wanted(call) => Err(Stop::Unwanted),
            _ => Ok(()),
        }
    }

    fn obey(&mut self, Order { tab, tool }: Order) -> Done {
        self.look_at_rights()?;
        let is_real = self.seat.desk.is_none();
        if is_real && tab.is_some_and(|tab| tab.is_clean) {
            return Err(LOST_ASIDE.into());
        }
        if self.agent.is_afar {
            let counts = |browser: &mut Browser, seat: Seat| {
                browser.guests.remote.as_mut().is_some_and(|remote| remote.counts(seat.session))
            };
            if !self.ask(counts)? {
                return Err(TOO_MANY_CALLS.into());
            }
        }
        if self.agent.is_command && self.seat.desk.is_none() {
            return Err(ONLY_CLEAN.into());
        }
        if is_real && !self.agent.has_tabs(self.rights) {
            return Err(NO_TABS.into());
        }
        if tool.acts() && !self.rights.acts {
            return Err(ONLY_READS.into());
        }
        self.come_in()?;
        self.go_to_tab(tab.unwrap_or(self.tab));
        let step = self.step(&tool)?;
        let rights = self.rights;
        // Its own tab must not take the place of the page that this is about.
        let shows = !matches!(tool, Tool::ReadOpenPage {});
        let begins =
            move |browser: &mut Browser, seat| browser.agent_begins(seat, tab, rights, step, shows);
        if self.ask(begins)?.is_err() {
            if !is_real {
                return Err(LOST_ASIDE.into());
            }
            return Err(format!(
                "{} is not open for you. The person may have closed it, or went on there \
                 themselves. Use open_page, or read_open_page for the page that they have open.",
                self.tab
            )
            .into());
        }
        if let Tool::OpenPage { address, .. } = tool {
            return self.open(&address, tab.is_none());
        }
        match tool {
            Tool::ReadPages(wanted) => return self.read_pages(wanted),
            Tool::CollectRows(ref wanted) if wanted.address.is_some() => {
                return self.collect_aside(wanted);
            }
            _ => {}
        }
        if let Tool::ReadOpenPage {} = tool {
            return self.read_open_page();
        }
        if let Tool::CloseTab {} = tool {
            let closes = self.ask(|browser, seat| browser.agent_closes(seat))?;
            self.tabs.remove(&self.tab);
            self.agent.desks().pages.remove(&self.tab);
            let what = if closes { "is closed" } else { "belongs to the person again" };
            return Ok(Answer { text: format!("{} {what}.", self.tab), ..Answer::default() });
        }
        if let Tool::AnswerMessage { accept, text } = tool {
            if !self.ask_there(move |browser, seat| browser.agent_answers(seat, accept, text))? {
                return Err("There is no message box.".into());
            }
            self.acts(REACTING);
            self.settle(QUIET)?;
            return self.changes();
        }
        if self.state()?.has_message {
            return Err(Stop::Look);
        }
        if tool.needs_sight() {
            self.come_in_sight()?;
        }
        match tool {
            Tool::ReadPage { from_line, link_addresses } => {
                self.settle(QUIET)?;
                let from = from_line.unwrap_or(1);
                let outline = self.read(false)?;
                let outline = if link_addresses { self.outline(true)? } else { outline };
                let (text, note) = outline.portion(from);
                note.map(|note| self.note(note)).transpose()?;
                self.describe(Some(&text))
            }
            Tool::FindInPage { text, from_line } => {
                if text.trim().is_empty() {
                    return Err("There is nothing to look for.".into());
                }
                let (found, note) = self.read(false)?.find(&text, from_line.unwrap_or(1));
                self.note(note)?;
                self.describe(Some(&found))
            }
            Tool::Click(_)
            | Tool::TypeText { .. }
            | Tool::ChooseOption { .. }
            | Tool::PressKey { .. }
            | Tool::Scroll(_) => {
                self.act(tool)?;
                self.settle(QUIET)?;
                self.changes()
            }
            Tool::DoSteps { steps } => self.do_steps(steps.0),
            Tool::CollectRows(wanted) => self.collect_here(&wanted),
            Tool::RunScript(wanted) => self.run_script(wanted),
            Tool::PageLog(wanted) => self.page_log(wanted),
            Tool::GoTo { place } => self.go_to(place),
            Tool::WaitFor { text, seconds } => {
                let is_there = self.wait(text.as_deref(), seconds, MOST_WAITING)?;
                let mut answer = self.changes()?;
                answer.failed |= !is_there;
                Ok(answer)
            }
            Tool::TakeScreenshot(wanted) => self.take_screenshot(wanted),
            Tool::RecordPage(wanted) => self.record_page(wanted),
            Tool::OpenPage { .. }
            | Tool::ReadPages(_)
            | Tool::ReadOpenPage {}
            | Tool::CloseTab {}
            | Tool::AnswerMessage { .. } => unreachable!("these come first"),
        }
    }

    /// Does one thing in the page. Returns whether it went as the agent wanted, because it may count
    /// on that in the next step. What came of it shows only after a moment.
    fn act(&mut self, tool: Tool) -> Done<bool> {
        self.typed = None;
        let began = Instant::now();
        // Pages that load more at the end do that as soon as someone scrolls there.
        let patience = if matches!(tool, Tool::Scroll(_)) { REACTING / 2 } else { REACTING };
        let went_well = match tool {
            Tool::Click(wanted) => {
                self.click(wanted)?;
                true
            }
            Tool::TypeText { reference, text, submit, append } => {
                self.typed = (!submit).then_some(reference);
                self.type_text(reference, text, submit, append)?
            }
            Tool::ChooseOption { reference: Reference(number), options } => {
                let later = self.page(move |page| page.choose(number, &options))?;
                let reply = self.wait_for(&later, ANSWERING)?;
                if reply.what != "ok" {
                    return Err(refusal(number, &reply.what, &reply.text).into());
                }
                true
            }
            Tool::PressKey { key } => {
                if !self.hands(None, move |page| page.press(&key))? {
                    return Err("There is no such key. Names look like Enter, ArrowDown, a or \
                                Control+a."
                        .into());
                }
                true
            }
            Tool::Scroll(scroll) => {
                self.scroll(scroll)?;
                true
            }
            _ => return Err("This is not something to do in a page.".into()),
        };
        self.acts(patience);
        // The page may have asked its website for something before the browser said that it clicked.
        self.began = began;
        Ok(went_well)
    }

    /// Does several things one after the other, and stops at the first one that doesn't work. The
    /// agent gets one answer at the end.
    fn do_steps(&mut self, steps: Vec<Step>) -> Done {
        let end = Instant::now() + STEPPING;
        let State { tab, visits, .. } = self.state()?;
        let count = steps.len();
        for (index, Step { name, tool }) in steps.into_iter().enumerate() {
            if index > 0 {
                let words = self.step(&tool)?;
                self.ask(move |browser, seat| browser.agent_continues(seat.session, words))?;
            }
            let why = match self.next_step(tool, (tab, visits), end) {
                Ok(true) => continue,
                Ok(false) => " didn't go as you wanted.".to_owned(),
                Err(Stop::Look) => " has to wait. Look at the page first.".to_owned(),
                Err(Stop::Because(reason)) => format!(" didn't work. {reason}"),
                Err(Stop::Unwanted) => return Err(Stop::Unwanted),
            };
            let steps = |first: usize, last: usize, are: &str| match last.checked_sub(first) {
                None => String::new(),
                Some(0) => format!("\nStep {first} {}.", are.replace("were", "was")),
                Some(_) => format!("\nSteps {first} to {last} {are}."),
            };
            let number = index + 1;
            let done = steps(1, index, "were done");
            let left = steps(number + 1, count, "were not done");
            let mut answer = self.what_is_there()?;
            let text = [answer.text, format!("Step {number} of {count} ({name}){why}{done}{left}")];
            answer.text = text.join("\n").trim_start().to_owned();
            answer.failed = true;
            return Ok(answer);
        }
        self.settle(QUIET)?;
        self.changes()
    }

    /// Does one of several steps. `place` is the tab and the visit that the agent means.
    fn next_step(&mut self, step: Tool, place: (TabId, usize), end: Instant) -> Done<bool> {
        let state = self.state()?;
        if state.has_message || state.has_crashed || state.has_failed {
            return Err(Stop::Look);
        }
        if step.acts() && !self.rights.acts {
            return Err(ONLY_READS.into());
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("The steps before it took too long.".into());
        }
        // The agent can't know yet what a key or a click does there.
        let is_harmless = matches!(step, Tool::WaitFor { .. } | Tool::Scroll(_));
        if (state.tab, state.visits) != place && !is_harmless {
            return Err("Another page is open now. Read that before you go on.".into());
        }
        if step.needs_sight() {
            self.come_in_sight()?;
        }
        let quiet = match step {
            Tool::WaitFor { text, seconds } => return self.wait(text.as_deref(), seconds, left),
            Tool::Click(_) | Tool::PressKey { .. } | Tool::TypeText { submit: true, .. } => QUIET,
            _ => BRIEF,
        };
        let went_well = self.act(step)?;
        self.settle(quiet)?;
        Ok(went_well)
    }

    /// What changed in the page, if there is still one that can tell.
    fn what_is_there(&mut self) -> Done {
        if self.known().is_stuck {
            return Ok(Answer::default());
        }
        match self.settle(QUIET).and_then(|()| self.changes()) {
            Err(Stop::Look) => self.describe(None),
            Err(Stop::Because(_)) => Ok(Answer::default()),
            result => result,
        }
    }

    /// What the person reads while the agent does this.
    fn step(&mut self, tool: &Tool) -> Done<String> {
        if let Tool::DoSteps { steps } = tool {
            return steps.0.first().map_or(Ok(String::new()), |first| self.step(&first.tool));
        }
        if matches!(tool, Tool::ReadPages(_) | Tool::CollectRows(_)) {
            return Ok(tool.doing(None));
        }
        if let Tool::OpenPage { address, .. } = tool {
            let search = self.ask(|browser, _| browser.chosen_search())?;
            let url = parse_address(address, search).ok();
            let site = url.as_ref().and_then(Url::host_str);
            let site = site.map(|site| site.trim_start_matches("www."));
            // Otherwise, these are words to search for.
            return Ok(tool.doing(site.filter(|site| address.to_lowercase().contains(site))));
        }
        let seen = self.known().seen.as_ref();
        let name = tool.reference().zip(seen).and_then(|(thing, (_, page))| page.name_of(thing));
        Ok(tool.doing(name))
    }

    /// Waits until the person is done in another tab, so that the page can come to the front.
    fn come_in_sight(&mut self) -> Done<()> {
        let end = Instant::now() + PATIENCE;
        while !self.ask(|browser, seat| browser.agent_needs_sight(seat))? {
            if Instant::now() > end {
                return Err(BUSY.into());
            }
            self.go_on()?;
        }
        Ok(())
    }

    /// Asks the person whether the agent may use the website at this address, or without one, the one
    /// that is in its tab. Only an agent from afar has to ask for that, in a real tab.
    fn ask_for_site(&mut self, address: Option<&Url>) -> Done<()> {
        let start = Instant::now();
        loop {
            let address = address.cloned();
            let asks = move |browser: &mut Browser, seat| {
                browser.agent_asks_for_site(seat, address.as_ref())
            };
            match self.ask_there(asks)? {
                Pass::Open => return Ok(()),
                Pass::Refused(site) => {
                    return Err(format!(
                        "The person didn't let you use {site}. Don't try again unless they ask you \
                         to. In this tab, you can only go on with open_page and another address, or \
                         with close_tab."
                    )
                    .into());
                }
                // The question stays, so that they can still say yes.
                Pass::Asking if start.elapsed() > DECIDING => return Err(NOT_ALLOWED.into()),
                Pass::Asking => {}
            }
            self.still_wanted()?;
            thread::sleep(TICK * 6);
            if self.looked.elapsed() >= LOOKING {
                self.look_at_rights()?;
            }
        }
    }

    /// Opens an address. If the agent named no tab, one from afar gets a `new` one.
    fn open(&mut self, address: &str, new: bool) -> Done {
        let search = self.ask(|browser, _| browser.chosen_search())?;
        let url = parse_address(address, search).map_err(|error| error.to_string())?;
        if !self.rights.home && leads_home(&url) {
            return Err(self.agent.at_home().into());
        }
        self.ask_for_site(Some(&url))?;
        self.visit_in(&url, new)?;
        self.whole_page()
    }

    /// Opens an address in the tab that the agent has and waits until the page is there.
    fn visit(&mut self, url: &Url) -> Done<()> {
        self.visit_in(url, false)
    }

    fn visit_in(&mut self, url: &Url, new: bool) -> Done<()> {
        let is_stuck = std::mem::take(&mut self.known().is_stuck);
        let end = Instant::now() + PATIENCE;
        loop {
            let url = url.clone();
            let opens =
                move |browser: &mut Browser, seat| browser.agent_opens(seat, &url, is_stuck, new);
            match self.ask(opens)? {
                Opening::Done => break,
                Opening::Busy => {}
                Opening::TooMany if self.seat.desk.is_none() => return Err(TOO_MANY_TABS.into()),
                Opening::TooMany => {
                    return Err(format!(
                        "You have {MOST_PAGES} clean pages open, which is the most. Close one with \
                         close_tab, or open the address in one of them with tab."
                    )
                    .into());
                }
                Opening::Failed => return Err(LOST.into()),
            }
            if Instant::now() > end {
                return Err(BUSY.into());
            }
            self.still_wanted()?;
            thread::sleep(TICK * 6);
        }
        self.acts(REACTING);
        self.settle(QUIET)
    }

    fn read_open_page(&mut self) -> Done {
        let front = |browser: &mut Browser, _| browser.tabs.front().and_then(Tab::page_address);
        // Whether it leads home comes first, and nobody has to decide about that.
        if let Some(address) = self.ask(front)?.filter(|address| !leads_home(address)) {
            self.ask_for_site(Some(&address))?;
        }
        match self.ask(|browser, seat| browser.agent_takes_front(seat.session))? {
            Ok(()) => {}
            Err(NoPage::AtHome) => return Err(AT_HOME.into()),
            Err(NoPage::None) => {
                return Err(
                    "The person has no website in front, only a page of Hedgewren itself, \
                            such as the start page or the settings."
                        .into(),
                );
            }
        }
        self.settle(QUIET)?;
        self.whole_page()
    }

    fn go_to(&mut self, place: Move) -> Done {
        let moves = move |page: &Page| {
            let can_move = match place {
                Move::Back => page.can_go_back(),
                Move::Forward => page.can_go_forward(),
                Move::Reload => true,
            };
            match place {
                _ if !can_move => {}
                Move::Back => page.go_back(),
                Move::Forward => page.go_forward(),
                Move::Reload => page.reload(),
            }
            can_move
        };
        if !self.ask_there(move |browser, seat| browser.agent_moves(seat, moves))? {
            let end = if place == Move::Back { "first" } else { "last" };
            return Err(format!("This is the {end} page.").into());
        }
        self.acts(REACTING);
        // The page may come back without loading, so there may be no other sign of it.
        self.known().seen = None;
        self.rest_until_news(self.patient_until)?;
        self.settle(QUIET)?;
        self.whole_page()
    }

    fn scroll(&mut self, Scroll { direction, reference }: Scroll) -> Done<()> {
        let later = self.page(move |page| match (reference, direction) {
            (Some(Reference(number)), _) => page.scroll_to(number),
            (None, Direction::Down) => page.scroll_by_page("down"),
            (None, Direction::Up) => page.scroll_by_page("up"),
            (None, Direction::Top) => page.scroll_by_page("top"),
            (None, Direction::Bottom) => page.scroll_by_page("bottom"),
        })?;
        let reply = self.wait_for(&later, ANSWERING)?;
        if reply.what != "ok" {
            let number = reference.map_or(0, |reference| reference.0);
            return Err(refusal(number, &reply.what, "").into());
        }
        if let [now, most] = reply.numbers[..] {
            let place = if most < 1.0 { 100.0 } else { (now / most * 100.0).clamp(0.0, 100.0) };
            self.note(format!("Scrolled to {place:.0}% of the page."))?;
        }
        Ok(())
    }

    /// Waits for a text or for some seconds, but not longer than `most`. Returns whether the text
    /// came.
    fn wait(&mut self, text: Option<&str>, seconds: Option<f32>, most: Duration) -> Done<bool> {
        let seconds = seconds.filter(|seconds| seconds.is_finite()).unwrap_or(10.0);
        let wanted = Duration::from_secs_f32(seconds.clamp(0.0, MOST_WAITING.as_secs_f32()));
        let end = Instant::now() + wanted.min(most);
        let Some(text) = text else {
            self.rest_until(end)?;
            return Ok(true);
        };
        loop {
            if self.outline(false)?.contains(text) {
                return Ok(true);
            }
            let now = Instant::now();
            if now >= end {
                self.note("The text didn't appear.")?;
                return Ok(false);
            }
            // Reading a long page again and again would keep it from its own work.
            self.rest_until(end.min(now + DOUBT / 2))?;
            self.rest_until_news(end.min(now + REST))?;
        }
    }

    fn type_text(
        &mut self,
        Reference(number): Reference,
        text: String,
        submit: bool,
        appends: bool,
    ) -> Done<bool> {
        let wanted = text.clone();
        let later = self.hands(None, move |page| page.prepare_field(number, &wanted, appends))?;
        let reply = self.wait_for(&later, ANSWERING)?;
        let is_there = match reply.what.as_str() {
            "ready" => {
                if reply.text == "input" && text.contains('\n') {
                    return Err(
                        "This field has only one line. Leave out the line breaks, and use \
                                submit to press Enter."
                            .into(),
                    );
                }
                let count = text.len();
                self.hands(None, move |page| {
                    if text.is_empty() && !appends {
                        page.press("Delete");
                    }
                    page.write(&text);
                })?;
                self.check_field(number, count, submit)?
            }
            "done" => true,
            what => return Err(refusal(number, what, &reply.text).into()),
        };
        if submit && is_there {
            self.hands(None, |page| page.press("Enter"))?;
        } else if submit {
            // It would send something that the agent didn't write.
            self.note("So Enter was not pressed.")?;
        }
        Ok(is_there)
    }

    /// Waits until a field has the text of this length that was typed into it. Returns whether it
    /// does in the end. A text that `is_sent` next also has to be there a moment later, because a
    /// page can change it right after the last key.
    fn check_field(&mut self, number: u32, length: usize, is_sent: bool) -> Done<bool> {
        // The page reads the keys one after the other. But it could also change the field for ever.
        let start = Instant::now();
        let end = start + ANSWERING + Duration::from_millis(5) * length as u32;
        self.rest_until_done(start + REST)?;
        let (mut right, mut wrong) = (None, None);
        loop {
            let later = self.page(move |page| page.value(number))?;
            let state = self.wait_for(&later, ANSWERING)?.what;
            let now = Instant::now();
            match state.as_str() {
                "ok" => {
                    wrong = None;
                    if !is_sent || now - *right.get_or_insert(now) >= STAYING {
                        return Ok(true);
                    }
                }
                "changing" if now < end => (right, wrong) = (None, Some(now)),
                "different" if now < end && now - *wrong.get_or_insert(now) < DOUBT => right = None,
                "gone" => {
                    self.note("The field is gone now.")?;
                    return Ok(false);
                }
                _ => {
                    self.note("The field took the text differently. Look at it again.")?;
                    return Ok(false);
                }
            }
            if !self.go_on()?.is_done() {
                // There are still keys that the page hasn't read.
                wrong = None;
            }
        }
    }

    fn let_go(&self) -> Done<()> {
        self.ask(|browser, seat| browser.agent_lets_go(seat))
    }

    /// Notes that something happened to the page just now, which can show within `patience`.
    fn acts(&mut self, patience: Duration) {
        self.acted = Instant::now();
        self.began = self.acted;
        self.patient_until = self.acted + patience;
        // If the agent was stopped, the next step finds out.
        let _ = self.ask(|browser, seat| browser.agent_used(seat));
    }

    /// How the page is right now.
    fn state(&mut self) -> Done<State> {
        if self.looked.elapsed() >= LOOKING {
            self.look_at_rights()?;
        }
        self.still_wanted()?;
        let state = self.ask_there(|browser, seat| browser.agent_state(seat))?;
        self.go_to_tab(state.tab);
        // As long as the next page is on its way, there is still the one before.
        if state.is_closed && !state.is_loading {
            self.ask_for_site(None)?;
        }
        self.film_on(&state)?;
        Ok(state)
    }

    /// Lets the page go on for a moment, and returns how it is then.
    fn go_on(&mut self) -> Done<State> {
        thread::sleep(TICK);
        self.state()
    }

    fn rest_until(&mut self, end: Instant) -> Done<()> {
        while Instant::now() < end {
            self.go_on()?;
        }
        Ok(())
    }

    /// Waits until the page does or shows something new, but not longer than until `end`. Returns
    /// whether it did.
    fn rest_until_news(&mut self, end: Instant) -> Done<bool> {
        let start = Instant::now();
        while Instant::now() < end {
            let state = self.go_on()?;
            if state.is_loading || state.has_message || state.active() > start {
                return Ok(true);
            }
            if state.drew_after(start) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Waits until the page took in every click and key, but not longer than until `end`.
    fn rest_until_done(&mut self, end: Instant) -> Done<()> {
        while !self.state()?.is_done() && Instant::now() < end {
            thread::sleep(TICK / 4);
        }
        Ok(())
    }

    /// Waits until the page is there and has nothing left to do, as far as one can tell: it is done
    /// with every click and key, has the answers to its requests, and did nothing new for as long as
    /// `quiet`. Its scripts can still have work that nobody sees from outside. So the page also has
    /// to answer twice after the last thing that happened, because it does so after all work that
    /// was there before.
    fn settle(&mut self, quiet: Duration) -> Done<()> {
        self.let_go()?;
        let start = Instant::now();
        let mut loaded = None;
        let mut call: Option<(Later<()>, Instant)> = None;
        // When the page was called for each answer that counts.
        let mut answers = Vec::new();
        loop {
            match call.take() {
                Some((later, since)) => match later.wait(TICK) {
                    Some(Ok(())) => answers.push(since),
                    Some(Err(NoAnswer)) => thread::sleep(TICK),
                    None => call = Some((later, since)),
                },
                None => thread::sleep(TICK / 4),
            }
            let state = self.state()?;
            if state.has_message || state.has_crashed {
                return Ok(());
            }
            if state.is_loading {
                (loaded, call) = (None, None);
                answers.clear();
                if start.elapsed() > self.opening {
                    return self.note("The page is still loading. This is what is there so far.");
                }
                thread::sleep(TICK / 4);
                continue;
            }
            let loaded = loaded.get_or_insert_with(Instant::now).elapsed();
            let active = state.active().max(self.acted);
            let was_quiet = loaded < TICK && active.elapsed() > REST && !state.is_busy();
            if state.has_failed || was_quiet || loaded > RESTLESS {
                return Ok(());
            }
            answers.retain(|since| *since > active);
            let moves = !self.only_reads && loaded < MOVING && state.draws(quiet.min(STILL));
            if answers.len() < 2 {
                if call.is_none() {
                    call = Some((self.page(Page::call)?, Instant::now()));
                }
            } else if active.elapsed() >= quiet && !moves && !state.is_busy() {
                return Ok(());
            }
        }
    }

    fn wait_for<T: 'static>(&mut self, later: &Later<T>, most: Duration) -> Done<T> {
        let mut end = Instant::now() + most;
        let mut has_stopped = false;
        loop {
            if Instant::now() >= end {
                if std::mem::replace(&mut has_stopped, true) {
                    break;
                }
                // The script of an agent may keep the page busy, for example in a timer.
                self.page(Page::stop_script)?;
                end = Instant::now() + REST;
            }
            match later.wait(TICK) {
                Some(Ok(answer)) => {
                    self.known().is_stuck = false;
                    return Ok(answer);
                }
                Some(Err(NoAnswer)) => {
                    return Err("The page changed just now. Read it again.".into());
                }
                None => {}
            }
            let state = self.state()?;
            if state.has_message || state.has_crashed {
                return Err(Stop::Look);
            }
        }
        self.known().is_stuck = true;
        Err("The page doesn't answer. It may be busy or stuck. Wait for it, or use open_page."
            .into())
    }

    fn outline(&mut self, with_addresses: bool) -> Done<Outline> {
        if self.state()?.has_failed {
            return Err(Stop::Look);
        }
        let next = self.agent.next.load(Ordering::Relaxed);
        let later = self.page(move |page| page.read(next, with_addresses))?;
        let reading = self.wait_for(&later, ANSWERING)?;
        self.agent.next.fetch_max(reading.next, Ordering::Relaxed);
        Ok(Outline::new(&reading.text))
    }

    /// Reads the page and remembers it as what the agent has seen.
    fn read(&mut self, with_addresses: bool) -> Done<Outline> {
        let outline = self.outline(with_addresses)?;
        let visits = self.state()?.visits;
        self.known().seen = Some((visits, outline.clone()));
        Ok(outline)
    }

    fn whole_page(&mut self) -> Done {
        let outline = self.read(false)?;
        let (text, note) = outline.portion(1);
        note.map(|note| self.note(note)).transpose()?;
        let known = self.known();
        known.title.clear();
        known.place.clear();
        self.describe(Some(&text))
    }

    /// Tells the agent what is different from what it saw last. If there is nothing new, the page
    /// gets a moment longer.
    fn changes(&mut self) -> Done {
        let end = self.patient_until;
        let mut before = None;
        let (text, note) = loop {
            let state = self.state()?;
            if state.has_message || state.has_crashed {
                return Err(Stop::Look);
            }
            before = before.or_else(|| self.known().seen.take());
            let Some((_, before)) = before.as_ref().filter(|(visit, _)| *visit == state.visits)
            else {
                return self.whole_page();
            };
            let (text, note) = self.read(false)?.news(before);
            // What the agent typed is no news.
            let own = self.typed.map(|Reference(number)| format!("[e{number} "));
            let is_own = |line: &str| own.as_ref().is_some_and(|own| line.contains(own));
            let is_new = !text.lines().all(is_own) || text.is_empty() && note.is_some();
            if is_new || Instant::now() >= end {
                break (text, note);
            }
            if self.rest_until_news(end)? {
                self.settle(QUIET)?;
            }
        };
        // If the next page came just now, this is the text of the one before.
        let state = self.state()?;
        if before.is_none_or(|(visit, _)| visit != state.visits) {
            self.settle(QUIET)?;
            return self.whole_page();
        }
        self.note(if text.is_empty() && note.is_none() {
            "The text of the page is the same as before."
        } else {
            "Only the new lines are shown."
        })?;
        note.map(|note| self.note(note)).transpose()?;
        if state.asked_after(self.began) {
            self.note(WAITS)?;
        }
        self.describe(Some(&text))
    }

    /// Words an answer. Everything that a website decides goes between the marks.
    fn describe(&mut self, text: Option<&str>) -> Done {
        let look = self.ask_there(|browser, seat| browser.agent_looks(seat))?;
        let Look { tab, address, title, has_crashed, failure, message, files, mut notes } = look;
        self.go_to_tab(tab);
        let known = self.known();
        let mut inside = Vec::new();
        // A website chooses its address too, so it could hide words for the agent in there.
        let place = failure.as_ref().map(|(address, _)| address).or(address.as_ref()).map(shown);
        if let Some(place) = place.filter(|place| failure.is_some() || *place != known.place) {
            inside.push(format!("Address: {place}"));
            known.place = place;
        }
        let title = shorten(&title);
        if failure.is_none() && text.is_some() && known.title != title {
            inside.push(format!("Title: {title}"));
            known.title = title;
        }
        let failed = failure.is_some() || has_crashed;
        if let Some((address, why)) = &failure {
            notes.push(self.agent.explain(address, *why));
        } else if has_crashed {
            notes.push("The page crashed. Use go_to with reload to try again.".to_owned());
        }
        if let Some((kind, message)) = message {
            notes.push(format!("The page shows a {kind} and waits. Use answer_message."));
            inside.push(format!("[{kind}: {}]", clean(&message)));
        }
        if !files.is_empty() {
            let note = match tab.is_clean {
                true if self.agent.is_afar => FILE_FROM_AFAR,
                true => FILE_ASIDE,
                false => FILE,
            };
            notes.push(note.to_owned());
            inside.extend(files.iter().map(|name| format!("[file: {}]", clean(name))));
        }
        inside.extend(text.filter(|text| !text.is_empty()).map(str::to_owned));

        let mut parts = vec![format!("Tab: {tab}")];
        if !inside.is_empty() {
            parts.push(page_block(&inside.join("\n")));
        }
        parts.extend(notes);
        Ok(Answer { text: parts.join("\n"), failed, ..Answer::default() })
    }
}

const AT_HOME: &str = "This address belongs to the person's own computer or network, which stays \
                       closed to agents. The person can change that in the settings of Hedgewren, \
                       under Agent.";
const AT_HOME_FROM_AFAR: &str = "This address belongs to the person's own computer or network, which \
                                 agents from afar can't open.";
const TURNED_OFF: &str = "The person turned agents off in the settings of Hedgewren, under Agent. \
                          Don't try again unless they ask you to.";
const STOPPED: &str = "The person stopped you. The page stays open for them. Tell them how far you \
                       got, and don't go on unless they ask you to.";
const STOPPED_ASIDE: &str = "The person stopped you, and your clean pages are closed. Tell them how \
                             far you got, and don't go on unless they ask you to.";
const REFUSED: &str = "The person didn't let you use the browser. Don't try again unless they ask \
                       you to.";
const UNDECIDED: &str = "Hedgewren asked the person whether you may use it, and they haven't \
                         answered yet. Ask them to press Allow at the bottom of the window of \
                         Hedgewren and to tell you when they did. Then try again.";
const ONLY_READS: &str = "The person lets agents only read pages, not click, type or answer. They can \
                          change that in the settings of Hedgewren, under Agent.";
const LOST: &str = "This tab is not open for you any more. The person may have closed it, or went on \
                    there themselves. Ask them before you go on.";
const LOST_ASIDE: &str = "This clean page is not open any more. Clean pages close when you are done \
                          with them, and after ten minutes in which you didn't use them. Open a new \
                          one.";
const BUSY: &str = "The person is using Hedgewren for something else at the moment, and this only \
                    works with your page in front. Try again later, or ask them to go to your tab.";
const ELSEWHERE: &str = "The person went to another tab, so this didn't happen. Look at your page \
                         again before you go on.";
const WAITS: &str = "The page asked its website for something and has no answer yet. Use wait_for if \
                     you miss something.";
const FILE: &str = "The website sent a file. Hedgewren asks the person whether to save it.";
const FILE_ASIDE: &str = "The website sent a file, but clean pages save none. If the person wants it, \
                          open its address in their tab.";
const FILE_FROM_AFAR: &str = "The website sent a file, but clean pages save none.";
const TOO_MANY_CALLS: &str = "This was too much for one day. Hedgewren goes on for you tomorrow.";

const ONLY_CLEAN: &str = "Commands only work in clean pages, and not in the tabs of the person.";
const NO_TABS: &str = "The person only gives you clean pages, where nobody is signed in. open_page opens \
                       one. The person can choose real tabs for you in the settings of Hedgewren, \
                       under Agent.";
const NOT_ALLOWED: &str = "Hedgewren asks the person whether you may use this website, and they haven't \
                           answered yet. Ask them to press Always or This time at the bottom of the \
                           window of Hedgewren and to tell you when they did. Then try again.";
const TOO_MANY_TABS: &str = "You have as many tabs open as you can have. Close one with close_tab, or \
                             open the address in one of them with tab.";
const PRESS_ALLOW: &str = "Waiting for someone to press Allow in the window of Hedgewren";

/// The same for a person or a script at a terminal, if it is meant for an agent.
fn for_command(text: String) -> String {
    let other = match text.as_str() {
        UNDECIDED => {
            "Nobody pressed Allow in the window of Hedgewren. Try again, and press it there."
        }
        REFUSED | STOPPED | STOPPED_ASIDE => {
            "Someone said no to commands in the window of Hedgewren, or stopped this one. Hedgewren \
             asks again after a minute."
        }
        TURNED_OFF => {
            "Agents and commands are turned off in the settings of Hedgewren, under Agent."
        }
        _ => return text,
    };
    other.to_owned()
}

/// A text of a website without hidden letters, and not endless.
fn clean(text: &str) -> String {
    Outline::new(text).portion(1).0
}

/// A title, but not a whole book.
fn shorten(title: &str) -> String {
    clean(&title.chars().take(MOST_TITLE).collect::<String>())
}

/// An address, but not a whole picture or page inside one.
fn shown(address: &Url) -> String {
    const MOST: usize = 500;
    let address = address.as_str();
    // Addresses have only ASCII letters.
    if address.len() > MOST { format!("{}...", &address[..MOST]) } else { address.to_owned() }
}

fn explain(address: &Url, why: Failure) -> String {
    let what = match why {
        Failure::Certificate => {
            "The site can't prove who it is, so Hedgewren doesn't open it. There is no way around \
             this."
        }
        Failure::Circles => "The site keeps sending the browser from one address to the next.",
        Failure::NoAnswer => {
            "The site didn't answer. The address may be wrong, the site may be down, or it may not \
             encrypt its connections, which Hedgewren insists on."
        }
        Failure::Blocked if leads_home(address) => AT_HOME,
        Failure::Harmful => {
            "This website is known to cheat people or to spread harmful programs, so it stays closed."
        }
        Failure::Blocked => "This page is on the lists of ads and trackers, so it stays closed.",
        Failure::Escape => {
            "A page in which an agent ran a script can only go to websites that it already used. If \
             you need this one, use open_page with its address."
        }
    };
    format!("This address didn't open. {what}")
}

/// Why something with an element didn't work.
fn refusal(number: u32, what: &str, text: &str) -> String {
    let explained = match what {
        "gone" => format!(
            "e{number} is not in this page any more. Use read_page to get the current references."
        ),
        "disabled" => format!("e{number} can't be used at the moment."),
        "hidden" => format!("e{number} is hidden at the moment. Something may have to open first."),
        "out of sight" => format!("e{number} can't be scrolled into sight."),
        "covered" => format!("Something covers e{number}, so a click would hit that instead:"),
        "no field" => format!("e{number} doesn't take text. It is this:"),
        "no menu" => format!("e{number} is not a menu. Use click. It is this:"),
        "refused" => format!(
            "e{number} doesn't take this value. Dates look like 2026-12-31, times like 13:45, and \
             colours like #ff8800."
        ),
        "one only" => format!("e{number} takes exactly one option."),
        "no option" => format!("e{number} has no such option, or several similar ones. It has:"),
        _ => format!("e{number} didn't work."),
    };
    if text.is_empty() { explained } else { format!("{explained}\n{}", page_block(&clean(text))) }
}
