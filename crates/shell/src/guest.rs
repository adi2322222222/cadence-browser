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

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use hedgewren_agent::TabId;
use hedgewren_core::{Search, Url};
use hedgewren_engine::{Control, Failure, Page, PageEvent, Pulse, SimpleDialog, leads_home};
use hedgewren_sandbox::Door;
use winit::event_loop::EventLoopProxy;
use winit::window::UserAttentionType;

use crate::bridge::DOOR;
use crate::tab::Tab;
use crate::window::{Browser, Signal};
use crate::{agent, mode};

/// How many tabs an agent can have. Only its pages open more than one.
const MOST_TABS: usize = 10;
const MOST_NOTES: usize = 40;
const MOST_FILES: usize = 10;
/// How many of the last steps the window shows.
pub const MOST_STEPS: usize = 3;

/// How long the window shows an agent after the last thing it did.
pub const SHOWN: Duration = Duration::from_secs(30);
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
}

/// An agent that wants to start.
pub struct Question {
    session: u64,
    pub program: String,
    pub since: Instant,
}

pub struct Guest {
    session: u64,
    pub program: String,
    /// The tab that its last call was about.
    pub tab: Option<TabId>,
    /// What it did last, the newest at the end.
    pub steps: VecDeque<String>,
    pub is_at_work: bool,
    /// Whether it can go on only once its tab is in front.
    pub needs_front: bool,
    /// Whether it points or types right now, so that nobody else should.
    has_hands: bool,
    /// Whether it may open this computer and the home network.
    opens_home: bool,
    /// When it last began or ended something.
    used: Instant,
}

impl Guest {
    fn new(session: u64, program: &str) -> Self {
        Self {
            session,
            program: program.to_owned(),
            tab: None,
            steps: VecDeque::new(),
            is_at_work: false,
            needs_front: false,
            has_hands: false,
            opens_home: false,
            used: Instant::now(),
        }
    }
}

/// What the window shows of all this.
#[derive(Default)]
pub struct Sight<'a> {
    pub question: Option<&'a Question>,
    pub guest: Option<&'a Guest>,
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

    /// How much longer to show it.
    pub fn shown_for(&self) -> Option<Duration> {
        if self.is_at_work { Some(SHOWN) } else { SHOWN.checked_sub(self.used.elapsed()) }
    }
}

/// What an agent and its window know about a tab that the agent uses.
pub struct Held {
    pub id: TabId,
    session: u64,
    /// The tab whose page opened this one. Without it, the tab is one of the person's.
    opener: Option<TabId>,
    is_loading: bool,
    /// How often the tab began to load a page.
    visits: usize,
    /// When the page last did something that its text may depend on.
    active: Instant,
    /// Why there is no page, if the last one couldn't be loaded.
    failure: Option<(Url, Failure)>,
    /// The names of files that the website sent.
    files: Vec<String>,
    /// What else the agent should know.
    notes: Vec<String>,
    pointer: Option<(f32, f32)>,
}

impl Held {
    fn new(session: u64, opener: Option<TabId>, tab: &Tab) -> Self {
        Self {
            id: TabId::random(),
            session,
            opener,
            is_loading: tab.page.as_ref().is_none_or(Page::is_loading),
            visits: 0,
            active: Instant::now(),
            failure: tab.failure().zip(tab.address()).map(|(why, address)| (address, why)),
            files: Vec::new(),
            notes: Vec::new(),
            pointer: None,
        }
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

/// Why an agent has no tab any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The person stopped the agent.
    Stopped,
    Closed,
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
    /// Opens the door of the window. Its socket is in `folder`, where it needs one.
    pub fn new(proxy: EventLoopProxy<Signal>, folder: &std::path::Path) -> Self {
        let (sender, jobs) = channel();
        let handle = Handle { jobs: sender, proxy };
        let door = Door::open(folder).map(|mut door| {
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
        });
        let door = door.inspect_err(|error| eprintln!("hedgewren: agents can't get in: {error}"));
        let guests = Self {
            jobs,
            door: door.ok(),
            allowed: HashMap::new(),
            refused: HashMap::new(),
            question: None,
            guest: None,
            touched: None,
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

    /// The agent that uses the browser, if it did nothing for too long.
    fn idle(&self, now: Instant) -> Option<u64> {
        let is_idle = |guest: &&Guest| !guest.is_at_work && now - guest.used >= KEPT;
        self.guest.as_ref().filter(is_idle).map(|guest| guest.session)
    }

    /// Whether the person said yes to this agent, and it still counts.
    fn is_allowed(&self, session: u64, now: Instant) -> bool {
        self.guest.as_ref().is_some_and(|guest| guest.session == session)
            || self.allowed.get(&session).is_some_and(|&since| now - since < KEPT)
    }

    /// The agent of this program, if it is the one that uses the browser.
    fn guest(&mut self, session: u64) -> Option<&mut Guest> {
        self.guest.as_mut().filter(|guest| guest.session == session)
    }

    /// The tab in which something happens right now.
    pub fn works_in(&self) -> Option<TabId> {
        self.guest.as_ref().filter(|guest| guest.is_at_work)?.tab
    }

    /// What to show of the agent. The tab in front may be the one that it uses.
    pub fn sight(&self, front: Option<&Tab>) -> Sight<'_> {
        let guest = self.guest.as_ref().filter(|guest| guest.shown_for().is_some());
        let is_its = |held: &&Held| guest.is_some_and(|guest| guest.tab == Some(held.id));
        let held = front.and_then(|tab| tab.agent.as_ref()).filter(is_its);
        Sight {
            question: self.question.as_ref(),
            guest: guest.filter(|guest| guest.tab.is_some() || guest.is_at_work),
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
        (guest.is_at_work || guest.used.elapsed() < AWAKE)
            && guest.tab.is_some()
            && guest.tab == self.tabs.front().and_then(Tab::held_as)
    }

    /// Whether the agent points or types in the page in front, so that the person can't do that.
    pub fn agent_has_hands(&self) -> bool {
        self.guests.guest.as_ref().is_some_and(|guest| guest.has_hands) && self.agent_needs_front()
    }

    /// Where the tab with this name is, if it belongs to the agent.
    fn place_of(&self, session: u64, id: Option<TabId>) -> Option<usize> {
        self.find_tab(|tab| {
            tab.agent.as_ref().is_some_and(|held| held.session == session && Some(held.id) == id)
        })
    }

    /// The tab that the agent uses now.
    fn agent_tab(&mut self, session: u64) -> Result<&mut Tab, Gone> {
        if self.guests.refused.contains_key(&session) {
            return Err(Gone::Stopped);
        }
        let id = self.guests.guest(session).and_then(|guest| guest.tab);
        let place = self.place_of(session, id).ok_or(Gone::Closed)?;
        self.tabs.get_mut(place).ok_or(Gone::Closed)
    }

    /// Lets an agent start, or asks the person first.
    pub fn let_in(&mut self, session: u64, program: &str, asks: bool) -> Entry {
        let guests = &mut self.guests;
        if let Some(other) = guests.guest.as_ref().filter(|guest| guest.session != session)
            && (other.is_at_work || other.used.elapsed() < TAKEN)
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
                match &guests.question {
                    Some(question) if question.session == session => {}
                    Some(question) => return Entry::Taken(question.program.clone()),
                    None => {
                        let program = program.to_owned();
                        let since = Instant::now();
                        guests.question = Some(Question { session, program, since });
                        self.window.request_user_attention(Some(UserAttentionType::Informational));
                        self.request_redraw();
                    }
                }
                return Entry::Asking;
            }
            guests.allowed.insert(session, Instant::now());
        }
        guests.refused.remove(&session);
        if guests.guest(session).is_none() {
            if let Some(other) = guests.guest.take() {
                guests.allowed.insert(other.session, other.used);
                self.take_tabs(other.session);
            }
            self.guests.guest = Some(Guest::new(session, program));
        }
        Entry::Open
    }

    /// The person answers the question.
    pub fn answer_agent(&mut self, allows: bool) {
        let Some(question) = self.guests.question.take() else { return };
        self.guests.refused.remove(&question.session);
        if allows {
            self.guests.allowed.insert(question.session, Instant::now());
            // The click on the answer doesn't mean that the person uses the tab in front.
            self.guests.touched = None;
        } else {
            self.guests.refused.insert(question.session, Instant::now());
        }
    }

    /// The person stops the agent. Its tabs stay as they are, for the person.
    pub fn stop_agent(&mut self) {
        let Some(guest) = self.guests.guest.take() else { return };
        self.take_tabs(guest.session);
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

    /// Takes all tabs away from an agent.
    pub fn take_tabs(&mut self, session: u64) {
        let is_its = |held: &Held| held.session == session;
        for tab in self.tabs.iter_mut().filter(|tab| tab.agent.as_ref().is_some_and(is_its)) {
            tab.take_back();
        }
        if let Some(guest) = self.guests.guest(session) {
            guest.tab = None;
        }
        self.request_redraw();
    }

    /// Goes to the tab that the agent uses.
    pub fn go_to_agent(&mut self) {
        let Some(guest) = &self.guests.guest else { return };
        if let Some(index) = self.place_of(guest.session, guest.tab) {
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

    /// An agent begins to do something. `tab` is the one it named, if it did, and `shows` says
    /// whether that has to come to the front.
    pub fn agent_begins(
        &mut self,
        session: u64,
        tab: Option<TabId>,
        opens_home: bool,
        step: String,
        shows: bool,
    ) -> Result<(), Gone> {
        if let Some(tab) = tab
            && self.place_of(session, Some(tab)).is_none()
        {
            return Err(Gone::Closed);
        }
        let Some(guest) = self.guests.guest(session) else { return Err(Gone::Closed) };
        guest.is_at_work = true;
        guest.used = Instant::now();
        guest.tab = tab.or(guest.tab);
        guest.shows(step);
        self.close_home_to(session, !opens_home);
        if shows {
            self.comes_in_sight(session);
        }
        self.rouse();
        self.request_redraw();
        Ok(())
    }

    pub fn agent_ends(&mut self, session: u64) {
        if let Some(guest) = self.guests.guest(session) {
            guest.is_at_work = false;
            guest.needs_front = false;
            guest.has_hands = false;
            guest.used = Instant::now();
        }
        self.rouse();
        self.request_redraw();
    }

    /// Decides whether pages of this computer and the home network open for an agent. A tab that is
    /// there already is none of its business then.
    pub fn close_home_to(&mut self, session: u64, closes: bool) {
        if let Some(guest) = self.guests.guest(session) {
            guest.opens_home = !closes;
        }
        for tab in self.tabs.iter_mut() {
            if tab.agent.as_ref().is_none_or(|held| held.session != session) {
                continue;
            }
            if closes && tab.address().is_some_and(|address| leads_home(&address)) {
                tab.take_back();
            } else if let Some(page) = &tab.page {
                page.close_home(closes);
            }
        }
    }

    /// Brings the tab of the agent to the front, unless the person is using another one. Returns
    /// whether it is in front now.
    fn comes_in_sight(&mut self, session: u64) -> bool {
        let id = self.guests.guest(session).and_then(|guest| guest.tab);
        let Some(index) = self.place_of(session, id) else { return false };
        if index != self.tabs.front_index() {
            if self.is_person_here() {
                return false;
            }
            self.select_tab(|tabs| tabs.select(index));
        }
        true
    }

    /// The same for something that the agent can't do behind another tab. The card says so then.
    pub fn agent_needs_sight(&mut self, session: u64) -> bool {
        let is_here = self.comes_in_sight(session);
        if let Some(guest) = self.guests.guest(session)
            && guest.needs_front == is_here
        {
            guest.needs_front = !is_here;
            self.request_redraw();
        }
        is_here
    }

    /// Opens an address in the tab that the agent uses, or in the one in front. Returns nothing if
    /// the person is doing something there at the moment. A page that is stuck has to go first.
    pub fn agent_opens(&mut self, session: u64, url: &Url, is_stuck: bool) -> Option<()> {
        // What happened before has nothing to do with the new page.
        self.take_page_events();
        let &mut Guest { tab: id, opens_home, .. } = self.guests.guest(session)?;
        let index = match self.place_of(session, id) {
            Some(index) => index,
            None => {
                let is_busy = self.guests.touched.is_some_and(|touched| touched.elapsed() < TOUCH);
                if self.is_person_here() && is_busy {
                    return None;
                }
                self.give_front_tab(session)?
            }
        };
        let tab = self.tabs.get_mut(index)?;
        // A message box would keep the page from leaving.
        tab.controls.clear();
        let without_fragment = |url: &Url| url[..hedgewren_core::Position::AfterQuery].to_owned();
        let stays = url.fragment().is_some()
            && tab.address().is_some_and(|now| without_fragment(&now) == without_fragment(url));
        if is_stuck {
            tab.page = None;
        }
        self.load(index, url.clone());
        let tab = self.tabs.get_mut(index)?;
        if let Some(page) = &tab.page {
            page.close_home(!opens_home);
        }
        let held = tab.agent.as_mut()?;
        held.is_loading = !stays;
        held.failure = None;
        held.pointer = None;
        held.active = Instant::now();
        if index == self.tabs.front_index() {
            self.show_new_page();
        }
        Some(())
    }

    /// Lets the agent use the page in front. Fails if there is none that it may read.
    pub fn agent_takes_front(&mut self, session: u64) -> Result<(), NoPage> {
        let opens_home = self.guests.guest(session).is_some_and(|guest| guest.opens_home);
        let tab = self.tabs.front().filter(|tab| tab.page.is_some()).ok_or(NoPage::None)?;
        if !opens_home && tab.address().is_some_and(|address| leads_home(&address)) {
            return Err(NoPage::AtHome);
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
        if tab.agent.as_ref().is_none_or(|held| held.session != session) {
            tab.agent = Some(Held::new(session, None, tab));
        }
        let id = tab.held_as();
        self.guests.guest(session)?.tab = id;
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
        let mut held = Held::new(session, Some(from), &tab);
        held.is_loading = true;
        held.note(format!("This is a new tab. {from} is still open."));
        let id = held.id;
        tab.agent = Some(held);
        if opener == self.tabs.front_index() {
            self.select_tab(|tabs| tabs.open(tab));
        } else {
            self.tabs.open_behind(opener, tab);
        }
        self.guests.guest.as_mut()?.tab = Some(id);
        self.request_redraw();
        None
    }

    /// A tab is about to close by itself. The agent goes on in the one that it came from.
    pub fn agent_leaves(&mut self, index: usize) {
        let Some(held) = self.tabs.get(index).and_then(|tab| tab.agent.as_ref()) else { return };
        let (id, session, opener) = (held.id, held.session, held.opener);
        let Some(place) = self.place_of(session, opener) else { return };
        if let Some(guest) = self.guests.guest(session)
            && guest.tab == Some(id)
        {
            guest.tab = opener;
            if let Some(held) = self.tabs.get_mut(place).and_then(|tab| tab.agent.as_mut()) {
                held.note(format!("{id} closed itself. It came from this tab."));
            }
            if index == self.tabs.front_index() {
                self.select_tab(|tabs| tabs.select(place));
            }
        }
    }

    /// The agent is done with a tab. Returns whether it closed.
    pub fn agent_closes(&mut self, session: u64) -> bool {
        let id = self.guests.guest(session).and_then(|guest| guest.tab);
        let Some(index) = self.place_of(session, id) else { return false };
        let opener = self.tabs.get(index).and_then(|tab| tab.agent.as_ref()?.opener);
        let opener = opener.filter(|opener| self.place_of(session, Some(*opener)).is_some());
        if let Some(guest) = self.guests.guest(session) {
            guest.tab = opener;
        }
        let is_front = index == self.tabs.front_index();
        // A page opened it for the agent, so nobody misses it.
        let closes = self
            .tabs
            .get(index)
            .and_then(|tab| tab.agent.as_ref())
            .is_some_and(|held| held.opener.is_some());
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

    pub fn agent_state(&mut self, session: u64) -> Result<State, Gone> {
        let tab = self.agent_tab(session)?;
        let has_message = tab.controls.iter().any(|control| message(control).is_some());
        let has_crashed = tab.crashed;
        let held = tab.agent.as_ref().ok_or(Gone::Closed)?;
        Ok(State {
            tab: held.id,
            is_loading: held.is_loading,
            has_message,
            has_crashed,
            has_failed: held.failure.is_some(),
            visits: held.visits,
            active: held.active,
            pulse: tab.page.as_ref().map(Page::pulse).unwrap_or_default(),
        })
    }

    pub fn agent_looks(&mut self, session: u64) -> Result<Look, Gone> {
        let tab = self.agent_tab(session)?;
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

    pub fn agent_notes(&mut self, session: u64, note: String) {
        if let Ok(tab) = self.agent_tab(session)
            && let Some(held) = &mut tab.agent
        {
            held.note(note);
        }
    }

    /// Does something with the page of the agent.
    pub fn with_agent_page<T>(
        &mut self,
        session: u64,
        act: impl FnOnce(&Page) -> T,
    ) -> Result<T, Gone> {
        let tab = self.agent_tab(session)?;
        tab.page.as_ref().map(act).ok_or(Gone::Closed)
    }

    /// The same for what the person can see. Returns nothing if they went to another tab.
    pub fn with_agent_hands<T>(
        &mut self,
        session: u64,
        pointer: Option<(f32, f32)>,
        act: impl FnOnce(&Page) -> T,
    ) -> Result<Option<T>, Gone> {
        let tab = self.agent_tab(session)?;
        if let (Some(held), Some(pointer)) = (&mut tab.agent, pointer) {
            held.pointer = Some(pointer);
        }
        if self.tabs.front().and_then(Tab::held_as) != self.guests.works_in() {
            return Ok(None);
        }
        if let Some(guest) = self.guests.guest(session) {
            guest.has_hands = true;
        }
        self.request_redraw();
        self.with_agent_page(session, act).map(Some)
    }

    /// The agent is done with pointing and typing for now.
    pub fn agent_lets_go(&mut self, session: u64) {
        if let Some(guest) = self.guests.guest(session) {
            guest.has_hands = false;
        }
    }

    /// Goes back or forward, or loads the page again. Returns whether that is possible.
    pub fn agent_moves(
        &mut self,
        session: u64,
        moves: impl FnOnce(&Page) -> bool,
    ) -> Result<bool, Gone> {
        let tab = self.agent_tab(session)?;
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
        session: u64,
        accepts: bool,
        text: Option<String>,
    ) -> Result<bool, Gone> {
        let tab = self.agent_tab(session)?;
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
        };
        let now = Instant::now();
        assert!(!guests.is_allowed(1, now));
        guests.allowed.insert(1, now);
        assert!(guests.is_allowed(1, now) && !guests.is_allowed(2, now));
        assert!(!guests.is_allowed(1, now + KEPT));

        let guest = Guest::new(1, "Claude");
        let (soon, late) = (guest.used, guest.used + KEPT);
        guests.guest = Some(guest);
        assert_eq!((guests.idle(soon), guests.idle(late)), (None, Some(1)));
        guests.guest.as_mut().unwrap().is_at_work = true;
        assert_eq!(guests.idle(late), None);
    }
}
