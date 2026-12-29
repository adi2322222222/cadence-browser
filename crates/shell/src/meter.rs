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
use hedgewren_sandbox::{Heap, Usage, heap, usage};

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

/// Less than this would be 0 MB.
const LEAST: u64 = 1 << 19;

enum News {
    /// All programs of Hedgewren, and when they were measured.
    Measured(Vec<Program>, Instant),
    Parts(u64, Option<Parts>),
    OwnParts(OwnParts, Heap),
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
    own_parts: Asked<(OwnParts, Heap)>,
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
                News::OwnParts(parts, heap) => self.own_parts.take(Some((parts, heap))),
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
                    let _ = sender.send(News::OwnParts(parts, heap()));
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
            name: "The browser".to_owned(),
            role: Role::Front,
            memory: program.usage.memory,
            number: None,
            work: self.work.get(&program.process).copied(),
        };
        let pages = match &program.who {
            Who::Browser => return (row, member),
            Who::Relay => {
                member.name = "The connection to Tor".to_owned();
                member.role = Role::Inside;
                return (row, member);
            }
            Who::Pages(pages) => pages,
        };
        member.number = Some(pages.number);
        member.name = pages.site.clone().unwrap_or_else(|| "Pages without an address".to_owned());
        let is_in =
            |shown: &&Shown| shown.tab.page.as_ref().is_some_and(|page| page.runs_in(pages));
        // Whether the tab still shows the page that these ones are, or are a part of.
        let is_current = |shown: &Shown| match shown.tab.page_address().as_ref().and_then(site) {
            Some(site) => pages.tab_site == site,
            None => !pages.fills_tab || pages.site.is_none(),
        };
        let homes: Vec<_> = shown.iter().filter(is_in).collect();
        let home = homes.iter().find(|shown| is_current(shown)).or(homes.first());
        let page = home.and_then(|shown| Some((shown, shown.tab.page.as_ref()?)));
        let Some((home, page)) = page else {
            row.key = Key::Closed;
            member.role = Role::Earlier;
            return (row, member);
        };
        member.role = match (is_current(home), pages.fills_tab) {
            (true, true) => Role::Front,
            (true, false) => Role::Inside,
            (false, _) => Role::Earlier,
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
            // The connection to Tor is a program of its own, which nobody asks.
            let own = row.members.iter().find(|member| member.role == Role::Front);
            return Some(own_split(parts, own.map_or(0, |member| member.memory)));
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

fn own_split(parts: Option<(OwnParts, Heap)>, memory: u64) -> Split {
    let Some((parts, heap)) = parts else { return Split { parts: Vec::new(), is_busy: true } };
    let OwnParts { drawings, files, stored, lists } = parts;
    let named = [drawings, files, stored, lists].into_iter().fold(0, u64::saturating_add);
    let known = vec![
        ("Pictures and letters, ready to draw", drawings),
        ("Files of websites, kept for the next time", files),
        ("What websites stored", stored),
        ("Lists of letters and of safe websites", lists),
        ("The window, the block lists and the engine", heap.used.saturating_sub(named)),
        ("Free again, but not given back yet", heap.spare),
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

/// Sorts the parts, the largest first, and adds what is missing to get to `memory`. What is too small to
/// be a number is there too. No part is larger than what is left.
fn with_rest(mut parts: Vec<(&'static str, u64)>, memory: u64) -> Vec<(&'static str, u64)> {
    parts.sort_by_key(|(_, size)| Reverse(*size));
    let mut left = memory;
    for (_, size) in &mut parts {
        *size = (*size).min(left);
        if *size >= LEAST {
            left -= *size;
        }
    }
    parts.push(("Everything else", left));
    parts.retain(|(_, size)| *size >= LEAST);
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
        let parts = vec![("a", 10 * MB), ("b", 30 * MB), ("c", 9)];
        let whole = [("b", 30 * MB), ("a", 10 * MB), ("Everything else", 60 * MB)];
        assert_eq!(with_rest(parts.clone(), 100 * MB), whole);
        // A page can say anything about itself.
        let hacked = vec![("a", 10 * MB), ("b", u64::MAX)];
        assert_eq!(with_rest(hacked, 100 * MB), [("b", 100 * MB)]);
        assert_eq!(with_rest(parts, 35 * MB), [("b", 30 * MB), ("a", 5 * MB)]);
    }

    #[test]
    fn a_busy_page_is_said_to_be_busy() {
        let parts = Parts { scripts: 5 * MB, ..Parts::default() };
        let split = |answers: &[Option<Parts>]| page_split(answers, 9 * MB).unwrap();
        assert!(!split(&[Some(parts)]).is_busy);
        assert_eq!(
            split(&[Some(parts), None]).parts[0],
            ("Scripts and what they remember", 5 * MB)
        );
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

    struct Waker;

    impl EventLoopWaker for Waker {
        fn clone_box(&self) -> Box<dyn EventLoopWaker> {
            Box::new(Self)
        }

        fn wake(&self) {}
    }

    fn program(who: Who, process: u32, memory: u64, work: u64) -> Program {
        Program { who, process, usage: Usage { memory, work: Duration::from_millis(work) } }
    }

    /// A page whose tab is closed.
    fn left(number: u64) -> Who {
        let site = "news.example".to_owned();
        let tabs = Default::default();
        let (tab_site, site) = (site.clone(), Some(site));
        Who::Pages(Running {
            number,
            process: number as u32,
            site,
            fills_tab: true,
            tab_site,
            tabs,
        })
    }

    #[test]
    fn rows_have_the_numbers_of_all_their_programs() {
        let mut meter = Meter::new(Box::new(Waker));
        let start = Instant::now();
        let measured = |work| {
            vec![
                program(Who::Browser, 1, 200 * MB, work),
                program(Who::Relay, 2, 50 * MB, 0),
                program(left(3), 3, 90 * MB, 0),
                program(left(4), 4, 210 * MB, 0),
            ]
        };
        let arrange = |meter: &mut Meter| {
            meter.arrange([].into_iter(), [].into_iter());
            meter.rows().iter().map(|row| (row.key, row.memory / MB)).collect::<Vec<_>>()
        };
        meter.take(measured(0), start);
        assert_eq!(arrange(&mut meter), [(Key::Closed, 300), (Key::Browser, 250)]);
        assert_eq!(meter.total(), (550 * MB, None));

        // The browser worked for a second of two, and the others did nothing.
        meter.take(measured(1000), start + Duration::from_secs(2));
        arrange(&mut meter);
        let processors = thread::available_parallelism().map_or(1, usize::from) as f32;
        let (_, work) = meter.total();
        assert!((work.unwrap() - 0.5 / processors).abs() < 0.001, "{work:?}");
        let closed = &meter.rows()[0];
        assert_eq!(closed.work, Some(0.0));
        assert_eq!(closed.members.iter().map(|it| it.memory / MB).collect::<Vec<_>>(), [210, 90]);

        // While someone points at the rows, they stay where they are.
        let less = vec![program(left(3), 3, 90 * MB, 0), program(Who::Browser, 1, 200 * MB, 0)];
        meter.is_held.set(true);
        meter.take(less, start + Duration::from_secs(4));
        assert_eq!(arrange(&mut meter), [(Key::Closed, 90), (Key::Browser, 200)]);
        meter.is_held.set(false);
        assert_eq!(arrange(&mut meter), [(Key::Browser, 200), (Key::Closed, 90)]);
    }

    /// Lays the page out in a wide and in a narrow window, with every row open once.
    #[test]
    fn the_page_shows_every_row() {
        for (width, key) in [560.0, 300.0]
            .into_iter()
            .flat_map(|width| [Key::Browser, Key::Closed].into_iter().map(move |key| (width, key)))
        {
            let mut meter = Meter::new(Box::new(Waker));
            let programs =
                vec![program(Who::Browser, 1, 200 * MB, 0), program(left(3), 3, 90 * MB, 0)];
            meter.take(programs, Instant::now());
            meter.arrange([].into_iter(), [].into_iter());
            meter.open.set(Some(key));
            meter.parts.borrow_mut().entry(3).or_default().take(Some(Parts::default()));
            meter.own_parts.take(Some(Default::default()));
            let ctx = egui::Context::default();
            crate::look::apply(&ctx);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_max_width(width);
                assert!(crate::developer_page::show(ui, &meter).is_none());
                let used = ui.min_rect().width();
                assert!(used <= width + 1.0, "{key:?} takes {used} of {width}");
            });
            output.textures_delta.clear();
            assert!(meter.is_seen.get());
        }
    }
}
