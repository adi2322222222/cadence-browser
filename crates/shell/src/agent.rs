//! Lets an AI agent use the browser, without a window.
//!
//! The program of the agent starts Hedgewren and talks to it through its input and output, so no
//! website and no other program can join in. The agent gets a browser of its own: it never sees the
//! bookmarks, settings, cookies or clipboard of the person. Every protection for websites holds here
//! too, because the pages go through the same engine and the same rules.

use std::fs::File;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hedgewren_agent::{
    Action, Answer, Call, Direction, Incoming, Move, Outline, Reference, Scroll, TabAction, Tool,
    page_block,
};
use hedgewren_core::{Position, Search, Tabs, Url, parse_address};
use hedgewren_engine::{
    Control, ControlId, Engine, EventLoopWaker, Failure, Later, NoAnswer, Page, PageEvent,
    SimpleDialog, Surface, leads_home,
};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

use crate::check::Waker;
use crate::{rules, window};

const SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 800);
const MOST_TABS: usize = 10;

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

/// Works for the agent until it closes the input. Pages of this computer and the home network open
/// only if `allow_local`.
pub fn run(allow_local: bool, folder: &Path) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (waker, wakeups) = Waker::new();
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
    if !allow_local {
        engine.close_home();
    }
    let mut browser = Browser {
        tabs: Tabs::new(Tab::default()),
        engine,
        surface,
        wakeups,
        line,
        call: None,
        next: 1,
        allow_local,
    };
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
    tabs: Tabs<Tab>,
    engine: Engine,
    surface: Surface,
    wakeups: Receiver<()>,
    line: Arc<Line>,
    /// The number of the call that the browser works on.
    call: Option<String>,
    /// The number of the next new element, in whatever page. So a reference to something in a page
    /// that is gone never means something else in the next page.
    next: u32,
    allow_local: bool,
}

/// What the browser knows about a tab.
struct Tab {
    page: Option<Page>,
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
}

impl Default for Tab {
    fn default() -> Self {
        Self {
            page: None,
            is_loading: false,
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
        }
    }
}

impl Tab {
    fn address(&self) -> Option<Url> {
        self.page.as_ref()?.address()
    }

    fn note(&mut self, note: &str) {
        self.notes.push(note.to_owned());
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
                self.files.push(download.name.clone());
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
        let mut is_hidden = false;
        while !self.line.ended.load(Ordering::Relaxed) {
            if let Ok(call) = calls.try_recv() {
                if std::mem::take(&mut is_hidden) {
                    self.with_page(Page::show);
                }
                self.serve(call);
                last_call = Instant::now();
                continue;
            }
            // Pages go on working, but nothing is drawn, so animations stand still.
            self.take_events();
            if is_hidden {
                let _ = self.wakeups.recv();
            } else if let Some(left) = IDLE.checked_sub(last_call.elapsed()) {
                let _ = self.wakeups.recv_timeout(left);
            } else {
                self.with_page(Page::hide);
                is_hidden = true;
            }
        }
    }

    fn serve(&mut self, call: Call) {
        let id = call.id.to_string();
        if !self.line.is_wanted(&id) {
            return;
        }
        self.call = Some(id.clone());
        let failed = |text| Answer { text, picture: None, failed: true };
        let answer = match call.tool.clone() {
            Err(wrong) => failed(wrong),
            Ok(tool) => match self.use_tool(tool) {
                Ok(answer) => answer,
                Err(Stop::Because(reason)) => failed(reason),
                Err(Stop::Look) => self.describe(None),
                Err(Stop::Unwanted) => return,
            },
        };
        if self.line.stop_waiting(&id) {
            self.line.send(&hedgewren_agent::answer(&call, answer));
        }
    }

    fn use_tool(&mut self, tool: Tool) -> Done {
        if let Tool::AnswerMessage { accept, text } = tool {
            return self.answer_message(accept, text);
        }
        if let Tool::Tabs { action, tab } = tool {
            return self.use_tabs(action, tab);
        }
        if let Tool::OpenPage { address, new_tab } = tool {
            return self.open(&address, new_tab);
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
            Tool::FindInPage { text } => {
                if text.trim().is_empty() {
                    return Err("There is nothing to look for.".into());
                }
                let (found, total) = self.read(false)?.find(&text);
                self.tab().notes.push(match total {
                    0 => "No line has this text.".to_owned(),
                    1 => "1 line has this text.".to_owned(),
                    total => format!("{total} lines have this text."),
                });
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
                let later = self.page()?.choose(number, &options);
                let reply = self.wait_for(&later, ANSWERING)?;
                if reply.what != "ok" {
                    return Err(refusal(number, &reply.what, &reply.text).into());
                }
                self.settle(REACTING)?;
                self.changes()
            }
            Tool::PressKey { key } => {
                if !self.page()?.press(&key) {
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
                let later = self.page()?.picture();
                let picture = self.wait_for(&later, PAINTING)?;
                let mut answer = self.describe(None);
                answer.picture = Some(BASE64_STANDARD.encode(picture));
                Ok(answer)
            }
            Tool::OpenPage { .. } | Tool::Tabs { .. } | Tool::AnswerMessage { .. } => {
                unreachable!("these come first")
            }
        }
    }

    fn open(&mut self, address: &str, new_tab: bool) -> Done {
        let url = parse_address(address, Search::default()).map_err(|error| error.to_string())?;
        if !self.allow_local && leads_home(&url) {
            return Err(AT_HOME.into());
        }
        if new_tab && self.tab().page.is_some() {
            if self.tabs.len() == MOST_TABS {
                return Err(format!("{MOST_TABS} tabs are open. Close one first.").into());
            }
            self.with_page(Page::hide);
            self.tabs.open_last(Tab::default());
        }
        let without_fragment = |url: &Url| url[..Position::AfterQuery].to_owned();
        let tab = self.tabs.front_mut().expect("there is always a tab");
        // A message box would keep the page from leaving.
        tab.message = None;
        let stays = url.fragment().is_some()
            && tab.address().is_some_and(|now| without_fragment(&now) == without_fragment(&url));
        if let Some(page) = &tab.page {
            // What happened before has nothing to do with the new page.
            drop(page.take_events());
            page.load(url);
        } else {
            let page = self.engine.open(url, &self.surface, 1.0);
            page.resize(SIZE);
            page.show();
            tab.page = Some(page);
        }
        tab.is_loading = !stays;
        tab.failure = None;
        self.settle(REACTING)?;
        self.whole_page()
    }

    fn go_to(&mut self, place: Move) -> Done {
        let page = self.page()?;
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
        let page = self.page()?;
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
            self.tab().notes.push(format!("Scrolled to {place:.0}% of the page."));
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
        let later = self.page()?.prepare_field(number, text, appends);
        let reply = self.wait_for(&later, ANSWERING)?;
        match reply.what.as_str() {
            "ready" => {
                if reply.text == "input" && text.contains('\n') {
                    return Err(
                        "This field has only one line. Leave out the line breaks, and use \
                                submit to press Enter."
                            .into(),
                    );
                }
                let page = self.page()?;
                if text.is_empty() && !appends {
                    page.press("Delete");
                }
                page.write(text);
                self.check_field(number, text)?;
            }
            "done" => {}
            what => return Err(refusal(number, what, &reply.text).into()),
        }
        if submit {
            self.page()?.press("Enter");
        }
        self.settle(REACTING)?;
        self.changes()
    }

    /// Waits until a field has the text that was typed into it.
    fn check_field(&mut self, number: u32, text: &str) -> Done<()> {
        let mut before = None;
        loop {
            let later = self.page()?.value(number);
            let value = self.wait_for(&later, ANSWERING)?;
            if value.what != "ok" {
                self.tab().note("The field is gone now.");
                return Ok(());
            }
            let is_there = match value.numbers[..] {
                // The page only says how long a password is.
                [length] => length >= text.encode_utf16().count() as f64,
                _ => value.text.contains(&text.replace('\r', "")),
            };
            if is_there {
                return Ok(());
            }
            // The page reads the keys one after the other. Once nothing changes, it is done.
            if before.replace(value.clone()) == Some(value) {
                self.tab().note("The field took the text differently. Look at it again.");
                return Ok(());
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

    fn use_tabs(&mut self, action: TabAction, tab: Option<usize>) -> Done {
        let index = match (action, tab) {
            (TabAction::List, _) => None,
            (_, Some(number)) if (1..=self.tabs.len()).contains(&number) => Some(number - 1),
            _ => return Err(format!("Give a tab from 1 to {}.", self.tabs.len()).into()),
        };
        if let Some(index) = index {
            self.with_page(Page::hide);
            if action == TabAction::Switch {
                self.tabs.select(index);
            } else {
                drop(self.tabs.close(index));
                if self.tabs.is_empty() {
                    self.tabs.open(Tab::default());
                }
            }
            self.with_page(Page::show);
        }
        let list: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let front = if index == self.tabs.front_index() { " (in front)" } else { "" };
                let title = tab.page.as_ref().and_then(Page::title).unwrap_or_default();
                let address = tab.address().map(|url| shown(&url)).unwrap_or("empty".to_owned());
                format!("{}{front}: {title} {address}", index + 1)
            })
            .collect();
        Ok(Answer { text: page_block(&list.join("\n")), ..Answer::default() })
    }

    /// Finds out where an element is, after scrolling there.
    fn locate(&mut self, Reference(number): Reference) -> Done<(f32, f32)> {
        let later = self.page()?.locate(number, true);
        let reply = self.wait_for(&later, ANSWERING)?;
        if reply.what != "ok" {
            return Err(refusal(number, &reply.what, &reply.text).into());
        }
        // The page may move while the new place is drawn.
        self.rest_until(Instant::now() + Duration::from_millis(100))?;
        let later = self.page()?.locate(number, false);
        let reply = self.wait_for(&later, ANSWERING)?;
        match (reply.what.as_str(), &reply.numbers[..]) {
            ("ok", [x, y]) => Ok((*x as f32, *y as f32)),
            (what, _) => Err(refusal(number, what, &reply.text).into()),
        }
    }

    fn click(&mut self, place: (f32, f32), action: Action) -> Done<()> {
        self.page()?.pointer_moved(place);
        // Menus can open under the pointer.
        self.rest_until(Instant::now() + Duration::from_millis(50))?;
        let presses = match action {
            Action::Hover => 0,
            Action::Click => 1,
            Action::DoubleClick => 2,
        };
        let page = self.page()?;
        for _ in 0..presses {
            page.mouse_button(MouseButton::Left, ElementState::Pressed, place);
            page.mouse_button(MouseButton::Left, ElementState::Released, place);
        }
        Ok(())
    }

    /// The tab in front.
    fn tab(&mut self) -> &mut Tab {
        self.tabs.front_mut().expect("there is always a tab")
    }

    /// The page in front, if there is one that the agent can use.
    fn page(&self) -> Done<&Page> {
        let tab = self.tabs.front().expect("there is always a tab");
        let Some(page) = &tab.page else {
            return Err("No page is open. Use open_page first.".into());
        };
        Ok(page)
    }

    fn with_page(&self, act: impl FnOnce(&Page)) {
        if let Some(page) = self.tabs.front().and_then(|tab| tab.page.as_ref()) {
            act(page);
        }
    }

    /// Lets Servo work and takes in what happened. Returns whether there is something new to draw.
    fn take_events(&mut self) -> bool {
        self.engine.work();
        let front = self.tabs.front_index();
        let (mut opened, mut closed, mut new_frame) = (Vec::new(), Vec::new(), false);
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let events = tab.page.as_ref().map(Page::take_events).unwrap_or_default();
            for event in events {
                match event {
                    PageEvent::NewFrame => new_frame |= index == front,
                    PageEvent::Opened(page) => opened.push(page),
                    PageEvent::Closed => closed.push(index),
                    event => tab.take_in(event),
                }
            }
        }
        if !opened.is_empty() || !closed.is_empty() {
            self.with_page(Page::hide);
            for index in closed.into_iter().rev() {
                drop(self.tabs.close(index));
                if self.tabs.is_empty() {
                    self.tabs.open(Tab::default());
                }
                self.tab().note("The page closed its tab.");
            }
            for page in opened {
                if self.tabs.len() == MOST_TABS {
                    self.tab().note("The page wanted to open one more tab. Close some first.");
                    continue;
                }
                page.resize(SIZE);
                self.tabs.open(Tab { page: Some(page), is_loading: true, ..Tab::default() });
                let number = self.tabs.front_index() + 1;
                self.tab().notes.push(format!("This is a new tab, number {number}."));
            }
            self.with_page(Page::show);
        }
        new_frame
    }

    /// Goes on for a moment.
    fn go_on(&mut self) -> Done<()> {
        if self.take_events() {
            self.with_page(Page::paint);
        }
        if self.call.as_ref().is_some_and(|call| !self.line.is_wanted(call)) {
            return Err(Stop::Unwanted);
        }
        let _ = self.wakeups.recv_timeout(Duration::from_millis(16));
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
            if tab.message.is_some() || tab.page.is_none() || tab.has_crashed {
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
        Err("The page doesn't answer. It may be busy or stuck. Wait for it, or open another \
             one."
            .into())
    }

    fn outline(&mut self, with_addresses: bool) -> Done<Outline> {
        let next = self.next;
        if self.tab().failure.is_some() {
            return Err(Stop::Look);
        }
        let later = self.page()?.read(next, with_addresses);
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
        tab.notes.push(if text.is_empty() && note.is_none() {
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
            inside.push(format!("[{kind}: {}]", Outline::new(message.message()).portion(1).0));
        }
        let files = std::mem::take(&mut tab.files);
        if !files.is_empty() {
            notes.push("The website sent a file. Hedgewren doesn't save files for agents.".into());
            inside.extend(files.iter().map(|name| format!("[file: {name}]")));
        }
        inside.extend(text.filter(|text| !text.is_empty()).map(str::to_owned));

        let mut parts = Vec::new();
        if tab.failure.is_none()
            && let Some(address) = tab.address()
        {
            parts.push(format!("Address: {}", shown(&address)));
            let title = tab.page.as_ref().and_then(Page::title).unwrap_or_default();
            if text.is_some() && tab.title != title {
                inside.insert(0, format!("Title: {}", Outline::new(&title).portion(1).0));
                tab.title = title;
            }
        }
        if !inside.is_empty() {
            parts.push(page_block(&inside.join("\n")));
        }
        parts.extend(notes);
        Answer { text: parts.join("\n"), picture: None, failed }
    }
}

const AT_HOME: &str = "This address belongs to the person's own computer or network, which stays \
                       closed to agents. The person can change that by starting Hedgewren with \
                       --agent --allow-local.";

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
    format!("{} didn't open. {what}", shown(address))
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
    if text.is_empty() { explained } else { format!("{explained}\n{}", page_block(text)) }
}
