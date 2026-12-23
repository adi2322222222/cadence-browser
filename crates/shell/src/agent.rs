//! Lets an AI agent use the browser.
//!
//! The program of the agent starts Hedgewren and talks to it through its input and output, so no
//! website and no other program can join in. The agent gets a browser of its own: it never sees the
//! bookmarks, cookies or clipboard of the person. Every protection for websites holds here too,
//! because the pages go through the same engine and the same rules.
//!
//! The person decides in the settings what agents may do, and can watch them in a window. See
//! `rights.rs` and `watcher.rs`.

use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::BuildHasher;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hedgewren_agent::{
    Action, Answer, Call, Direction, Incoming, Move, Order, Outline, Reference, Scroll, TabId,
    Tool, page_block,
};
use hedgewren_core::{Position, Search, Url, parse_address};
use hedgewren_engine::{
    Control, ControlId, Engine, EventLoopWaker, Failure, Later, NoAnswer, Page, PageEvent,
    SimpleDialog, Surface, leads_home,
};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

use crate::rights::Rights;
use crate::watcher::{Waker, Watcher};
use crate::{mode, rules, window};

const SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 800);
const MOST_TABS: usize = 10;
const MOST_NOTES: usize = 40;
const MOST_FILES: usize = 10;
const MOST_TITLE: usize = 300;

/// How long a page may take to load. After that, the agent gets what is there.
const LOADING: Duration = Duration::from_secs(30);
/// How long a page may take to answer a question.
const ANSWERING: Duration = Duration::from_secs(10);
/// Pictures have to wait for everything in the page.
const PAINTING: Duration = Duration::from_secs(20);
/// How long a page gets to react to a click.
const REACTING: Duration = Duration::from_millis(300);
/// A page has come to rest if it asks for nothing new for this long.
const REST: Duration = Duration::from_millis(500);
/// Some pages never come to rest.
const RESTLESS: Duration = Duration::from_secs(4);
/// After this long without a wish of the agent, the page stops moving.
const IDLE: Duration = Duration::from_secs(30);
const MOST_WAITING: f32 = 30.0;
/// How often to look whether the person changed what agents may do, while one is at work.
const LOOKING: Duration = Duration::from_millis(500);
/// The same while there are only open tabs.
const LOOKING_IDLY: Duration = Duration::from_secs(3);
/// How often the person who watches gets a new picture.
const SHOWING: Duration = Duration::from_millis(100);

/// Works for the agent until it closes the input. With `allow_local`, pages of this computer and the
/// home network open even if the person didn't choose that in the settings.
pub fn run(allow_local: bool, folder: &Path) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (watcher, waker): (Watcher, Waker) = Watcher::new();
    // This has to come before the first page process, which would get the output too.
    let output = hedgewren_sandbox::take_output()?;
    let line = Arc::new(Line {
        output: Mutex::new(output),
        waiting: Mutex::default(),
        ended: AtomicBool::new(false),
    });
    let (sender, calls) = channel();
    thread::spawn({
        let (line, waker) = (line.clone(), waker.clone());
        move || {
            line.listen(&mut io::stdin().lock(), |call| {
                let _ = sender.send(call);
                waker.wake();
            });
            waker.wake();
        }
    });

    let surface = Surface::offscreen(SIZE)?;
    let engine = Engine::start(Box::new(waker), folder, rules::rules());
    engine.use_own_clipboard();
    let mut browser = Browser {
        tabs: Vec::new(),
        front: None,
        engine,
        surface,
        watcher,
        line,
        call: None,
        next: 1,
        allow_local,
        settings: mode::folder(),
        rights: Rights::default(),
        looked: Instant::now(),
        is_unseen: false,
        shown: Instant::now(),
        stopped: false,
    };
    browser.look_at_rights();
    browser.work(&calls);
    window::end_soon(folder.to_owned());
    Ok(ExitCode::SUCCESS)
}

/// The connection to the agent.
struct Line {
    output: Mutex<File>,
    /// The numbers of the calls that the agent still waits for.
    waiting: Mutex<Vec<String>>,
    ended: AtomicBool,
}

impl Line {
    /// Reads what the agent says until it closes the line.
    fn listen(&self, input: &mut impl BufRead, mut pass_on: impl FnMut(Call)) {
        let mut bytes = Vec::new();
        while !self.ended.load(Ordering::Relaxed) {
            bytes.clear();
            if !matches!(input.read_until(b'\n', &mut bytes), Ok(1..)) {
                break;
            }
            match hedgewren_agent::read(&String::from_utf8_lossy(&bytes)) {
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

/// Fields are dropped in this order: pages have to go before the engine.
struct Browser {
    tabs: Vec<Tab>,
    /// The tab that a call uses. There is none while the browser has nothing to do.
    front: Option<TabId>,
    engine: Engine,
    surface: Surface,
    watcher: Watcher,
    line: Arc<Line>,
    /// The number of the call that the browser works on.
    call: Option<String>,
    /// The number of the next new element, in whatever page. So a reference to something in a page
    /// that is gone never means something else in the next page.
    next: u32,
    allow_local: bool,
    /// The folder where the person's choice is.
    settings: PathBuf,
    rights: Rights,
    /// When the browser last looked at that choice.
    looked: Instant,
    /// Whether the page changed since the person who watches got the last picture.
    is_unseen: bool,
    /// When that was.
    shown: Instant,
    /// Whether the person stopped the agent, and it doesn't know that yet.
    stopped: bool,
}

/// What the browser knows about a tab.
struct Tab {
    id: TabId,
    page: Page,
    /// The tab whose page opened this one.
    opener: Option<TabId>,
    /// When an agent last used it.
    used: Instant,
    is_loading: bool,
    /// How often the tab began to load a page.
    visits: usize,
    /// When the page last did something that its text may depend on.
    active: Instant,
    /// Why there is no page, if the last one couldn't be loaded.
    failure: Option<(Url, Failure)>,
    has_crashed: bool,
    /// A message box, which stops the page until someone answers it.
    message: Option<SimpleDialog>,
    message_id: Option<ControlId>,
    /// The names of files that the website sent.
    files: Vec<String>,
    /// What else the agent should know.
    notes: Vec<String>,
    /// What the agent saw last, and in which visit.
    seen: Option<(usize, Outline)>,
    /// The title that the agent saw last.
    title: String,
    /// The address that the agent saw last.
    place: String,
}

impl Tab {
    fn new(id: TabId, page: Page, opener: Option<TabId>) -> Self {
        Self {
            id,
            page,
            opener,
            used: Instant::now(),
            is_loading: true,
            visits: 0,
            active: Instant::now(),
            failure: None,
            has_crashed: false,
            message: None,
            message_id: None,
            files: Vec::new(),
            notes: Vec::new(),
            seen: None,
            title: String::new(),
            place: String::new(),
        }
    }

    fn note(&mut self, note: impl Into<String>) {
        let note = note.into();
        // A page could do the same thing again and again while nobody looks.
        if self.notes.len() < MOST_NOTES && !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    fn take_in(&mut self, event: PageEvent) {
        match event {
            PageEvent::Leaving(_) => {
                self.is_loading = true;
                self.visits += 1;
                self.failure = None;
                self.has_crashed = false;
            }
            PageEvent::Loaded => self.is_loading = false,
            PageEvent::Failed { address, why } => {
                self.is_loading = false;
                self.failure = Some((address, why));
            }
            PageEvent::Crashed(reason) => {
                eprintln!("hedgewren: a page crashed: {reason}");
                self.is_loading = false;
                self.has_crashed = true;
                self.message = None;
            }
            PageEvent::File { download, in_tab } => {
                self.is_loading &= !in_tab;
                // Dropping it stops and deletes it.
                if self.files.len() < MOST_FILES {
                    self.files.push(download.name.clone());
                }
            }
            PageEvent::Control(control @ Control::SimpleDialog(_)) => {
                self.message_id = Some(control.id());
                if let Control::SimpleDialog(message) = control {
                    self.message = Some(message);
                }
            }
            PageEvent::Control(Control::SelectElement(_)) => {
                self.note("This is a menu. Use choose_option.");
            }
            PageEvent::Control(Control::FilePicker(_)) => {
                self.note("The page asked for a file. Hedgewren doesn't upload files for agents.");
            }
            PageEvent::Control(_) => return,
            PageEvent::ControlGone(id) => {
                if self.message_id == Some(id) {
                    self.message = None;
                }
            }
            PageEvent::Requested { blocked: false, .. } | PageEvent::Changed => {}
            // The caller deals with new and closed pages.
            _ => return,
        }
        self.active = Instant::now();
    }
}

/// Why the browser stopped before it was done.
enum Stop {
    /// The agent gets this text instead of an answer.
    Because(String),
    /// The page did something that comes first, such as showing a message box.
    Look,
    /// The agent doesn't want an answer any more.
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

impl Browser {
    fn work(&mut self, calls: &Receiver<Call>) {
        let mut last_call = Instant::now();
        while !self.line.ended.load(Ordering::Relaxed) {
            if let Ok(call) = calls.try_recv() {
                self.serve(call);
                last_call = Instant::now();
                continue;
            }
            // Pages go on working, but nothing is drawn, so animations stand still.
            self.take_events();
            if self.looked.elapsed() >= LOOKING_IDLY {
                self.look_at_rights();
            }
            self.obey_person();
            // The window may have been minimized until now.
            self.show_page();
            if self.tabs.is_empty() {
                self.watcher.show(false);
                self.watcher.wait(None);
            } else if self.front.is_none() {
                self.watcher.wait(Some(LOOKING_IDLY));
            } else if let Some(left) = IDLE.checked_sub(last_call.elapsed()) {
                self.watcher.wait(Some(left.min(LOOKING_IDLY)));
            } else {
                self.bring_to_front(None);
            }
        }
    }

    /// Finds out what agents may do now.
    fn look_at_rights(&mut self) {
        self.looked = Instant::now();
        self.rights = Rights::read(&self.settings);
        let opens_home = self.opens_home();
        self.engine.close_home(!opens_home);
        let is_forbidden = |tab: &Tab| {
            !opens_home && tab.page.address().is_some_and(|address| leads_home(&address))
        };
        for id in
            self.tabs.iter().filter(|tab| is_forbidden(tab)).map(|tab| tab.id).collect::<Vec<_>>()
        {
            self.close_tab(id);
        }
    }

    fn opens_home(&self) -> bool {
        self.allow_local || self.rights.home
    }

    /// Closes everything if the person wants the agent to stop. Returns whether they do.
    fn obey_person(&mut self) -> bool {
        self.stopped |= self.watcher.has_stopped();
        let stops = self.stopped || !self.rights.allowed;
        if stops && !self.tabs.is_empty() {
            self.front = None;
            self.tabs.clear();
            self.watcher.show(false);
        }
        stops
    }

    /// Why the agent can't go on, if the person stopped it. It hears of a closed window only once,
    /// because the person may ask it to go on.
    fn refuse(&mut self) -> Done<()> {
        if !self.obey_person() {
            Ok(())
        } else if !self.rights.allowed {
            Err(TURNED_OFF.into())
        } else {
            self.stopped = false;
            Err(STOPPED.into())
        }
    }

    /// Shows the page to the person who watches, but not more often than anyone can see.
    fn show_page(&mut self) {
        if !self.is_unseen || !self.watcher.is_open() {
            return;
        }
        if let Some(page) = self.front_page()
            && let Some(picture) = page.paint_and_copy()
        {
            let address = page.address().map(|address| shown(&address)).unwrap_or_default();
            self.watcher.show_page(address, picture);
        }
        self.is_unseen = false;
        self.shown = Instant::now();
    }

    fn serve(&mut self, call: Call) {
        let id = call.id.to_string();
        if !self.line.is_wanted(&id) {
            return;
        }
        self.call = Some(id.clone());
        self.look_at_rights();
        let result = match (self.refuse(), call.order.clone()) {
            (Err(stop), _) => Err(stop),
            (_, Err(wrong)) => Err(wrong.into()),
            (_, Ok(order)) => self.obey(order),
        };
        self.call = None;
        // The last picture may be older than what the agent did.
        self.is_unseen = true;
        self.show_page();
        self.watcher.say("Waiting for the agent");
        let answer = match result {
            Ok(answer) => answer,
            Err(Stop::Because(text)) => Answer { text, picture: None, failed: true },
            Err(Stop::Look) => self.describe(None),
            Err(Stop::Unwanted) => return,
        };
        if self.line.stop_waiting(&id) {
            self.line.send(&hedgewren_agent::answer(&call, answer));
        }
    }

    fn obey(&mut self, Order { tab, tool }: Order) -> Done {
        if tool.acts() && !self.rights.acts {
            return Err(ONLY_READS.into());
        }
        // The window opens with the first page.
        let opens = matches!(tool, Tool::OpenPage { .. }) || !self.tabs.is_empty();
        self.watcher.show(self.rights.watched && opens);
        self.watcher.say(tool.doing());
        if let Some(tab) = tab {
            self.use_tab(tab)?;
        }
        if let Tool::OpenPage { address } = tool {
            return self.open(&address, tab);
        }
        if let (Tool::CloseTab {}, Some(tab)) = (&tool, tab) {
            self.close_tab(tab);
            return Ok(Answer { text: format!("{tab} is closed."), ..Answer::default() });
        }
        if let Tool::AnswerMessage { accept, text } = tool {
            return self.answer_message(accept, text);
        }
        if self.tab().message.is_some() {
            return Err(Stop::Look);
        }
        match tool {
            Tool::ReadPage { from_line, link_addresses } => {
                self.settle(Duration::ZERO)?;
                let from = from_line.unwrap_or(1);
                let outline = self.read(false)?;
                let outline = if link_addresses { self.outline(true)? } else { outline };
                let (text, note) = outline.portion(from);
                self.tab().notes.extend(note);
                Ok(self.describe(Some(&text)))
            }
            Tool::FindInPage { text, from_line } => {
                if text.trim().is_empty() {
                    return Err("There is nothing to look for.".into());
                }
                let (found, note) = self.read(false)?.find(&text, from_line.unwrap_or(1));
                self.tab().note(note);
                Ok(self.describe(Some(&found)))
            }
            Tool::Click { reference, x, y, action } => {
                let place = match (reference, x, y) {
                    (Some(reference), None, None) => self.locate(reference)?,
                    (None, Some(x), Some(y)) => {
                        let is_inside = (0.0..SIZE.width as f32).contains(&x)
                            && (0.0..SIZE.height as f32).contains(&y);
                        if !is_inside {
                            return Err(format!(
                                "A screenshot has {} by {} pixels, so this is outside.",
                                SIZE.width, SIZE.height
                            )
                            .into());
                        }
                        (x, y)
                    }
                    _ => return Err("Give either ref, or both x and y.".into()),
                };
                self.click(place, action)?;
                self.settle(REACTING)?;
                self.changes()
            }
            Tool::TypeText { reference, text, submit, append } => {
                self.type_text(reference, &text, submit, append)
            }
            Tool::ChooseOption { reference: Reference(number), options } => {
                let later = self.page().choose(number, &options);
                let reply = self.wait_for(&later, ANSWERING)?;
                if reply.what != "ok" {
                    return Err(refusal(number, &reply.what, &reply.text).into());
                }
                self.settle(REACTING)?;
                self.changes()
            }
            Tool::PressKey { key } => {
                if !self.page().press(&key) {
                    return Err("There is no such key. Names look like Enter, ArrowDown, a or \
                                Control+a."
                        .into());
                }
                self.settle(REACTING)?;
                self.changes()
            }
            Tool::Scroll(scroll) => self.scroll(scroll),
            Tool::GoTo { place } => self.go_to(place),
            Tool::WaitFor { text, seconds } => self.wait(text.as_deref(), seconds),
            Tool::TakeScreenshot {} => {
                self.settle(Duration::ZERO)?;
                let later = self.page().picture();
                let picture = self.wait_for(&later, PAINTING)?;
                let mut answer = self.describe(None);
                answer.picture = Some(BASE64_STANDARD.encode(picture));
                Ok(answer)
            }
            Tool::OpenPage { .. } | Tool::CloseTab {} | Tool::AnswerMessage { .. } => {
                unreachable!("these come first")
            }
        }
    }

    /// Opens a page in this tab, or in a new one.
    fn open(&mut self, address: &str, tab: Option<TabId>) -> Done {
        let url = parse_address(address, Search::default()).map_err(|error| error.to_string())?;
        if !self.opens_home() && leads_home(&url) {
            return Err(AT_HOME.into());
        }
        if tab.is_some() {
            let without_fragment = |url: &Url| url[..Position::AfterQuery].to_owned();
            let tab = self.tab();
            // A message box would keep the page from leaving.
            tab.message = None;
            let now = tab.page.address();
            let stays = url.fragment().is_some()
                && now.is_some_and(|now| without_fragment(&now) == without_fragment(&url));
            // What happened before has nothing to do with the new page.
            drop(tab.page.take_events());
            tab.page.load(url);
            tab.is_loading = !stays;
            tab.failure = None;
        } else {
            // Programs forget to close their tabs.
            if self.tabs.len() >= MOST_TABS
                && let Some(oldest) = self.tabs.iter().min_by_key(|tab| tab.used)
            {
                self.close_tab(oldest.id);
            }
            let page = self.engine.open(url, &self.surface, 1.0);
            let id = self.add_tab(page, None);
            self.bring_to_front(Some(id));
        }
        self.settle(REACTING)?;
        self.whole_page()
    }

    fn go_to(&mut self, place: Move) -> Done {
        let page = self.page();
        match place {
            Move::Back if !page.can_go_back() => return Err("This is the first page.".into()),
            Move::Forward if !page.can_go_forward() => return Err("This is the last page.".into()),
            Move::Back => page.go_back(),
            Move::Forward => page.go_forward(),
            Move::Reload => page.reload(),
        }
        let tab = self.tab();
        // The page may come back without loading, so there may be no other sign of it.
        tab.seen = None;
        tab.failure = None;
        tab.has_crashed = false;
        self.settle(REACTING)?;
        self.whole_page()
    }

    fn scroll(&mut self, Scroll { direction, reference }: Scroll) -> Done {
        let page = self.page();
        let later = match (reference, direction) {
            (Some(Reference(number)), _) => page.scroll_to(number),
            (None, Direction::Down) => page.scroll_by_page("down"),
            (None, Direction::Up) => page.scroll_by_page("up"),
            (None, Direction::Top) => page.scroll_by_page("top"),
            (None, Direction::Bottom) => page.scroll_by_page("bottom"),
        };
        let reply = self.wait_for(&later, ANSWERING)?;
        if reply.what != "ok" {
            let number = reference.map_or(0, |reference| reference.0);
            return Err(refusal(number, &reply.what, "").into());
        }
        if let [now, most] = reply.numbers[..] {
            let place = if most < 1.0 { 100.0 } else { (now / most * 100.0).clamp(0.0, 100.0) };
            self.tab().note(format!("Scrolled to {place:.0}% of the page."));
        }
        self.settle(REACTING)?;
        self.changes()
    }

    fn wait(&mut self, text: Option<&str>, seconds: Option<f32>) -> Done {
        let seconds = seconds.filter(|seconds| seconds.is_finite()).unwrap_or(10.0);
        let end = Instant::now() + Duration::from_secs_f32(seconds.clamp(0.0, MOST_WAITING));
        let Some(text) = text else {
            self.rest_until(end)?;
            return self.changes();
        };
        loop {
            if self.outline(false)?.contains(text) {
                return self.changes();
            }
            let now = Instant::now();
            if now >= end {
                self.tab().note("The text didn't appear.");
                let mut answer = self.changes()?;
                answer.failed = true;
                return Ok(answer);
            }
            self.rest_until(end.min(now + REST))?;
        }
    }

    fn type_text(&mut self, reference: Reference, text: &str, submit: bool, appends: bool) -> Done {
        let Reference(number) = reference;
        let later = self.page().prepare_field(number, text, appends);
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
                let page = self.page();
                if text.is_empty() && !appends {
                    page.press("Delete");
                }
                page.write(text);
                self.check_field(number, text)?
            }
            "done" => true,
            what => return Err(refusal(number, what, &reply.text).into()),
        };
        if submit && is_there {
            self.page().press("Enter");
        } else if submit {
            // It would send something that the agent didn't write.
            self.tab().note("So Enter was not pressed.");
        }
        self.settle(REACTING)?;
        self.changes()
    }

    /// Waits until a field has the text that was typed into it. Returns whether it does in the end.
    fn check_field(&mut self, number: u32, text: &str) -> Done<bool> {
        // The page reads the keys one after the other. But it could also change the field for ever.
        let end = Instant::now() + ANSWERING + Duration::from_millis(5) * text.len() as u32;
        loop {
            let later = self.page().value(number);
            let state = self.wait_for(&later, ANSWERING)?.what;
            match state.as_str() {
                "ok" => return Ok(true),
                "changing" if Instant::now() < end => {}
                "gone" => {
                    self.tab().note("The field is gone now.");
                    return Ok(false);
                }
                _ => {
                    self.tab().note("The field took the text differently. Look at it again.");
                    return Ok(false);
                }
            }
            self.rest_until(Instant::now() + Duration::from_millis(200))?;
        }
    }

    fn answer_message(&mut self, accept: bool, text: Option<String>) -> Done {
        let Some(mut message) = self.tab().message.take() else {
            return Err("There is no message box.".into());
        };
        match (&mut message, text) {
            (SimpleDialog::Prompt(prompt), Some(text)) => prompt.set_current_value(&text),
            (_, Some(_)) => self.tab().note("This message box takes no text, so it was left out."),
            _ => {}
        }
        match (message, accept) {
            // Such a box has no other button.
            (SimpleDialog::Alert(alert), _) => alert.confirm(),
            (message, true) => message.confirm(),
            (message, false) => message.dismiss(),
        }
        self.settle(REACTING)?;
        self.changes()
    }

    /// Finds out where an element is, after scrolling there.
    fn locate(&mut self, Reference(number): Reference) -> Done<(f32, f32)> {
        let later = self.page().locate(number, true);
        let reply = self.wait_for(&later, ANSWERING)?;
        if reply.what != "ok" {
            return Err(refusal(number, &reply.what, &reply.text).into());
        }
        // The page may move while the new place is drawn.
        self.rest_until(Instant::now() + Duration::from_millis(100))?;
        let later = self.page().locate(number, false);
        let reply = self.wait_for(&later, ANSWERING)?;
        match (reply.what.as_str(), &reply.numbers[..]) {
            ("ok", [x, y]) => Ok((*x as f32, *y as f32)),
            (what, _) => Err(refusal(number, what, &reply.text).into()),
        }
    }

    fn click(&mut self, place: (f32, f32), action: Action) -> Done<()> {
        self.page().pointer_moved(place);
        self.watcher.point(Some(place));
        // Menus can open under the pointer.
        self.rest_until(Instant::now() + Duration::from_millis(50))?;
        let presses = match action {
            Action::Hover => 0,
            Action::Click => 1,
            Action::DoubleClick => 2,
        };
        let page = self.page();
        for _ in 0..presses {
            page.mouse_button(MouseButton::Left, ElementState::Pressed, place);
            page.mouse_button(MouseButton::Left, ElementState::Released, place);
        }
        Ok(())
    }

    /// The tab that the agent uses at the moment. `go_on` stops the call if there is none any more.
    fn tab(&mut self) -> &mut Tab {
        let front = self.front;
        self.tabs.iter_mut().find(|tab| Some(tab.id) == front).expect("a call has a tab")
    }

    fn page(&self) -> &Page {
        self.front_page().expect("a call has a tab")
    }

    fn front_page(&self) -> Option<&Page> {
        self.tabs.iter().find(|tab| Some(tab.id) == self.front).map(|tab| &tab.page)
    }

    /// Shows this tab in place of the one in front. Only a page in front is drawn.
    fn bring_to_front(&mut self, tab: Option<TabId>) {
        if self.front != tab {
            self.front_page().inspect(|page| page.hide());
            self.front = tab;
            self.front_page().inspect(|page| page.show());
            self.is_unseen = tab.is_some();
            self.watcher.point(None);
        }
    }

    /// Goes on with a tab that the agent named.
    fn use_tab(&mut self, id: TabId) -> Done<()> {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return Err(format!(
                "{id} is not open. Only {MOST_TABS} tabs stay open, and the one that nobody used \
                 for the longest time closes first. Use open_page."
            )
            .into());
        };
        tab.used = Instant::now();
        self.bring_to_front(Some(id));
        Ok(())
    }

    fn add_tab(&mut self, page: Page, opener: Option<TabId>) -> TabId {
        page.resize(SIZE);
        page.hide();
        // 40 bits are too many to guess, and still short enough for an agent.
        let id = TabId(RandomState::new().hash_one(self.tabs.len()) >> 24);
        self.tabs.push(Tab::new(id, page, opener));
        id
    }

    fn close_tab(&mut self, id: TabId) {
        if self.front == Some(id) {
            self.front = None;
        }
        self.tabs.retain(|tab| tab.id != id);
    }

    /// Lets Servo work and takes in what happened. Returns whether there is something new to draw.
    fn take_events(&mut self) -> bool {
        self.engine.work();
        let front = self.front;
        let (mut opened, mut closed, mut new_frame) = (Vec::new(), Vec::new(), false);
        for tab in &mut self.tabs {
            for event in tab.page.take_events() {
                match event {
                    PageEvent::NewFrame => new_frame |= Some(tab.id) == front,
                    PageEvent::Opened(page) => opened.push((tab.id, page)),
                    PageEvent::Closed => closed.push((tab.id, tab.opener)),
                    event => tab.take_in(event),
                }
            }
        }
        for (opener, page) in opened {
            let is_full = self.tabs.len() >= MOST_TABS;
            let new = (!is_full).then(|| self.add_tab(page, Some(opener)));
            let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == opener) else { continue };
            match new {
                None => tab.note("The page wanted to open one more tab. Close some first."),
                // The agent only sees another tab if that comes from what it does right now.
                Some(new) if self.call.is_some() && front == Some(opener) => {
                    self.bring_to_front(Some(new));
                    self.tab().note(format!("This is a new tab. {opener} is still open."));
                }
                Some(new) => tab.note(format!("The page opened a new tab, {new}.")),
            }
        }
        for (id, opener) in closed {
            let was_in_front = self.front == Some(id);
            self.close_tab(id);
            let opener = opener.filter(|opener| self.tabs.iter().any(|tab| tab.id == *opener));
            if was_in_front && opener.is_some() {
                self.bring_to_front(opener);
                self.tab().note(format!("{id} closed itself. It came from this tab."));
            }
        }
        new_frame
    }

    /// Goes on for a moment.
    fn go_on(&mut self) -> Done<()> {
        if self.looked.elapsed() >= LOOKING {
            self.look_at_rights();
        }
        self.refuse()?;
        let is_new = self.take_events();
        self.is_unseen |= is_new;
        if self.shown.elapsed() >= SHOWING {
            self.show_page();
        }
        if is_new {
            // This does nothing if the picture is already there.
            self.front_page().inspect(|page| page.paint());
        }
        if self.front.is_none() {
            return Err("The page closed its tab.".into());
        }
        if self.call.as_ref().is_some_and(|call| !self.line.is_wanted(call)) {
            return Err(Stop::Unwanted);
        }
        self.watcher.wait(Some(Duration::from_millis(16)));
        Ok(())
    }

    fn rest_until(&mut self, end: Instant) -> Done<()> {
        while Instant::now() < end {
            self.go_on()?;
        }
        Ok(())
    }

    /// Goes on for at least `shortest`, until the page is there and has come to rest.
    fn settle(&mut self, shortest: Duration) -> Done<()> {
        let start = Instant::now();
        let mut loaded = None;
        loop {
            self.go_on()?;
            let tab = self.tab();
            if tab.message.is_some() || tab.has_crashed {
                return Ok(());
            }
            if tab.is_loading {
                loaded = None;
                if start.elapsed() > LOADING {
                    tab.note("The page is still loading. This is what is there so far.");
                    return Ok(());
                }
                continue;
            }
            let loaded = loaded.get_or_insert_with(Instant::now);
            let rests =
                tab.failure.is_some() || tab.active.elapsed() > REST || loaded.elapsed() > RESTLESS;
            if start.elapsed() > shortest && rests {
                return Ok(());
            }
        }
    }

    fn wait_for<T: 'static>(&mut self, later: &Later<T>, most: Duration) -> Done<T> {
        let end = Instant::now() + most;
        while Instant::now() < end {
            match later.take() {
                Some(Ok(answer)) => return Ok(answer),
                Some(Err(NoAnswer)) => {
                    return Err("The page changed just now. Read it again.".into());
                }
                None => {}
            }
            if self.tab().message.is_some() || self.tab().has_crashed {
                return Err(Stop::Look);
            }
            self.go_on()?;
        }
        Err("The page doesn't answer. It may be busy or stuck. Wait for it, or use open_page \
             without a tab."
            .into())
    }

    fn outline(&mut self, with_addresses: bool) -> Done<Outline> {
        let next = self.next;
        if self.tab().failure.is_some() {
            return Err(Stop::Look);
        }
        let later = self.page().read(next, with_addresses);
        let reading = self.wait_for(&later, ANSWERING)?;
        self.next = reading.next;
        Ok(Outline::new(&reading.text))
    }

    /// Reads the page and remembers it as what the agent has seen.
    fn read(&mut self, with_addresses: bool) -> Done<Outline> {
        let outline = self.outline(with_addresses)?;
        let tab = self.tab();
        tab.seen = Some((tab.visits, outline.clone()));
        Ok(outline)
    }

    fn whole_page(&mut self) -> Done {
        let outline = self.read(false)?;
        let (text, note) = outline.portion(1);
        let tab = self.tab();
        tab.notes.extend(note);
        tab.title.clear();
        tab.place.clear();
        Ok(self.describe(Some(&text)))
    }

    /// Tells the agent what is different from what it saw last.
    fn changes(&mut self) -> Done {
        if self.tab().message.is_some() || self.tab().has_crashed {
            return Err(Stop::Look);
        }
        let visits = self.tab().visits;
        let Some((_, before)) = self.tab().seen.take().filter(|(visit, _)| *visit == visits) else {
            return self.whole_page();
        };
        let (text, note) = self.read(false)?.news(&before);
        let tab = self.tab();
        tab.note(if text.is_empty() && note.is_none() {
            "The text of the page is the same as before.".to_owned()
        } else {
            "Only the new lines are shown.".to_owned()
        });
        tab.notes.extend(note);
        Ok(self.describe(Some(&text)))
    }

    /// Words an answer. Everything that a website decides goes between the marks.
    fn describe(&mut self, text: Option<&str>) -> Answer {
        let tab = self.tab();
        let mut notes = std::mem::take(&mut tab.notes);
        let mut inside = Vec::new();
        let mut failed = false;
        // A website chooses its address too, so it could hide words for the agent in there.
        let place = match &tab.failure {
            Some((address, _)) => Some(shown(address)),
            None => tab.page.address().map(|address| shown(&address)),
        };
        if let Some(place) = place.filter(|place| tab.failure.is_some() || *place != tab.place) {
            inside.push(format!("Address: {place}"));
            tab.place = place;
        }
        let title = tab.page.title().unwrap_or_default();
        let title: String = title.chars().take(MOST_TITLE).collect();
        if tab.failure.is_none() && text.is_some() && tab.title != title {
            inside.push(format!("Title: {}", clean(&title)));
            tab.title = title;
        }
        if let Some((address, why)) = &tab.failure {
            failed = true;
            notes.push(explain(address, *why));
        } else if tab.has_crashed {
            failed = true;
            notes.push("The page crashed. Use go_to with reload to try again.".to_owned());
        }
        if let Some(message) = &tab.message {
            let kind = match message {
                SimpleDialog::Alert(_) => "message box",
                SimpleDialog::Confirm(_) => "question with OK and Cancel",
                SimpleDialog::Prompt(_) => "question that takes a text",
            };
            notes.push(format!("The page shows a {kind} and waits. Use answer_message."));
            inside.push(format!("[{kind}: {}]", clean(message.message())));
        }
        let files = std::mem::take(&mut tab.files);
        if !files.is_empty() {
            notes.push("The website sent a file. Hedgewren doesn't save files for agents.".into());
            inside.extend(files.iter().map(|name| format!("[file: {}]", clean(name))));
        }
        inside.extend(text.filter(|text| !text.is_empty()).map(str::to_owned));

        let mut parts = vec![format!("Tab: {}", tab.id)];
        if !inside.is_empty() {
            parts.push(page_block(&inside.join("\n")));
        }
        parts.extend(notes);
        Answer { text: parts.join("\n"), picture: None, failed }
    }
}

const AT_HOME: &str = "This address belongs to the person's own computer or network, which stays \
                       closed to agents. The person can change that in the settings of Hedgewren, \
                       under Agent.";
const TURNED_OFF: &str = "The person turned agents off in the settings of Hedgewren, under Agent, so \
                          all tabs are closed. Don't try again unless they ask you to.";
const STOPPED: &str = "The person stopped you and closed all tabs. Tell them how far you got, and \
                       don't go on unless they ask you to.";
const ONLY_READS: &str = "The person lets agents only read pages, not click, type or answer. They can \
                          change that in the settings of Hedgewren, under Agent.";

/// A text of a website without hidden letters, and not endless.
fn clean(text: &str) -> String {
    Outline::new(text).portion(1).0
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
        Failure::Blocked => "This page is on the lists of ads and trackers, so it stays closed.",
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
