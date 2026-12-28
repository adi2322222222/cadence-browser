//! Measures what Hedgewren takes from the computer, and which tab it is for. The page about it is in
//! `developer_page.rs`.
//!
//! It works only while someone looks, and on a thread of its own, because the system takes a few
//! milliseconds for each page process.

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_agent::TabId;
use hedgewren_core::site;
use hedgewren_engine::{
    Engine, EventLoopWaker, OwnParts, PageId, Parts, Running, ask_for_parts, running,
};
use hedgewren_sandbox::{Usage, usage};

use crate::icon::Icon;
use crate::tab::Tab;

/// How old the numbers get.
pub const EVERY: Duration = Duration::from_secs(2);
/// How soon the second numbers come. How much a program works shows only between two of them.
const FIRST: Duration = Duration::from_millis(500);
/// How old it gets what a page uses its memory for. The page has to count that itself.
const PARTS_EVERY: Duration = Duration::from_secs(10);
/// A page that hasn't said anything after this is busy.
const PATIENCE: Duration = Duration::from_secs(3);

enum News {
    /// All programs of Hedgewren, and when they were measured.
    Measured(Vec<Program>, Instant),
    Parts(u64, Option<Parts>),
    OwnParts(OwnParts),
}

#[derive(Clone, Debug)]
struct Program {
    who: Who,
    process: u32,
    usage: Usage,
}

#[derive(Clone, Debug)]
enum Who {
    /// The window, the network and everything else that isn't a page.
    Browser,
    /// The connection of a hidden window to the Tor network.
    Relay,
    Pages(Running),
}

/// What a row is about, also after others came or went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Browser,
    Page(PageId),
    /// Pages whose tab is closed, but whose program is still there.
    Closed,
}

/// Where someone gets to the page of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Nowhere,
    Tab(usize),
    /// A page that an agent opened beside the tabs. It has a name only if someone can watch it.
    Clean(Option<TabId>),
}

/// A tab, a page of an agent, or the browser itself.
#[derive(Clone)]
pub struct Row {
    pub key: Key,
    pub place: Place,
    pub name: String,
    pub icon: Option<Icon>,
    /// In bytes.
    pub memory: u64,
    /// The share of all processors together, from 0 to 1. It isn't known at first.
    pub work: Option<f32>,
    pub members: Vec<Member>,
    /// Other tabs whose pages run in the same programs.
    pub shares_with: Vec<String>,
}

/// One program behind a row.
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub role: Role,
    pub memory: u64,
    /// For the question what it uses its memory for.
    number: Option<u64>,
    work: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// The page that the tab shows, or the browser.
    Front,
    /// A page of another website inside it, or another program of the browser.
    Inside,
    /// A page that was in the tab before. It is kept, so that going back is fast.
    Earlier,
}

/// What a row uses its memory for: names and bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Split {
    pub parts: Vec<(&'static str, u64)>,
    /// Whether some pages were too busy to say.
    pub is_busy: bool,
}

/// An open tab, or a page of an agent.
struct Shown<'a> {
    tab: &'a Tab,
    place: Place,
}

pub struct Meter {
    waker: Box<dyn EventLoopWaker>,
    sender: Sender<News>,
    news: Receiver<News>,
    /// Whether someone looks at the numbers since the last [`Meter::arrange`].
    is_seen: Cell<bool>,
    /// The row that shows more.
    pub open: Cell<Option<Key>>,
    /// Whether the rows have to stay where they are, because someone points at them.
    pub is_held: Cell<bool>,
    is_measuring: bool,
    programs: Vec<Program>,
    /// How much each program works, by the number that the system gave it.
    work: HashMap<u32, f32>,
    measured: Option<Instant>,
    /// Whether there was more than one measurement since someone looks.
    has_work: bool,
    rows: Vec<Row>,
    pub asleep: usize,
    /// What pages said, and when they were asked, by [`Running::number`].
    parts: RefCell<HashMap<u64, Asked<Parts>>>,
    own_parts: Asked<OwnParts>,
}

#[derive(Clone, Copy)]
struct Asked<T> {
    at: Option<Instant>,
    is_waiting: bool,
    /// The last answer. `None` in it means that the page was too busy.
    answer: Option<Option<T>>,
}

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self { at: None, is_waiting: false, answer: None }
    }
}

impl<T: Copy> Asked<T> {
    /// Whether it is time to ask again. Then the caller has to do that.
    fn is_due(&mut self, now: Instant) -> bool {
        let is_due = !self.is_waiting && self.at.is_none_or(|at| now >= at + PARTS_EVERY);
        if is_due {
            *self = Self { at: Some(now), is_waiting: true, ..*self };
        }
        is_due
    }

    fn take(&mut self, answer: Option<T>) {
        (self.is_waiting, self.answer) = (false, Some(answer));
    }

    /// The last answer, or `None` if nobody knows it yet.
    fn answer(&self, now: Instant) -> Option<Option<T>> {
        let is_late = self.is_waiting && self.at.is_some_and(|at| now >= at + PATIENCE);
        self.answer.or(is_late.then_some(None))
    }
}

impl Meter {
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let (sender, news) = channel();
        Self {
            waker,
            sender,
            news,
            is_seen: Cell::new(false),
            open: Cell::new(None),
            is_held: Cell::new(false),
            is_measuring: false,
            programs: Vec::new(),
            work: HashMap::new(),
            measured: None,
            has_work: false,
            rows: Vec::new(),
            asleep: 0,
            parts: RefCell::default(),
            own_parts: Asked::default(),
        }
    }

    /// The page shows the numbers. Without this, nothing is measured.
    pub fn look(&self) {
        self.is_seen.set(true);
    }

    /// Takes in what the other threads found out. Returns whether there is something new.
    pub fn work(&mut self) -> bool {
        let mut has_news = false;
        while let Ok(news) = self.news.try_recv() {
            has_news = true;
            match news {
                News::Measured(programs, time) => self.take(programs, time),
                News::Parts(number, parts) => {
                    self.parts.borrow_mut().entry(number).or_default().take(parts);
                }
                News::OwnParts(parts) => self.own_parts.take(Some(parts)),
            }
        }
        has_news
    }

    fn take(&mut self, programs: Vec<Program>, time: Instant) {
        let passed = self.measured.map(|before| time.saturating_duration_since(before));
        let processors = thread::available_parallelism().map_or(1, usize::from);
        let before: HashMap<_, _> =
            self.programs.iter().map(|program| (program.process, program.usage.work)).collect();
        self.work.clear();
        self.has_work = passed.is_some();
        for (program, passed) in programs.iter().zip(passed.into_iter().cycle()) {
            if let Some(before) = before.get(&program.process) {
                let work = share(program.usage.work.saturating_sub(*before), passed, processors);
                self.work.insert(program.process, work);
            }
        }
        let is_there = |number: &u64| {
            let is_it = |who: &Who| matches!(who, Who::Pages(pages) if pages.number == *number);
            programs.iter().any(|program| is_it(&program.who))
        };
        self.parts.borrow_mut().retain(|number, _| is_there(number));
        self.programs = programs;
        self.measured = Some(time);
        self.is_measuring = false;
    }

    /// Has to run after each time that the window is laid out. If someone saw the numbers there, this
    /// gets new ones when they are due. Returns when the window has to be laid out again for that.
    pub fn go_on(&mut self, engine: &Engine, relay: Option<u32>) -> Option<Instant> {
        if !self.is_seen.take() {
            // Later, the old numbers would say nothing about the time in between.
            if !self.is_measuring {
                (self.measured, self.has_work) = (None, false);
                self.programs.clear();
                self.rows.clear();
            }
            self.open.set(None);
            return None;
        }
        let now = Instant::now();
        self.ask_for_parts(engine, now);
        if self.is_measuring {
            return None;
        }
        let pause = if self.has_work { EVERY } else { FIRST };
        if let Some(due) = self.measured.map(|time| time + pause).filter(|due| *due > now) {
            return Some(due);
        }
        self.is_measuring = true;
        let (sender, waker) = (self.sender.clone(), self.waker.clone_box());
        let measure = move || {
            let programs = measure(relay);
            // Nobody listens any more once the window is closed.
            let _ = sender.send(News::Measured(programs, Instant::now()));
            waker.wake();
        };
        if thread::Builder::new().name("Meter".into()).spawn(measure).is_err() {
            self.is_measuring = false;
        }
        None
    }

    /// Asks the programs behind the open row what they use their memory for.
    fn ask_for_parts(&mut self, engine: &Engine, now: Instant) {
        let Some(row) = self.rows.iter().find(|row| Some(row.key) == self.open.get()) else {
            return;
        };
        if row.key == Key::Browser {
            if self.own_parts.is_due(now) {
                let (sender, waker) = (self.sender.clone(), self.waker.clone_box());
                engine.ask_for_own_parts(move |parts| {
                    let _ = sender.send(News::OwnParts(parts));
                    waker.wake();
                });
            }
            return;
        }
        let mut parts = self.parts.borrow_mut();
        for number in row.members.iter().filter_map(|member| member.number) {
            if parts.entry(number).or_default().is_due(now) {
                let (sender, waker) = (self.sender.clone(), self.waker.clone_box());
                ask_for_parts(number, move |parts| {
                    let _ = sender.send(News::Parts(number, parts));
                    waker.wake();
                });
            }
        }
    }

    /// Finds out which numbers belong to which tab. `clean` are the pages of an agent, each with its
    /// name if someone can watch it.
    pub fn arrange<'a>(
        &mut self,
        tabs: impl Iterator<Item = &'a Tab>,
        clean: impl Iterator<Item = (&'a Tab, Option<TabId>)>,
    ) {
        self.asleep = 0;
        let mut shown = Vec::new();
        for (index, tab) in tabs.enumerate() {
            self.asleep += usize::from(tab.is_asleep());
            shown.push(Shown { tab, place: Place::Tab(index) });
        }
        shown.extend(clean.map(|(tab, name)| Shown { tab, place: Place::Clean(name) }));
        let before: Vec<_> = self.rows.iter().map(|row| row.key).collect();
        let mut rows: Vec<Row> = Vec::new();
        for program in &self.programs {
            let (mut row, member) = self.place(program, &shown);
            let place = match rows.iter().position(|other| other.key == row.key) {
                Some(place) => place,
                None => {
                    if row.key == Key::Closed {
                        row.name = "Closed pages".to_owned();
                    }
                    rows.push(row);
                    rows.len() - 1
                }
            };
            let row = &mut rows[place];
            row.memory += member.memory;
            row.work = match (row.work, member.work) {
                (Some(one), Some(other)) => Some(one + other),
                (one, other) => one.or(other),
            };
            row.members.push(member);
        }
        for row in &mut rows {
            row.members.sort_by_key(|member| (member.role, Reverse(member.memory)));
        }
        rows.sort_by_key(|row| Reverse(row.memory));
        if self.is_held.get() {
            // New ones come last. Sorting keeps the order of those.
            let place = |row: &Row| before.iter().position(|key| *key == row.key);
            rows.sort_by_key(|row| place(row).unwrap_or(usize::MAX));
        }
        self.rows = rows;
    }

    /// The row that a program belongs to, still without its numbers, and what it adds to that.
    fn place(&self, program: &Program, shown: &[Shown]) -> (Row, Member) {
        let mut row = Row {
            key: Key::Browser,
            place: Place::Nowhere,
            name: format!("{} itself", hedgewren_core::NAME),
            icon: None,
            memory: 0,
            work: None,
            members: Vec::new(),
            shares_with: Vec::new(),
        };
        let mut member = Member {
            name: "The window, the network and everything that pages share".to_owned(),
            role: Role::Front,
            memory: program.usage.memory,
            number: None,
            work: self.work.get(&program.process).copied(),
        };
        let pages = match &program.who {
            Who::Browser => return (row, member),
            Who::Relay => {
                member.name = "The connection to the Tor network".to_owned();
                member.role = Role::Inside;
                return (row, member);
            }
            Who::Pages(pages) => pages,
        };
        member.number = Some(pages.number);
        member.name = pages.site.clone().unwrap_or_else(|| "Pages without an address".to_owned());
        let is_in =
            |shown: &&Shown| shown.tab.page.as_ref().is_some_and(|page| page.runs_in(pages));
        let is_front = |shown: &Shown| {
            let address = shown.tab.page_address();
            pages.fills_tab && address.as_ref().and_then(site) == pages.site.as_deref()
        };
        let homes: Vec<_> = shown.iter().filter(is_in).collect();
        let home = homes.iter().find(|shown| is_front(shown)).or(homes.first());
        let page = home.and_then(|shown| Some((shown, shown.tab.page.as_ref()?)));
        let Some((home, page)) = page else {
            row.key = Key::Closed;
            member.role = Role::Earlier;
            return (row, member);
        };
        member.role = match pages.fills_tab {
            _ if is_front(home) => Role::Front,
            true => Role::Earlier,
            false => Role::Inside,
        };
        row.key = Key::Page(page.id());
        row.place = home.place;
        row.name = home.tab.label();
        row.icon = home.tab.icon().cloned();
        let others = homes.iter().filter(|other| other.place != home.place);
        row.shares_with = others.map(|other| other.tab.label()).collect();
        (row, member)
    }

    /// The largest first.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The memory and the work of everything together.
    pub fn total(&self) -> (u64, Option<f32>) {
        let memory = self.rows.iter().map(|row| row.memory).sum();
        let work = self.has_work.then(|| self.rows.iter().filter_map(|row| row.work).sum());
        (memory, work)
    }

    /// What a row uses its memory for, or `None` if nobody has said that yet.
    pub fn split(&self, row: &Row) -> Option<Split> {
        let now = Instant::now();
        if row.key == Key::Browser {
            let parts = self.own_parts.answer(now)?;
            return Some(own_split(parts, row.memory));
        }
        let all = self.parts.borrow();
        let answers = row.members.iter().filter_map(|member| member.number);
        let answers = answers.map(|number| all.get(&number)?.answer(now));
        page_split(&answers.collect::<Option<Vec<_>>>()?, row.memory)
    }
}

/// Measures all programs of this window.
fn measure(relay: Option<u32>) -> Vec<Program> {
    let own = [(Who::Browser, std::process::id())].into_iter();
    let relay = relay.map(|process| (Who::Relay, process));
    let pages = running().into_iter().map(|pages| {
        let process = pages.process;
        (Who::Pages(pages), process)
    });
    let all = own.chain(relay).chain(pages);
    // One that ended in the meantime takes nothing any more.
    all.filter_map(|(who, process)| Some(Program { who, process, usage: usage(process)? }))
        .collect()
}

/// The share that `work` is of what all processors can do in the time that `passed`.
fn share(work: Duration, passed: Duration, processors: usize) -> f32 {
    let all = passed.as_secs_f32() * processors.max(1) as f32;
    if all > 0.0 { (work.as_secs_f32() / all).min(1.0) } else { 0.0 }
}

fn own_split(parts: Option<OwnParts>, memory: u64) -> Split {
    let Some(parts) = parts else { return Split { parts: Vec::new(), is_busy: true } };
    let known = vec![
        ("Pictures and letters, ready to draw", parts.drawings),
        ("Files of websites, kept for the next time", parts.files),
        ("What websites stored", parts.stored),
        ("Lists of letters and of safe websites", parts.lists),
    ];
    Split { parts: with_rest(known, memory), is_busy: false }
}

/// Adds up what the pages in a tab said. Returns `None` if all of them were too busy.
fn page_split(answers: &[Option<Parts>], memory: u64) -> Option<Split> {
    let is_busy = answers.iter().any(|parts| parts.is_none_or(|parts| parts.is_busy));
    if answers.iter().all(Option::is_none) {
        return Some(Split { parts: Vec::new(), is_busy });
    }
    // Pages count for themselves, so a hacked one can say anything.
    let sum =
        |part: fn(&Parts) -> u64| answers.iter().flatten().map(part).fold(0, u64::saturating_add);
    let known = vec![
        ("Scripts and what they remember", sum(|parts| parts.scripts)),
        ("Texts and elements", sum(|parts| parts.contents)),
        ("Layout and styles", sum(|parts| parts.layout)),
        ("Pictures", sum(|parts| parts.pictures)),
    ];
    Some(Split { parts: with_rest(known, memory), is_busy })
}

/// Sorts the parts, the largest first, and adds what is missing to get to `memory`. No part is larger
/// than that.
fn with_rest(mut parts: Vec<(&'static str, u64)>, memory: u64) -> Vec<(&'static str, u64)> {
    parts.sort_by_key(|(_, size)| Reverse(*size));
    let mut left = memory;
    for (_, size) in &mut parts {
        *size = (*size).min(left);
        left -= *size;
    }
    parts.push(("Everything else", left));
    parts.retain(|(_, size)| *size > 0);
    parts
}

/// Memory in the unit that people would use, like in the Task Manager.
pub fn ram(bytes: u64) -> String {
    let megabytes = bytes as f64 / f64::from(1 << 20);
    if megabytes < 999.5 {
        return format!("{megabytes:.0} MB");
    }
    format!("{:.1} GB", megabytes / 1024.0)
}

/// A share of the processors in percent.
pub fn percent(share: f32) -> String {
    let percent = share * 100.0;
    if percent < 0.05 {
        "0%".to_owned()
    } else if percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn numbers_are_like_in_the_task_manager() {
        assert_eq!([0, 81 * MB, 999 * MB].map(ram), ["0 MB", "81 MB", "999 MB"]);
        assert_eq!([1000 * MB, 1536 * MB].map(ram), ["1.0 GB", "1.5 GB"]);
        assert_eq!([0.0, 0.004, 0.0996, 0.5].map(percent), ["0%", "0.4%", "10%", "50%"]);
        let half = share(Duration::from_secs(4), Duration::from_secs(2), 4);
        assert_eq!(half, 0.5);
        assert_eq!(share(Duration::from_secs(1), Duration::ZERO, 4), 0.0);
    }

    #[test]
    fn the_parts_are_as_much_as_the_whole() {
        let parts = vec![("a", 10), ("b", 30), ("c", 0)];
        assert_eq!(with_rest(parts.clone(), 100), [("b", 30), ("a", 10), ("Everything else", 60)]);
        // A page can say anything about itself.
        let hacked = vec![("a", 10), ("b", u64::MAX)];
        assert_eq!(with_rest(hacked, 100), [("b", 100)]);
        assert_eq!(with_rest(parts, 35), [("b", 30), ("a", 5)]);
    }

    #[test]
    fn a_busy_page_is_said_to_be_busy() {
        let parts = Parts { scripts: 5, ..Parts::default() };
        let split = |answers: &[Option<Parts>]| page_split(answers, 9).unwrap();
        assert!(!split(&[Some(parts)]).is_busy);
        assert_eq!(split(&[Some(parts), None]).parts[0], ("Scripts and what they remember", 5));
        assert!(split(&[Some(parts), None]).is_busy);
        assert_eq!(split(&[None]), Split { parts: vec![], is_busy: true });

        let start = Instant::now();
        let mut asked = Asked::default();
        assert!(asked.is_due(start) && !asked.is_due(start));
        assert_eq!(asked.answer(start), None);
        assert_eq!(asked.answer(start + PATIENCE), Some(None));
        asked.take(Some(1));
        assert_eq!(asked.answer(start + PATIENCE), Some(Some(1)));
        assert!(!asked.is_due(start + PATIENCE));
        assert!(asked.is_due(start + PARTS_EVERY));
        // The old answer stays until there is a new one.
        assert_eq!(asked.answer(start + PARTS_EVERY), Some(Some(1)));
        assert!(!asked.is_due(start + 3 * PARTS_EVERY));
    }
}
