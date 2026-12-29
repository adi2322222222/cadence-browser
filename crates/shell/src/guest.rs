//! An AI agent as a guest in the window: which tab it uses, what it may do there, and what the
//! person sees of it.
//!
//! The program of the agent runs `bridge.rs`, which knocks at the door of this window. Then
//! `agent.rs` works for it on a thread of its own, and sends every step here, because only the
//! thread of the window can touch pages.
//!
//! The agent works in the person's own browser, so websites know it as the person. That is why it
//! has to ask before it starts, gets only the tab that is in front then, and why the person sees
//! every step and can stop it.
//!
//! An agent from afar gets tabs only if the person chose that in the settings. Then it opens tabs of
//! its own, and the person decides about each website that it uses there. Those tabs draw in a place of
//! their own, so the agent goes on behind the one that the person has in front.
//!
//! It can also open clean pages, which are signed in nowhere and in no tab. `aside.rs` keeps them.
//! An agent can work in several of them at once, so each has a seat of its own.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use hedgewren_agent::TabId;
use hedgewren_core::{Search, Url, site};
use hedgewren_engine::{
    Control, Failure, Form, Later, Page, PageEvent, Pulse, Script, SimpleDialog, Start, leads_home,
};
use hedgewren_sandbox::Door;
use winit::event_loop::EventLoopProxy;
use winit::window::UserAttentionType;

use crate::aside::CleanPage;
use crate::bridge::DOOR;
use crate::remote::Remote;
use crate::rights::Rights;
use crate::tab::Tab;
use crate::window::{Browser, Signal};
use crate::{agent, mode};

/// How many tabs an agent can have. Only its pages open more than one.
const MOST_TABS: usize = 10;
const MOST_NOTES: usize = 40;
const MOST_FILES: usize = 10;
/// How many of the last steps the window shows.
pub const MOST_STEPS: usize = 3;
/// The number of all commands in a terminal together, because a yes to one counts for the next ones
/// too. The agents of AI programs have numbers from 1 on.
pub const COMMANDS: u64 = 0;
/// The numbers of remote agents begin here.
pub const REMOTE: u64 = 1 << 32;

/// How long the window shows an agent after the last thing it did.
pub const SHOWN: Duration = Duration::from_secs(30);
/// The same for a command that has ended.
const SHOWN_BRIEFLY: Duration = Duration::from_secs(5);
/// How long after that another agent has to wait.
const TAKEN: Duration = Duration::from_secs(60);
/// How long its page goes on in a minimized window. A page may need some time for what the agent
/// started there.
const AWAKE: Duration = Duration::from_secs(5 * 60);
/// An agent that did nothing for this long loses its tab, and has to ask again. The program may stay
/// open for days, and the person uses the tab for something else by then.
const KEPT: Duration = Duration::from_secs(30 * 60);
/// How long after a no or a stop the agent can't even ask.
const QUIET: Duration = Duration::from_secs(60);
/// Someone who typed or clicked this short a time ago isn't done yet.
const TOUCH: Duration = Duration::from_secs(2);
/// How long to wait until a page took in a click or key. Some of them get lost on the way.
const HANDLING: Duration = Duration::from_millis(300);
/// How long to wait for the answer to the last request of a page.
const FETCHING: Duration = Duration::from_secs(1);
/// How long a tab that a page opened can take to go to its address. Until then it has an empty page,
/// which is loaded at once. Some pages only open an empty one and write into it.
const EMPTY: Duration = Duration::from_secs(1);

/// Something that the thread of an agent wants from the window.
type Job = Box<dyn FnOnce(&mut Browser) + Send>;

/// Asks the window for something from another thread.
#[derive(Clone)]
pub struct Handle {
    jobs: Sender<Job>,
    proxy: EventLoopProxy<Signal>,
}

impl Handle {
    /// Runs this in the window and returns what came of it, or nothing if the window is closed.
    pub fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Browser) -> T + Send + 'static,
    ) -> Option<T> {
        let (sender, answer) = sync_channel(1);
        let job = move |browser: &mut Browser| drop(sender.send(job(browser)));
        self.jobs.send(Box::new(job)).ok()?;
        self.proxy.send_event(Signal::Work).ok()?;
        answer.recv().ok()
    }
}

/// What the window knows about agents.
pub struct Guests {
    jobs: Receiver<Job>,
    /// Where the door of this window is, and the file that says so.
    door: Option<(String, PathBuf)>,
    /// The agents that the person let in, by their number, and when that was. For one that had to make
    /// way for another agent, it is when it did something last.
    allowed: HashMap<u64, Instant>,
    /// The ones that the person refused or stopped, and when.
    refused: HashMap<u64, Instant>,
    question: Option<Question>,
    /// The agent that uses the browser, or did last.
    guest: Option<Guest>,
    /// When the person last pressed something in the window.
    touched: Option<Instant>,
    /// Agents that work somewhere else. A window without a door has none either.
    pub remote: Option<Remote>,
}

/// An agent that wants something for which the person has to say yes.
pub struct Question {
    session: u64,
    pub program: String,
    pub wish: Wish,
    pub since: Instant,
}

pub enum Wish {
    /// To start.
    Start,
    /// To come back from somewhere else at any time while remote agents are on.
    Pair,
    /// To run this script, and others on the same website.
    Script { site: String, code: String },
    /// To use this website in a real tab, from afar.
    Site(String),
}

/// One of the places in which an agent does one thing after the other. What it does in two of them
/// happens at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// The number of the agent.
    pub session: u64,
    /// The number of a clean page with everything that it opened, or none for the person's tabs.
    pub desk: Option<u32>,
}

impl Seat {
    /// Whether the agent works from afar in a real tab.
    fn is_afar_in_tab(self) -> bool {
        self.session >= REMOTE && self.desk.is_none()
    }
}

pub struct Guest {
    session: u64,
    pub program: String,
    /// What it did last, the newest at the end.
    pub steps: VecDeque<String>,
    /// Whether it may open this computer and the home network.
    pub opens_home: bool,
    /// What it does in the person's tabs.
    pub main: Desk,
    /// What it does in clean pages.
    pub clean: HashMap<u32, Desk>,
    /// The websites on which the person let it run scripts in their tabs.
    script_sites: HashSet<String>,
    /// The ones where they didn't, and when.
    refused_sites: HashMap<String, Instant>,
    /// Whether it gets real tabs, and not only clean pages.
    has_tabs: bool,
    /// Whether the person decides about each website that it uses in a real tab, if it is from afar.
    asks_sites: bool,
    /// The websites that they allowed until it is done.
    sites: HashSet<String>,
    /// The ones that they didn't allow, and when.
    closed_sites: HashMap<String, Instant>,
    /// Whether this was a command in a terminal that has ended.
    pub is_over: bool,
}

/// What an agent does in one place.
pub struct Desk {
    /// The tab that its last call was about.
    pub tab: Option<TabId>,
    pub is_at_work: bool,
    /// Whether it can go on only once its tab is in front.
    pub needs_front: bool,
    /// Whether it points or types right now, so that nobody else should.
    has_hands: bool,
    /// When it last began or ended something.
    pub used: Instant,
}

impl Question {
    pub fn is_from_command(&self) -> bool {
        self.session == COMMANDS
    }
}

impl Desk {
    fn new() -> Self {
        Self {
            tab: None,
            is_at_work: false,
            needs_front: false,
            has_hands: false,
            used: Instant::now(),
        }
    }
}

impl Guest {
    fn new(session: u64, program: &str) -> Self {
        Self {
            session,
            program: program.to_owned(),
            steps: VecDeque::new(),
            opens_home: false,
            main: Desk::new(),
            clean: HashMap::new(),
            script_sites: HashSet::new(),
            refused_sites: HashMap::new(),
            has_tabs: false,
            asks_sites: true,
            sites: HashSet::new(),
            closed_sites: HashMap::new(),
            is_over: false,
        }
    }

    fn desks(&self) -> impl Iterator<Item = &Desk> {
        self.clean.values().chain([&self.main])
    }

    pub fn is_at_work(&self) -> bool {
        self.desks().any(|desk| desk.is_at_work)
    }

    /// When it last began or ended something.
    fn used(&self) -> Instant {
        self.desks().map(|desk| desk.used).fold(self.main.used, Instant::max)
    }

    /// Whether it does everything in clean pages at the moment.
    pub fn is_aside(&self) -> bool {
        let last = self.clean.values().map(|desk| (desk.is_at_work, desk.used)).max();
        last.is_some_and(|last| last > (self.main.is_at_work, self.main.used))
    }
}

/// What the window shows of all this.
#[derive(Default)]
pub struct Sight<'a> {
    pub question: Option<&'a Question>,
    pub guest: Option<&'a Guest>,
    /// The same agent, also if it has been quiet for so long that there is no card.
    pub owner: Option<&'a Guest>,
    /// Its clean pages.
    pub pages: Vec<CleanPage<'a>>,
    /// The one that the person watches.
    pub watched: Option<TabId>,
    /// The menus and messages of that one. Whoever draws them puts back what is still open.
    pub controls: RefCell<Vec<Control>>,
    /// Whether its page is the one in front.
    pub is_here: bool,
    /// Where it pointed last, in pixels of the page.
    pub pointer: Option<(f32, f32)>,
}

impl Guest {
    fn shows(&mut self, step: String) {
        if self.steps.len() == MOST_STEPS {
            self.steps.pop_front();
        }
        self.steps.push_back(step);
    }

    /// Whether this is a command in a terminal.
    pub fn is_command(&self) -> bool {
        self.session == COMMANDS
    }

    /// Whether it works somewhere else.
    pub fn is_afar(&self) -> bool {
        self.session >= REMOTE
    }

    /// What it does now, and otherwise what it waits for and did last, in one line.
    pub fn status(&self) -> String {
        match (self.waits_for(), self.steps.back()) {
            (Some(wait), Some(step)) => format!("{wait}. Last: {step}"),
            (wait, step) => wait.or(step.cloned()).unwrap_or_default(),
        }
    }

    /// What has to happen before it goes on, if it doesn't do anything.
    pub fn waits_for(&self) -> Option<String> {
        if self.main.needs_front {
            Some("Waiting for you to go to its tab".to_owned())
        } else if self.is_at_work() {
            None
        } else if self.is_over {
            Some("Done".to_owned())
        } else {
            Some(format!("Waiting for {}", self.program))
        }
    }

    /// How much longer to show it.
    pub fn shown_for(&self) -> Option<Duration> {
        let time = if self.is_command() { SHOWN_BRIEFLY } else { SHOWN };
        if self.is_at_work() { Some(time) } else { time.checked_sub(self.used().elapsed()) }
    }
}

/// What an agent and its window know about a tab that the agent uses.
pub struct Held {
    pub id: TabId,
    pub seat: Seat,
    /// The tab whose page opened this one. Without it, the tab is one of the person's, or the agent
    /// opened it.
    pub opener: Option<TabId>,
    /// Whether the agent opened this tab in the window.
    pub is_own: bool,
    pub is_loading: bool,
    /// When a page opened this tab, until it goes to an address.
    empty_since: Option<Instant>,
    /// How often the tab began to load a page.
    visits: usize,
    /// When the page last did something that its text may depend on.
    pub active: Instant,
    /// Why there is no page, if the last one couldn't be loaded.
    pub failure: Option<(Url, Failure)>,
    /// The names of files that the website sent.
    files: Vec<String>,
    /// What else the agent should know.
    notes: Vec<String>,
    pub pointer: Option<(f32, f32)>,
    /// When the agent last pointed or typed here, and when the person did.
    pointed: Option<Instant>,
    person: Option<Instant>,
}

impl Held {
    pub fn new(seat: Seat, opener: Option<TabId>, tab: &Tab) -> Self {
        if let Some(page) = &tab.page {
            page.keep_logs(true);
        }
        Self {
            id: TabId::random(seat.desk.is_some()),
            seat,
            opener,
            is_own: false,
            is_loading: tab.page.as_ref().is_none_or(Page::is_loading),
            empty_since: opener.map(|_| Instant::now()),
            visits: 0,
            active: Instant::now(),
            failure: tab.failure().zip(tab.address()).map(|(why, address)| (address, why)),
            files: Vec::new(),
            notes: Vec::new(),
            pointer: None,
            pointed: None,
            person: None,
        }
    }

    /// The person clicks or types in the page.
    pub fn person_uses(&mut self) {
        self.person = Some(Instant::now());
        self.note("The person clicked or typed in this page too.");
    }

    /// When the person last did that.
    pub fn used_by_person(&self) -> Option<Instant> {
        self.person
    }

    /// Whether what the page does now comes from the person and not from the agent, as far as one can
    /// tell: they were the last one to click or type there. The agent may be waiting for just that.
    pub fn is_persons_turn(&self) -> bool {
        self.person.is_some_and(|person| self.pointed.is_none_or(|agent| person > agent))
    }

    /// The page goes to another address, or to another place in itself.
    pub fn goes_on(&mut self, is_loading: bool) {
        self.is_loading = is_loading;
        self.failure = None;
        self.pointer = None;
        self.active = Instant::now();
    }

    pub fn note(&mut self, note: impl Into<String>) {
        let note = note.into();
        // A page could do the same thing again and again while nobody looks.
        if self.notes.len() < MOST_NOTES && !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    pub fn take_in(&mut self, event: &PageEvent) {
        match event {
            PageEvent::Leaving(_) => {
                self.is_loading = true;
                self.empty_since = None;
                self.visits += 1;
                self.failure = None;
                self.pointer = None;
            }
            PageEvent::Loaded | PageEvent::Crashed(_) => self.is_loading = false,
            PageEvent::Failed { address, why } => {
                self.is_loading = false;
                self.failure = Some((address.clone(), *why));
            }
            PageEvent::File { download, in_tab } => {
                self.is_loading &= !in_tab;
                if self.files.len() < MOST_FILES {
                    self.files.push(download.name());
                }
            }
            PageEvent::Control(Control::SimpleDialog(_))
            | PageEvent::ControlGone(_)
            | PageEvent::Requested { blocked: None, .. }
            | PageEvent::Changed => {}
            _ => return,
        }
        self.active = Instant::now();
    }

    /// Whether this is something that only a person can use. The agent has its own ways for it.
    pub fn declines(&mut self, control: &Control) -> bool {
        match control {
            Control::SelectElement(_) => self.note("This is a menu. Use choose_option."),
            Control::ContextMenu(_) => self.note(
                "The page has no menu of its own there. The browser has one, but that is for the \
                 person.",
            ),
            Control::FilePicker(_) => self.note(
                "The page asked for a file. Hedgewren doesn't upload files for agents, so the \
                 person has to do this.",
            ),
            _ => return false,
        }
        true
    }
}

/// How a tab is at the moment.
#[derive(Clone, Copy, Debug)]
pub struct State {
    /// The tab that the agent uses now. Its page may have opened another one, or closed itself.
    pub tab: TabId,
    pub is_loading: bool,
    pub has_message: bool,
    pub has_crashed: bool,
    pub has_failed: bool,
    pub visits: usize,
    /// Whether the person has to say first that the agent may use this website.
    pub is_closed: bool,
    active: Instant,
    pulse: Pulse,
}

impl State {
    /// When the page last did something that its text may depend on, apart from drawing.
    pub fn active(&self) -> Instant {
        self.pulse.traffic.answered.map_or(self.active, |answered| answered.max(self.active))
    }

    /// Whether the page still works on a click or key, or waits for a website. Some websites
    /// answer only once there is news, so that doesn't count for ever.
    pub fn is_busy(&self) -> bool {
        let since =
            |start: Option<Instant>, most| start.is_some_and(|start| start.elapsed() < most);
        since(self.pulse.input, HANDLING) || since(self.pulse.traffic.waits_since, FETCHING)
    }

    /// Whether the page waits for a website, however long that takes.
    pub fn is_fetching(&self) -> bool {
        self.pulse.traffic.waits_since.is_some()
    }

    /// Whether the page asked a website for something after this moment and has no answer yet.
    pub fn asked_after(&self, moment: Instant) -> bool {
        self.pulse.traffic.waits_since.is_some_and(|since| since > moment)
    }

    /// Whether the page drew something new after this moment.
    pub fn drew_after(&self, moment: Instant) -> bool {
        self.pulse.drawn.is_some_and(|drawn| drawn > moment)
    }

    /// Whether the page drew something new within this time.
    pub fn draws(&self, within: Duration) -> bool {
        self.pulse.drawn.is_some_and(|drawn| drawn.elapsed() < within)
    }

    /// Whether the page is done with everything that an agent did there.
    pub fn is_done(&self) -> bool {
        self.pulse.input.is_none()
    }
}

/// What the agent gets to know about its tab, apart from the text of the page.
pub struct Look {
    pub tab: TabId,
    pub address: Option<Url>,
    pub title: String,
    pub has_crashed: bool,
    pub failure: Option<(Url, Failure)>,
    /// What kind of message box is open, and what it says.
    pub message: Option<(&'static str, String)>,
    pub files: Vec<String>,
    pub notes: Vec<String>,
}

/// What came of opening an address.
pub enum Opening {
    Done,
    /// The person is doing something in the tab at the moment.
    Busy,
    /// The agent has as many tabs or clean pages as it can have.
    TooMany,
    Failed,
}

/// Why an agent has no tab any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The person stopped the agent.
    Stopped,
    Closed,
    /// The person didn't say that it may use the website there.
    NotAllowed,
}

/// Whether an agent may use a website in a real tab.
pub enum Pass {
    Open,
    /// The person has to decide first.
    Asking,
    /// They said no.
    Refused(String),
}

/// What the person answers to a question of an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Also from now on, for a website.
    Always,
    No,
}

/// Whether an agent may run a script.
pub enum Permit {
    /// It is on its way.
    Runs(Script, Later<Start>),
    /// The person has to decide first.
    Asking,
    /// They said no for this website.
    Refused(String),
}

/// Whether an agent may start.
pub enum Entry {
    Open,
    /// The person has to decide first.
    Asking,
    Refused,
    /// The agent of this program is at work.
    Taken(String),
}

impl Guests {
    /// Opens the door of the window. Its socket is in `folder`, where it needs one. A window without
    /// a door is one that no agent can find.
    pub fn new(proxy: EventLoopProxy<Signal>, folder: Option<&std::path::Path>) -> Self {
        let (sender, jobs) = channel();
        let handle = Handle { jobs: sender, proxy };
        let remote = folder.map(|_| Remote::new(handle.clone()));
        let door = folder.map(|folder| {
            Door::open(folder).map(|mut door| {
                let place = door.place().to_owned();
                thread::spawn(move || {
                    for number in 1.. {
                        let handle = handle.clone();
                        match door.accept() {
                            Ok(connection) => {
                                thread::spawn(move || agent::serve(number, connection, handle));
                            }
                            Err(error) => {
                                eprintln!("hedgewren: agents can't get in any more: {error}");
                                return;
                            }
                        }
                    }
                });
                (place, mode::folder().join(DOOR))
            })
        });
        let door = door.and_then(|door| {
            door.inspect_err(|error| eprintln!("hedgewren: agents can't get in: {error}")).ok()
        });
        let guests = Self {
            jobs,
            door,
            allowed: HashMap::new(),
            refused: HashMap::new(),
            question: None,
            guest: None,
            touched: None,
            remote,
        };
        guests.show_door();
        guests
    }

    /// Writes down where the door is. If there are several windows, agents come to the one that the
    /// person used last.
    pub fn show_door(&self) {
        let Some((place, file)) = &self.door else { return };
        if fs::read_to_string(file).is_ok_and(|known| known == *place) {
            return;
        }
        let folder = file.parent().map_or(Ok(()), fs::create_dir_all);
        let result: io::Result<()> =
            folder.and_then(|()| hedgewren_vault::write(file, place.as_bytes()));
        if let Err(error) = result {
            eprintln!("hedgewren: agents can't find the door: {error}");
        }
    }

    /// Notes that the person uses the window.
    pub fn person_acted(&mut self) {
        self.touched = Some(Instant::now());
    }

    pub fn touched(&self) -> Option<Instant> {
        self.touched
    }

    /// The agent that uses the browser, if it did nothing for too long.
    fn idle(&self, now: Instant) -> Option<u64> {
        let is_idle = |guest: &&Guest| !guest.is_at_work() && now - guest.used() >= KEPT;
        self.guest.as_ref().filter(is_idle).map(|guest| guest.session)
    }

    /// Whether the person said yes to this agent, and it still counts.
    fn is_allowed(&self, session: u64, now: Instant) -> bool {
        self.guest.as_ref().is_some_and(|guest| guest.session == session)
            || self.allowed.get(&session).is_some_and(|&since| now - since < KEPT)
    }

    /// The agent of this program, if it is the one that uses the browser.
    pub fn guest(&mut self, session: u64) -> Option<&mut Guest> {
        self.guest.as_mut().filter(|guest| guest.session == session)
    }

    /// Where the agent does this, if it is the one that uses the browser.
    pub fn desk(&mut self, seat: Seat) -> Option<&mut Desk> {
        let guest = self.guest(seat.session)?;
        Some(match seat.desk {
            None => &mut guest.main,
            Some(desk) => guest.clean.entry(desk).or_insert_with(Desk::new),
        })
    }

    /// The tab in which something happens right now.
    pub fn works_in(&self) -> Option<TabId> {
        self.guest.as_ref().map(|guest| &guest.main).filter(|desk| desk.is_at_work)?.tab
    }

    /// What to show of the agent, unless it has been quiet for a while.
    pub fn shown(&self) -> Option<&Guest> {
        let guest = self.guest.as_ref().filter(|guest| guest.shown_for().is_some());
        guest.filter(|guest| {
            // The pages of a command are gone so soon that nobody would see what it did.
            guest.is_command() || guest.desks().any(|desk| desk.tab.is_some() || desk.is_at_work)
        })
    }

    /// The same with its clean pages. The tab in front may be the one that it uses.
    pub fn sight<'a>(
        &'a self,
        front: Option<&Tab>,
        pages: Vec<CleanPage<'a>>,
        watched: Option<TabId>,
    ) -> Sight<'a> {
        let guest = self.shown();
        let is_its = |held: &&Held| guest.is_some_and(|guest| guest.main.tab == Some(held.id));
        let front = front.filter(|_| watched.is_none());
        let held = front.and_then(|tab| tab.agent.as_ref()).filter(is_its);
        Sight {
            question: self.question.as_ref(),
            guest,
            owner: self.guest.as_ref(),
            pages,
            watched,
            controls: RefCell::default(),
            is_here: held.is_some(),
            pointer: held.and_then(|held| held.pointer),
        }
    }
}

impl Drop for Guests {
    fn drop(&mut self) {
        // Another window may have written there in the meantime.
        if let Some((place, file)) = &self.door
            && fs::read_to_string(file).is_ok_and(|known| known == *place)
        {
            let _ = fs::remove_file(file);
        }
    }
}

/// What an agent can do with the window. All of it runs on the thread of the window.
impl Browser {
    /// Does what the threads of agents asked for.
    pub fn serve_guests(&mut self) {
        // This comes first, because the next job may be from the one that has to ask again.
        if let Some(session) = self.guests.idle(Instant::now()) {
            self.forget(session);
        }
        while let Ok(job) = self.guests.jobs.try_recv() {
            job(self);
        }
    }

    /// Whether the person uses this window at the moment, so that nothing should move under their
    /// hands.
    fn is_person_here(&self) -> bool {
        self.is_visible && self.window.has_focus()
    }

    /// Whether the page in front has to go on although nobody can see the window.
    pub fn agent_needs_front(&self) -> bool {
        let Some(guest) = &self.guests.guest else { return false };
        let desk = &guest.main;
        (desk.is_at_work || desk.used.elapsed() < AWAKE)
            && desk.tab.is_some()
            && desk.tab == self.tabs.front().and_then(Tab::held_as)
    }

    /// Lets a tab that draws in a place of its own go on behind the one in front, as long as an agent
    /// uses it. The others rest there.
    pub fn rouse_behind(&mut self) {
        let front = self.tabs.front_index();
        let desk = self.guests.guest.as_ref().map(|guest| &guest.main);
        let desk = desk.filter(|desk| desk.is_at_work || desk.used.elapsed() < AWAKE);
        let used = desk.and_then(|desk| desk.tab);
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if index == front || !tab.draws_alone() {
                continue;
            }
            let is_awake = used.is_some() && tab.held_as() == used;
            if std::mem::replace(&mut tab.goes_on_behind, is_awake) != is_awake
                && let Some(page) = &tab.page
            {
                if is_awake { page.show() } else { page.hide() }
            }
        }
    }

    /// Whether the agent points or types in the page that the person sees, so that they have to wait
    /// for a moment.
    pub fn agent_has_hands(&self) -> bool {
        let Some(guest) = &self.guests.guest else { return false };
        if self.aside.watch.is_none() {
            return guest.main.has_hands && self.agent_needs_front();
        }
        let held = self.aside.watched().and_then(|tab| tab.agent.as_ref());
        held.is_some_and(|held| {
            let desk = held.seat.desk.and_then(|desk| guest.clean.get(&desk));
            desk.is_some_and(|desk| desk.has_hands && desk.tab == Some(held.id))
        })
    }

    /// Where the tab with this name is, if it belongs to the agent.
    fn place_of(&self, session: u64, id: Option<TabId>) -> Option<usize> {
        self.find_tab(|tab| {
            let is_its = |held: &Held| held.seat.session == session && Some(held.id) == id;
            tab.agent.as_ref().is_some_and(is_its)
        })
    }

    /// The tab or clean page that the agent uses now.
    fn agent_tab(&mut self, seat: Seat) -> Result<&mut Tab, Gone> {
        if self.guests.refused.contains_key(&seat.session) {
            return Err(Gone::Stopped);
        }
        if self.is_out_of_bounds(seat) {
            return Err(Gone::Closed);
        }
        let id = self.guests.desk(seat).and_then(|desk| desk.tab).ok_or(Gone::Closed)?;
        if seat.desk.is_some() {
            return self.aside.get_mut(seat, id).ok_or(Gone::Closed);
        }
        let place = self.place_of(seat.session, Some(id)).ok_or(Gone::Closed)?;
        self.tabs.get_mut(place).ok_or(Gone::Closed)
    }

    /// Whether this is a place where the agent has no business. `agent.rs` keeps it out of there, and
    /// this is for the case that it makes a mistake.
    fn is_out_of_bounds(&self, seat: Seat) -> bool {
        let guest = self.guests.guest.as_ref().filter(|guest| guest.session == seat.session);
        seat.is_afar_in_tab() && !guest.is_some_and(|guest| guest.has_tabs)
    }

    /// The same as [`Browser::agent_tab`] for everything that has to do with what is in the page.
    fn agent_page_tab(&mut self, seat: Seat) -> Result<&mut Tab, Gone> {
        let address = self.agent_tab(seat)?.page_address();
        if address.is_some_and(|address| self.closed_site(seat, &address).is_some()) {
            return Err(Gone::NotAllowed);
        }
        self.agent_tab(seat)
    }

    /// The website at this address, if the person has to say first that the agent may use it.
    fn closed_site(&self, seat: Seat, address: &Url) -> Option<String> {
        if !seat.is_afar_in_tab() {
            return None;
        }
        let place = site(address).unwrap_or(address.scheme());
        let guest = self.guests.guest.as_ref().filter(|guest| guest.session == seat.session);
        let is_open = guest.is_some_and(|guest| {
            !guest.asks_sites
                || guest.sites.contains(place)
                || self.memory.contents().agent_sites().iter().any(|other| other == place)
        });
        (!is_open).then(|| place.to_owned())
    }

    /// Asks the person whether the agent may use the website at this address, or without one, the one
    /// that is in its tab.
    pub fn agent_asks_for_site(&mut self, seat: Seat, address: Option<&Url>) -> Result<Pass, Gone> {
        let address = match address {
            Some(address) => Some(address.clone()),
            None => self.agent_tab(seat)?.page_address(),
        };
        let place = address.and_then(|address| self.closed_site(seat, &address));
        let Some(place) = place else {
            self.agent_asks_no_more(seat.session);
            return Ok(Pass::Open);
        };
        if self.guests.refused.contains_key(&seat.session) {
            return Err(Gone::Stopped);
        }
        let guest = self.guests.guest(seat.session).ok_or(Gone::Closed)?;
        if guest.closed_sites.get(&place).is_some_and(|since| since.elapsed() < QUIET) {
            return Ok(Pass::Refused(place));
        }
        let program = guest.program.clone();
        let is_asked = self.guests.question.as_ref().is_some_and(|question| {
            // Another agent comes first.
            question.session != seat.session
                || matches!(&question.wish, Wish::Site(site) if *site == place)
        });
        if !is_asked {
            self.ask_person(seat.session, program, Wish::Site(place));
        }
        Ok(Pass::Asking)
    }

    /// Takes in what the person lets this agent do.
    pub fn agent_may(&mut self, session: u64, rights: Rights) {
        let has_tabs = if session >= REMOTE { rights.tabs_afar } else { rights.tabs };
        let Some(guest) = self.guests.guest(session) else { return };
        guest.asks_sites = rights.asks_sites;
        if std::mem::replace(&mut guest.has_tabs, has_tabs) && !has_tabs {
            self.agent_leaves_tabs(session);
        }
        self.close_home_to(session, !rights.home || session >= REMOTE);
    }

    /// Lets an agent start, or asks the person first.
    pub fn let_in(&mut self, session: u64, program: &str, asks: bool) -> Entry {
        let guests = &mut self.guests;
        if let Some(other) = guests.guest.as_ref().filter(|guest| guest.session != session)
            // What a command wanted is done when it ends.
            && (other.is_at_work() || !other.is_command() && other.used().elapsed() < TAKEN)
        {
            return Entry::Taken(other.program.clone());
        }
        let refused = guests.refused.get(&session).copied();
        if refused.is_some_and(|since| since.elapsed() < QUIET) {
            return Entry::Refused;
        }
        if !guests.is_allowed(session, Instant::now()) {
            // Whoever stopped an agent wants to know when it starts again.
            if asks || refused.is_some() {
                return match &guests.question {
                    Some(question) if question.session == session => Entry::Asking,
                    Some(question) => Entry::Taken(question.program.clone()),
                    None => {
                        self.ask_person(session, program.to_owned(), Wish::Start);
                        Entry::Asking
                    }
                };
            }
            guests.allowed.insert(session, Instant::now());
        }
        guests.refused.remove(&session);
        if guests.guest(session).is_none() {
            if let Some(other) = guests.guest.take() {
                guests.allowed.insert(other.session, other.used());
                self.take_tabs(other.session);
            }
            self.guests.guest = Some(Guest::new(session, program));
        }
        Entry::Open
    }

    /// An agent opens an address. For remote agents, the settings say later which
    /// websites that were.
    pub fn agent_visits(&mut self, session: u64, address: &Url) {
        if let Some(remote) = self.guests.remote.as_mut().filter(|_| session >= REMOTE) {
            remote.visits(session, address);
        }
    }

    /// Shows a question on the card of the agent.
    pub fn ask_person(&mut self, session: u64, program: String, wish: Wish) {
        let since = Instant::now();
        self.guests.question = Some(Question { session, program, wish, since });
        self.window.request_user_attention(Some(UserAttentionType::Informational));
        self.request_redraw();
    }

    /// Runs a script in the page of the agent. In a tab of the person, they have to allow it first, for
    /// each website.
    pub fn agent_scripts(&mut self, seat: Seat, code: &str, form: Form) -> Result<Permit, Gone> {
        let tab = self.agent_page_tab(seat)?;
        let address = tab.page.as_ref().ok_or(Gone::Closed)?.address();
        let place = match &address {
            Some(address) => site(address).unwrap_or(address.scheme()).to_owned(),
            None => String::new(),
        };
        let guest = self.guests.guest(seat.session).ok_or(Gone::Closed)?;
        if seat.desk.is_some() || guest.script_sites.contains(&place) {
            let start = |page: &Page| page.run_script(code, form);
            let (script, later) = self.with_agent_page(seat, start)?;
            return Ok(Permit::Runs(script, later));
        }
        if guest.refused_sites.get(&place).is_some_and(|since| since.elapsed() < QUIET) {
            return Ok(Permit::Refused(place));
        }
        let program = guest.program.clone();
        let is_asked = self.guests.question.as_ref().is_some_and(|question| {
            let is_same = matches!(&question.wish, Wish::Script { site, code: shown }
                if *site == place && shown == code);
            // Another agent comes first.
            question.session != seat.session || is_same
        });
        if !is_asked {
            let wish = Wish::Script { site: place, code: code.to_owned() };
            self.ask_person(seat.session, program, wish);
        }
        Ok(Permit::Asking)
    }

    /// Takes back the question about a script or a website, because it doesn't matter any more.
    pub fn agent_asks_no_more(&mut self, session: u64) {
        let is_its = |question: &mut Question| {
            question.session == session
                && matches!(question.wish, Wish::Script { .. } | Wish::Site(_))
        };
        if self.guests.question.take_if(is_its).is_some() {
            self.request_redraw();
        }
    }

    /// Takes back the question whether a program may be paired.
    pub fn no_one_waits_to_pair(&mut self) {
        self.guests.question.take_if(|question| matches!(question.wish, Wish::Pair));
        self.request_redraw();
    }

    /// The person answers the question.
    pub fn answer_agent(&mut self, answer: Answer) {
        let Some(question) = self.guests.question.take() else { return };
        let allows = answer != Answer::No;
        if let Wish::Site(site) = question.wish {
            if answer == Answer::Always {
                self.memory.set_agent_site(&site, true);
            }
            let Some(guest) = self.guests.guest(question.session) else { return };
            if allows {
                guest.closed_sites.remove(&site);
                // If nobody can save it, it counts at least until the agent is done.
                guest.sites.insert(site);
                self.guests.touched = None;
            } else {
                guest.closed_sites.insert(site, Instant::now());
            }
            return;
        }
        if let Wish::Pair = question.wish {
            return self.decide_on_remote(allows);
        }
        if let Wish::Script { site, .. } = question.wish {
            let Some(guest) = self.guests.guest(question.session) else { return };
            if allows {
                guest.script_sites.insert(site);
                self.guests.touched = None;
            } else {
                guest.refused_sites.insert(site, Instant::now());
            }
            return;
        }
        self.guests.refused.remove(&question.session);
        if allows {
            self.guests.allowed.insert(question.session, Instant::now());
            // The click on the answer doesn't mean that the person uses the tab in front.
            self.guests.touched = None;
        } else {
            self.guests.refused.insert(question.session, Instant::now());
        }
    }

    /// The person stops the agent. Its tabs stay as they are, for the person, but its clean pages
    /// close, because nobody sees them.
    pub fn stop_agent(&mut self) {
        let Some(guest) = self.guests.guest.take() else { return };
        if guest.is_afar() {
            // Whoever stops it may not know who that is, so nobody comes back from there by themselves.
            self.turn_remote_off();
        }
        self.take_tabs(guest.session);
        self.guests.question.take_if(|question| question.session == guest.session);
        self.guests.allowed.remove(&guest.session);
        self.guests.refused.insert(guest.session, Instant::now());
    }

    /// Forgets an agent, for example because its program is closed.
    pub fn forget(&mut self, session: u64) {
        self.take_tabs(session);
        let guests = &mut self.guests;
        guests.allowed.remove(&session);
        guests.refused.remove(&session);
        guests.question.take_if(|question| question.session == session);
        guests.guest.take_if(|guest| guest.session == session);
        self.request_redraw();
    }

    /// A command in a terminal is done. If the person said yes to it, that goes on to count for the
    /// next ones, and so does a no.
    pub fn command_ends(&mut self) {
        self.take_tabs(COMMANDS);
        let guests = &mut self.guests;
        guests.question.take_if(|question| question.is_from_command());
        if let Some(guest) = guests.guest(COMMANDS) {
            guest.main.used = guest.used();
            guest.clean.clear();
            guest.is_over = true;
        }
        self.request_redraw();
    }

    /// Takes all tabs away from an agent, and closes its clean pages.
    pub fn take_tabs(&mut self, session: u64) {
        self.agent_leaves_tabs(session);
        self.close_aside(|held| held.seat.session == session);
    }

    /// Takes the tabs in the window away from an agent. They stay open for the person.
    fn agent_leaves_tabs(&mut self, session: u64) {
        self.agent_asks_no_more(session);
        let is_its = |held: &Held| held.seat.session == session;
        for tab in self.tabs.iter_mut().filter(|tab| tab.agent.as_ref().is_some_and(is_its)) {
            tab.take_back();
        }
        if let Some(guest) = self.guests.guest(session) {
            guest.main.tab = None;
        }
        self.request_redraw();
    }

    /// Goes to the tab that the agent uses.
    pub fn go_to_agent(&mut self) {
        let Some(guest) = &self.guests.guest else { return };
        if let Some(index) = self.place_of(guest.session, guest.main.tab) {
            self.select_tab(|tabs| tabs.select(index));
        }
    }

    pub fn chosen_search(&self) -> Search {
        self.memory.contents().search
    }

    /// An agent goes on with the next of several steps.
    pub fn agent_continues(&mut self, session: u64, step: String) {
        if let Some(guest) = self.guests.guest(session) {
            guest.shows(step);
            self.request_redraw();
        }
    }

    /// The agent is further with what it does. `step` takes the place of the last one.
    pub fn agent_goes_on(&mut self, session: u64, step: String) {
        if let Some(guest) = self.guests.guest(session) {
            guest.steps.pop_back();
            guest.shows(step);
            self.request_redraw();
        }
    }

    /// Whether the agent may go on with something that needs no page.
    pub fn agent_is_welcome(&mut self, session: u64) -> Result<(), Gone> {
        if self.guests.refused.contains_key(&session) {
            return Err(Gone::Stopped);
        }
        self.guests.guest(session).map(drop).ok_or(Gone::Closed)
    }

    /// An agent begins to do something. `tab` is the one it named, if it did, and `shows` says
    /// whether that has to come to the front.
    pub fn agent_begins(
        &mut self,
        seat: Seat,
        tab: Option<TabId>,
        rights: Rights,
        step: String,
        shows: bool,
    ) -> Result<(), Gone> {
        self.agent_may(seat.session, rights);
        if self.is_out_of_bounds(seat) {
            return Err(Gone::Closed);
        }
        let is_there = |id| match seat.desk {
            Some(_) => self.aside.has(seat, id),
            None => self.place_of(seat.session, Some(id)).is_some(),
        };
        if !tab.is_none_or(is_there) {
            return Err(Gone::Closed);
        }
        let desk = self.guests.desk(seat).ok_or(Gone::Closed)?;
        desk.is_at_work = true;
        desk.used = Instant::now();
        desk.tab = tab.or(desk.tab);
        if let Some(guest) = self.guests.guest(seat.session) {
            guest.is_over = false;
            guest.shows(step);
        }
        if shows {
            self.comes_in_sight(seat);
        }
        self.rouse();
        self.request_redraw();
        Ok(())
    }

    pub fn agent_ends(&mut self, seat: Seat) {
        if let Some(desk) = self.guests.desk(seat) {
            desk.is_at_work = false;
            desk.needs_front = false;
            desk.has_hands = false;
            desk.used = Instant::now();
        }
        if !self.agent_has_pages(seat)
            && let Some(guest) = self.guests.guest(seat.session)
            && let Some(desk) = seat.desk
        {
            guest.clean.remove(&desk);
        }
        self.rouse();
        self.request_redraw();
    }

    /// Whether there is still something for the agent to do in this place. That is always so in the
    /// person's tabs.
    pub fn agent_has_pages(&self, seat: Seat) -> bool {
        seat.desk.is_none() || self.aside.pages().any(|held| held.seat == seat)
    }

    /// Decides whether pages of this computer and the home network open for an agent. A tab that is
    /// there already is none of its business then, and a clean page closes.
    pub fn close_home_to(&mut self, session: u64, closes: bool) {
        if let Some(guest) = self.guests.guest(session) {
            guest.opens_home = !closes;
        }
        for tab in self.tabs.iter_mut() {
            if tab.agent.as_ref().is_none_or(|held| held.seat.session != session) {
                continue;
            }
            if closes && tab.address().is_some_and(|address| leads_home(&address)) {
                tab.take_back();
            } else if let Some(page) = &tab.page {
                page.close_home(closes);
            }
        }
        self.close_home_aside(closes);
    }

    /// Brings the tab of the agent to the front, unless the person is using another one. Returns
    /// whether the agent can click and look there now. A clean page never gets to the front, and
    /// doesn't have to. Neither does a tab that draws in a place of its own.
    fn comes_in_sight(&mut self, seat: Seat) -> bool {
        if seat.desk.is_some() {
            return true;
        }
        let id = self.guests.desk(seat).and_then(|desk| desk.tab);
        let Some(index) = self.place_of(seat.session, id) else { return false };
        if index != self.tabs.front_index() {
            if self.is_person_here() {
                return self.tabs.get(index).is_some_and(Tab::draws_alone);
            }
            self.select_tab(|tabs| tabs.select(index));
        }
        true
    }

    /// The same for something that the agent can't do behind another tab. The card says so then.
    pub fn agent_needs_sight(&mut self, seat: Seat) -> bool {
        let is_here = self.comes_in_sight(seat);
        if let Some(desk) = self.guests.desk(seat)
            && desk.needs_front == is_here
        {
            desk.needs_front = !is_here;
            self.request_redraw();
        }
        is_here
    }

    /// Opens an address only to read what is there. Nobody sees this page.
    pub fn agent_opens_to_read(&mut self, seat: Seat, url: &Url) -> Opening {
        // The person may have stopped the agent.
        let Some(desk) = self.guests.desk(seat) else { return Opening::Failed };
        desk.is_at_work = true;
        self.open_to_read(seat, url)
    }

    /// Opens an address in the tab that the agent uses, in the one in front, or in a clean page. A
    /// page that is stuck has to go first. If the agent is from afar and named no tab, it `wants_tab`:
    /// then this opens a new one.
    pub fn agent_opens(
        &mut self,
        seat: Seat,
        url: &Url,
        is_stuck: bool,
        wants_tab: bool,
    ) -> Opening {
        // What happened before has nothing to do with the new page.
        self.take_page_events();
        if seat.desk.is_some() {
            return self.open_aside(seat, url, is_stuck);
        }
        if self.is_out_of_bounds(seat) || self.closed_site(seat, url).is_some() {
            return Opening::Failed;
        }
        if wants_tab && seat.is_afar_in_tab() {
            return self.agent_opens_tab(seat, url);
        }
        let id = self.guests.desk(seat).and_then(|desk| desk.tab);
        let index = match self.place_of(seat.session, id) {
            Some(index) => index,
            None => {
                let is_busy = self.guests.touched.is_some_and(|touched| touched.elapsed() < TOUCH);
                if self.is_person_here() && is_busy {
                    return Opening::Busy;
                }
                let Some(index) = self.give_front_tab(seat.session) else { return Opening::Failed };
                index
            }
        };
        if self.opens_in(index, seat.session, url, is_stuck).is_none() {
            return Opening::Failed;
        }
        Opening::Done
    }

    /// Opens an address in a new tab next to the one in front. It comes to the front if nobody uses
    /// the window at the moment, or if there is nothing but the start page.
    fn agent_opens_tab(&mut self, seat: Seat, url: &Url) -> Opening {
        let count = self.tabs.iter().filter(|tab| tab.agent.is_some()).count();
        if count >= MOST_TABS {
            return Opening::TooMany;
        }
        let mut tab = Tab::default();
        let held = Held { is_own: true, ..Held::new(seat, None, &tab) };
        let id = held.id;
        tab.agent = Some(held);
        self.tabs.open_behind(self.tabs.front_index(), tab);
        let Some(index) = self.place_of(seat.session, Some(id)) else { return Opening::Failed };
        if let Some(desk) = self.guests.desk(seat) {
            desk.tab = Some(id);
        }
        if self.opens_in(index, seat.session, url, false).is_none() {
            return Opening::Failed;
        }
        let is_busy = self.guests.touched.is_some_and(|touched| touched.elapsed() < TOUCH);
        let is_start = self.tabs.front().is_some_and(Tab::is_start);
        if !self.is_person_here() || is_start && !is_busy {
            self.select_tab(|tabs| tabs.select(index));
        }
        self.rouse();
        self.request_redraw();
        Opening::Done
    }

    fn opens_in(&mut self, index: usize, session: u64, url: &Url, is_stuck: bool) -> Option<()> {
        let opens_home = self.guests.guest(session)?.opens_home;
        let tab = self.tabs.get_mut(index)?;
        // A message box would keep the page from leaving.
        tab.controls.clear();
        let stays = tab.address().is_some_and(|now| is_same_page(&now, url));
        if is_stuck {
            // Its picture can be in the memory of the graphics card.
            self.surface.activate();
            tab.page = None;
        }
        self.load(index, url.clone());
        let tab = self.tabs.get_mut(index)?;
        if let Some(page) = &tab.page {
            page.close_home(!opens_home);
            page.keep_logs(true);
        }
        tab.agent.as_mut()?.goes_on(!stays);
        if index == self.tabs.front_index() {
            self.show_new_page();
        }
        Some(())
    }

    /// Lets the agent use the page in front. Fails if there is none that it may read.
    pub fn agent_takes_front(&mut self, session: u64) -> Result<(), NoPage> {
        let seat = Seat { session, desk: None };
        if self.is_out_of_bounds(seat) {
            return Err(NoPage::None);
        }
        let opens_home = self.guests.guest(session).is_some_and(|guest| guest.opens_home);
        let tab = self.tabs.front().filter(|tab| tab.page.is_some()).ok_or(NoPage::None)?;
        if !opens_home && tab.address().is_some_and(|address| leads_home(&address)) {
            return Err(NoPage::AtHome);
        }
        // Without an address, nobody can say whose page it is.
        if seat.is_afar_in_tab() && tab.page_address().is_none() {
            return Err(NoPage::None);
        }
        self.give_front_tab(session).ok_or(NoPage::None)?;
        self.close_home_to(session, !opens_home);
        self.rouse();
        self.request_redraw();
        Ok(())
    }

    fn give_front_tab(&mut self, session: u64) -> Option<usize> {
        let index = self.tabs.front_index();
        let tab = self.tabs.front_mut()?;
        if tab.agent.as_ref().is_none_or(|held| held.seat.session != session) {
            tab.agent = Some(Held::new(Seat { session, desk: None }, None, tab));
        }
        let id = tab.held_as();
        self.guests.guest(session)?.main.tab = id;
        Some(index)
    }

    /// A page opened another one. If that comes from what an agent does right now, the agent goes on
    /// there. Returns the page if it belongs to the person.
    pub fn agent_follows(&mut self, opener: usize, page: Page) -> Option<Page> {
        let session = self.guests.guest.as_ref().map(|guest| guest.session);
        let works_in = self.guests.works_in();
        let (Some(session), Some(from)) = (session, self.tabs.get(opener).and_then(Tab::held_as))
        else {
            return Some(page);
        };
        if works_in != Some(from) {
            return Some(page);
        }
        let count = self.tabs.iter().filter(|tab| tab.agent.is_some()).count();
        if count >= MOST_TABS {
            if let Some(held) = self.tabs.get_mut(opener).and_then(|tab| tab.agent.as_mut()) {
                held.note("The page wanted to open one more tab. Close some first.");
            }
            return None;
        }
        page.close_home(!self.guests.guest.as_ref()?.opens_home);
        let mut tab = Tab::with_page(page);
        let mut held = Held::new(Seat { session, desk: None }, Some(from), &tab);
        held.is_loading = true;
        held.note(format!("This is a new tab. {from} is still open."));
        let id = held.id;
        tab.agent = Some(held);
        if opener == self.tabs.front_index() {
            self.select_tab(|tabs| tabs.open(tab));
        } else {
            self.tabs.open_behind(opener, tab);
        }
        self.guests.guest.as_mut()?.main.tab = Some(id);
        self.request_redraw();
        None
    }

    /// A tab is about to close by itself. The agent goes on in the one that it came from.
    pub fn agent_leaves(&mut self, index: usize) {
        let Some(held) = self.tabs.get(index).and_then(|tab| tab.agent.as_ref()) else { return };
        let (id, seat, opener) = (held.id, held.seat, held.opener);
        let Some(place) = self.place_of(seat.session, opener) else { return };
        if let Some(desk) = self.guests.desk(seat)
            && desk.tab == Some(id)
        {
            desk.tab = opener;
            if let Some(held) = self.tabs.get_mut(place).and_then(|tab| tab.agent.as_mut()) {
                held.note(format!("{id} closed itself. It came from this tab."));
            }
            if index == self.tabs.front_index() {
                self.select_tab(|tabs| tabs.select(place));
            }
        }
    }

    /// The agent is done with a tab. Returns whether it closed.
    pub fn agent_closes(&mut self, seat: Seat) -> bool {
        let id = self.guests.desk(seat).and_then(|desk| desk.tab);
        if seat.desk.is_some() {
            let opener = id.and_then(|id| self.aside.get_mut(seat, id)?.agent.as_ref()?.opener);
            self.close_aside(|held| held.seat == seat && Some(held.id) == id);
            let opener = opener.filter(|opener| self.aside.has(seat, *opener));
            if let Some(desk) = self.guests.desk(seat) {
                desk.tab = opener;
            }
            return true;
        }
        let session = seat.session;
        let Some(index) = self.place_of(session, id) else { return false };
        let opener = self.tabs.get(index).and_then(|tab| tab.agent.as_ref()?.opener);
        let opener = opener.filter(|opener| self.place_of(session, Some(*opener)).is_some());
        if let Some(desk) = self.guests.desk(seat) {
            desk.tab = opener;
        }
        let is_front = index == self.tabs.front_index();
        // The agent opened it, or one of its pages did, so nobody misses it.
        let closes = self
            .tabs
            .get(index)
            .and_then(|tab| tab.agent.as_ref())
            .is_some_and(|held| held.is_own || held.opener.is_some());
        if closes {
            self.close_tab(index);
            if is_front && let Some(place) = self.place_of(session, opener) {
                self.select_tab(|tabs| tabs.select(place));
            }
        } else if let Some(tab) = self.tabs.get_mut(index) {
            tab.take_back();
        }
        self.request_redraw();
        closes
    }

    pub fn agent_state(&mut self, seat: Seat) -> Result<State, Gone> {
        let address = self.agent_tab(seat)?.page_address();
        let is_closed = address.is_some_and(|address| self.closed_site(seat, &address).is_some());
        let tab = self.agent_tab(seat)?;
        let has_message = tab.controls.iter().any(|control| message(control).is_some());
        let has_crashed = tab.crashed;
        let held = tab.agent.as_ref().ok_or(Gone::Closed)?;
        let is_empty = held.empty_since.is_some_and(|since| since.elapsed() < EMPTY);
        Ok(State {
            tab: held.id,
            is_loading: held.is_loading || is_empty,
            has_message,
            has_crashed,
            has_failed: held.failure.is_some(),
            visits: held.visits,
            is_closed,
            active: held.active,
            pulse: tab.page.as_ref().map(Page::pulse).unwrap_or_default(),
        })
    }

    pub fn agent_looks(&mut self, seat: Seat) -> Result<Look, Gone> {
        let tab = self.agent_page_tab(seat)?;
        let page = tab.page.as_ref();
        let (address, title) = (page.and_then(Page::address), page.and_then(Page::title));
        let message = tab.controls.iter().rev().find_map(message);
        let message = message.map(|message| {
            let kind = match message {
                SimpleDialog::Alert(_) => "message box",
                SimpleDialog::Confirm(_) => "question with OK and Cancel",
                SimpleDialog::Prompt(_) => "question that takes a text",
            };
            (kind, message.message().to_owned())
        });
        let has_crashed = tab.crashed;
        let held = tab.agent.as_mut().ok_or(Gone::Closed)?;
        Ok(Look {
            tab: held.id,
            address,
            title: title.unwrap_or_default(),
            has_crashed,
            failure: held.failure.clone(),
            message,
            files: std::mem::take(&mut held.files),
            notes: std::mem::take(&mut held.notes),
        })
    }

    pub fn agent_notes(&mut self, seat: Seat, note: String) {
        if let Ok(tab) = self.agent_tab(seat)
            && let Some(held) = &mut tab.agent
        {
            held.note(note);
        }
    }

    /// Lets the website keep what it stores, because the agent did something there. A clean page
    /// forgets everything.
    pub fn agent_used(&mut self, seat: Seat) {
        if seat.desk.is_none()
            && let Some(address) = self.agent_tab(seat).ok().and_then(|tab| tab.page_address())
        {
            self.keeper.count_agent(&address);
        }
    }

    /// Does something with the page of the agent.
    pub fn with_agent_page<T>(
        &mut self,
        seat: Seat,
        act: impl FnOnce(&Page) -> T,
    ) -> Result<T, Gone> {
        let tab = self.agent_page_tab(seat)?;
        tab.page.as_ref().map(act).ok_or(Gone::Closed)
    }

    /// The same for what the person can see. Returns nothing if they went to another tab. Until
    /// [`Browser::agent_lets_go`], what the person does there has to wait.
    pub fn with_agent_hands<T>(
        &mut self,
        seat: Seat,
        pointer: Option<(f32, f32)>,
        act: impl FnOnce(&Page) -> T,
    ) -> Result<Option<T>, Gone> {
        let tab = self.agent_page_tab(seat)?;
        if let Some(held) = &mut tab.agent {
            held.pointer = pointer.or(held.pointer);
            held.pointed = Some(Instant::now());
        }
        let is_clean = seat.desk.is_some();
        if (is_clean || self.has_agent_in_sight())
            && let Some(desk) = self.guests.desk(seat)
        {
            desk.has_hands = true;
        }
        if !is_clean && self.has_agent_in_sight() || pointer.is_some() && self.aside.watch.is_some()
        {
            // The window shows the arrow.
            self.request_redraw();
        }
        self.with_agent_sight(seat, act)
    }

    /// The same for something that only looks at the page.
    pub fn with_agent_sight<T>(
        &mut self,
        seat: Seat,
        look: impl FnOnce(&Page) -> T,
    ) -> Result<Option<T>, Gone> {
        let draws_alone = self.agent_tab(seat)?.draws_alone();
        if seat.desk.is_none() && !draws_alone && !self.has_agent_in_sight() {
            return Ok(None);
        }
        self.with_agent_page(seat, look).map(Some)
    }

    /// Whether the tab in front is the one that an agent works in.
    fn has_agent_in_sight(&self) -> bool {
        self.tabs.front().and_then(Tab::held_as) == self.guests.works_in()
    }

    /// The agent is done with pointing and typing for now.
    pub fn agent_lets_go(&mut self, seat: Seat) {
        if let Some(desk) = self.guests.desk(seat) {
            desk.has_hands = false;
        }
    }

    /// Goes back or forward, or loads the page again. Returns whether that is possible.
    pub fn agent_moves(
        &mut self,
        seat: Seat,
        moves: impl FnOnce(&Page) -> bool,
    ) -> Result<bool, Gone> {
        let tab = self.agent_page_tab(seat)?;
        if !tab.page.as_ref().is_some_and(moves) {
            return Ok(false);
        }
        tab.crashed = false;
        if let Some(held) = &mut tab.agent {
            held.failure = None;
            held.pointer = None;
        }
        self.request_redraw();
        Ok(true)
    }

    /// Answers the message box in the tab of the agent. Returns whether there is one.
    pub fn agent_answers(
        &mut self,
        seat: Seat,
        accepts: bool,
        text: Option<String>,
    ) -> Result<bool, Gone> {
        let tab = self.agent_page_tab(seat)?;
        let is_message = |control: &Control| message(control).is_some();
        let Some(index) = tab.controls.iter().rposition(is_message) else { return Ok(false) };
        let Control::SimpleDialog(mut message) = tab.controls.remove(index) else {
            return Ok(false);
        };
        match (&mut message, text) {
            (SimpleDialog::Prompt(prompt), Some(text)) => prompt.set_current_value(&text),
            (_, Some(_)) => {
                if let Some(held) = &mut tab.agent {
                    held.note("This message box takes no text, so it was left out.");
                }
            }
            _ => {}
        }
        match (message, accepts) {
            // Such a box has no other button.
            (SimpleDialog::Alert(alert), _) => alert.confirm(),
            (message, true) => message.confirm(),
            (message, false) => message.dismiss(),
        }
        self.request_redraw();
        Ok(true)
    }
}

/// Whether `to` is only another place in the page `now`, so that nothing has to load.
pub fn is_same_page(now: &Url, to: &Url) -> bool {
    let without_fragment = |url: &Url| url[..hedgewren_core::Position::AfterQuery].to_owned();
    to.fragment().is_some() && without_fragment(now) == without_fragment(to)
}

/// Why an agent can't have the page in front.
pub enum NoPage {
    None,
    AtHome,
}

fn message(control: &Control) -> Option<&SimpleDialog> {
    match control {
        Control::SimpleDialog(message) => Some(message),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_doesnt_count_forever() {
        let mut guests = Guests {
            jobs: channel().1,
            door: None,
            allowed: HashMap::new(),
            refused: HashMap::new(),
            question: None,
            guest: None,
            touched: None,
            remote: None,
        };
        let now = Instant::now();
        assert!(!guests.is_allowed(1, now));
        guests.allowed.insert(1, now);
        assert!(guests.is_allowed(1, now) && !guests.is_allowed(2, now));
        assert!(!guests.is_allowed(1, now + KEPT));

        let guest = Guest::new(1, "Claude");
        let (soon, late) = (guest.used(), guest.used() + KEPT);
        guests.guest = Some(guest);
        assert_eq!((guests.idle(soon), guests.idle(late)), (None, Some(1)));
        // It doesn't matter in which of its places it is at work.
        let seat = Seat { session: 1, desk: Some(7) };
        guests.desk(seat).unwrap().is_at_work = true;
        assert_eq!(guests.idle(late), None);
        assert!(guests.guest.as_ref().unwrap().is_aside());
    }
}
