//! Reads many pages with one call.
//!
//! First comes the file of a page, which is enough for most of them. A page that needs its scripts
//! opens in the engine as a clean page that loads no pictures, that nobody draws, and that closes at
//! once. Several threads do this at the same time, and `queue.rs` says which page is next.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_agent::{Addresses, Answer, Kind, Outline, ReadPages, page_block};
use hedgewren_core::{Search, Url, parse_address};
use hedgewren_engine::{Contents, Page, Stay, leads_home, read_file};
use hedgewren_reader::{Document, Robots, plain_text};

use super::queue::{Job, Queue};
use super::{
    ANSWERING, AT_HOME, Done, LOOKING, MOST_TITLE, QUIET, REACTING, Session, Stop, clean, explain,
    shown,
};
use crate::guest::Opening;

/// How many pages are read at the same time.
const MOST_AT_ONCE: usize = 8;
/// How long the whole call may take. Most programs wait a minute for an answer.
const TOGETHER: Duration = Duration::from_secs(45);
/// How long the file of a page may take.
const FILE: Duration = Duration::from_secs(10);
/// How long a page may take to load in the engine.
const OPENING: Duration = Duration::from_secs(12);
/// How long a website rests if it wants a rest and doesn't say how long.
const REST: Duration = Duration::from_secs(2);
/// How often to look whether the agent still wants an answer.
const TICK: Duration = Duration::from_millis(50);

/// How many letters an agent gets with one answer, and how many of them can be of one page. That is
/// about 12,000 and 3,000 tokens.
const MOST_LETTERS: usize = 48_000;
const MOST_OF_ONE: usize = 12_000;

/// How long and how much to remember of what the agent read, so that it can go on in a long page
/// without asking the website again.
const KEPT: Duration = Duration::from_secs(10 * 60);
const MOST_KEPT: usize = 4_000_000;

const CLOSED_TO_PROGRAMS: &str = "Its website asks programs not to read this address (robots.txt). \
                                  If the person needs exactly this page, use open_page.";

/// What the agent gets of a page.
#[derive(Clone)]
struct Found {
    /// Where it came from in the end.
    address: Url,
    title: String,
    text: Outline,
}

/// What the agent read before.
#[derive(Default)]
pub struct Memory(VecDeque<Known>);

struct Known {
    /// The address that the agent gave, what it wanted from there, and whether with scripts.
    wish: (String, Kind, bool),
    found: Found,
    since: Instant,
}

impl Memory {
    fn get(&mut self, wish: &(String, Kind, bool)) -> Option<Found> {
        self.0.retain(|known| known.since.elapsed() < KEPT);
        self.0.iter().find(|known| known.wish == *wish).map(|known| known.found.clone())
    }

    fn add(&mut self, wish: (String, Kind, bool), found: &Found) {
        self.0.retain(|known| known.wish != wish);
        self.0.push_front(Known { wish, found: found.clone(), since: Instant::now() });
        let mut letters = 0;
        self.0.retain(|known| {
            letters += known.found.text.letters();
            letters <= MOST_KEPT
        });
    }
}

/// What came of a page: what is there, or why there is nothing.
type Outcome = Result<Found, String>;

impl Session {
    pub(super) fn read_pages(&mut self, wanted: ReadPages) -> Done {
        let Addresses(addresses) = &wanted.addresses;
        let wish = |address: &String| (address.clone(), wanted.get, wanted.scripts);
        let goes_on = wanted.from_line.is_some() || wanted.find.is_some();
        let mut outcomes: Vec<Option<Outcome>> = Vec::new();
        let mut open = Vec::new();
        for (index, address) in addresses.iter().enumerate() {
            let known = goes_on.then(|| self.memory().get(&wish(address))).flatten();
            outcomes.push(match (known, self.address(address)) {
                (Some(found), _) => Some(Ok(found)),
                (None, Err(why)) => Some(Err(why)),
                (None, Ok(url)) => {
                    open.push((index, url));
                    None
                }
            });
        }
        if !open.is_empty() {
            let results = self.read_together(open, addresses.len(), &wanted)?;
            for (index, result) in results.into_iter().enumerate() {
                let Some(outcome) = result else { continue };
                if let Ok(found) = &outcome {
                    self.memory().add(wish(&addresses[index]), found);
                }
                outcomes[index] = Some(outcome);
            }
        }
        Ok(word(&wanted, &outcomes))
    }

    /// Reads an address that an agent gave. Words to search for are none.
    fn address(&self, text: &str) -> Result<Url, String> {
        let [one, other] = [Search::DuckDuckGo, Search::Brave].map(|by| parse_address(text, by));
        let url = one.map_err(|error| error.to_string())?;
        if other != Ok(url.clone()) {
            return Err("This is no address. Use open_page to search the web.".to_owned());
        }
        if !matches!(url.scheme(), "http" | "https") {
            return Err("This is no address of a page.".to_owned());
        }
        if !self.rights.home && leads_home(&url) {
            return Err(AT_HOME.to_owned());
        }
        Ok(url)
    }

    /// Reads several pages at the same time. `count` is how many the agent asked for.
    fn read_together(
        &mut self,
        pages: Vec<(usize, Url)>,
        count: usize,
        wanted: &ReadPages,
    ) -> Done<Vec<Option<Outcome>>> {
        let before = count - pages.len();
        let most_open = self.ask(|browser, _| browser.most_open_to_read())?;
        let threads = pages.len().min(MOST_AT_ONCE);
        let queue = Queue::new(pages, count, Instant::now() + TOGETHER, most_open);
        // What the websites store belongs together until all of them are read.
        let side = Stay::new();
        let result = thread::scope(|scope| {
            let start = || {
                let mut reader = Reader { session: self.helper(), side: &side, queue: &queue };
                scope.spawn(move || reader.work(wanted))
            };
            let readers: Vec<_> = (0..threads).map(|_| start()).collect();
            let result = self.watch(&queue, before, count, || {
                readers.iter().any(|reader| !reader.is_finished())
            });
            // The scope ends once all of them have noticed this.
            queue.stop();
            result
        });
        result.map(|()| queue.into_results())
    }

    /// Says how far the pages are, until all of them are here or nobody wants them any more.
    fn watch(
        &mut self,
        queue: &Queue<Outcome>,
        before: usize,
        count: usize,
        is_at_work: impl Fn() -> bool,
    ) -> Done<()> {
        let mut done = 0;
        while is_at_work() && !queue.is_over() {
            let now = queue.done_after(done, TICK);
            if now > done {
                done = now;
                self.says(done + before, count)?;
            }
            self.still_welcome()?;
        }
        Ok(())
    }

    /// Someone who does a part of this call at the same time.
    fn helper(&self) -> Self {
        let mut helper = Self::new(self.agent.clone(), Some(self.agent.desks().new_desk()));
        helper.call.clone_from(&self.call);
        helper.rights = self.rights;
        helper.opening = OPENING;
        helper
    }

    /// Tells the person and the agent how far this is.
    fn says(&self, done: usize, count: usize) -> Done<()> {
        let words = format!("Read {done} of {count} pages");
        if let Some(token) = &self.progress {
            self.agent.line.send(&hedgewren_agent::progress(token, done, count, &words));
        }
        self.ask(move |browser, seat| browser.agent_goes_on(seat.session, words))
    }

    /// Checks whether the agent still wants an answer, and whether the person still lets it.
    fn still_welcome(&mut self) -> Done<()> {
        self.still_wanted()?;
        if self.looked.elapsed() >= LOOKING {
            self.look_at_rights()?;
            self.ask_there(|browser, seat| browser.agent_is_welcome(seat.session))?;
        }
        Ok(())
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.agent.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Reads one page after the other.
struct Reader<'a> {
    session: Session,
    side: &'a Stay,
    queue: &'a Queue<Outcome>,
}

/// What came of asking a website for a file.
enum File {
    Here(Document),
    /// It is no page, but a text.
    Text(Contents),
    /// The page needs its scripts.
    NeedsEngine,
    /// The website has too much to do.
    Busy(Duration),
}

impl Reader<'_> {
    fn work(&mut self, wanted: &ReadPages) {
        while let Some(job) = self.queue.next() {
            let outcome = match self.read(&job, wanted) {
                Ok(Some(found)) => Ok(found),
                Ok(None) => continue,
                Err(Stop::Because(why)) => Err(why),
                Err(Stop::Look) => Err("The page didn't answer.".to_owned()),
                // The one who waits for all of us notices this too.
                Err(Stop::Unwanted) => break,
            };
            self.queue.finish(&job, outcome);
        }
        let desk = self.session.seat.desk;
        desk.into_iter().for_each(|desk| self.session.agent.desks().leave(desk));
    }

    /// Reads a page, or returns nothing if someone does that later.
    fn read(&mut self, job: &Job, wanted: &ReadPages) -> Done<Option<Found>> {
        // The person may have changed their mind.
        self.session.look_at_rights()?;
        if job.asks_robots {
            let robots = self.robots(&job.url)?;
            self.queue.learn(&job.url, robots);
        }
        if !self.queue.allows(&job.url) {
            return Err(CLOSED_TO_PROGRAMS.into());
        }
        let file = if wanted.scripts { File::NeedsEngine } else { self.file(&job.url)? };
        let document = match file {
            File::Here(document) => document,
            File::NeedsEngine => self.open(&job.url)?,
            File::Text(contents) => {
                let text = plain_text(&contents.bytes, contents.charset.as_deref());
                let address = contents.address.unwrap_or_else(|| job.url.clone());
                let text = Outline::new(&text);
                return Ok(Some(Found { address, title: String::new(), text }));
            }
            File::Busy(rest) => {
                if self.queue.postpone(job, rest) {
                    return Ok(None);
                }
                let why = format!(
                    "The website has too much to do. Ask for this page again in {} seconds.",
                    rest.as_secs().max(1)
                );
                self.queue.give_up(&job.url, || Err(why.clone()));
                return Err(why.into());
            }
        };
        let text = match wanted.get {
            Kind::Text => document.text(),
            Kind::Links => links(&document),
            Kind::Tables => tables(&document),
        };
        let title: String = document.title().chars().take(MOST_TITLE).collect();
        let address = document.address().clone();
        Ok(Some(Found { address, title: clean(&title), text: Outline::new(&text) }))
    }

    /// Asks a website what programs may read there.
    fn robots(&mut self, url: &Url) -> Done<Robots> {
        let Ok(address) = url.join("/robots.txt") else { return Ok(Robots::default()) };
        let contents = self.bring(&address)?;
        Ok(match contents.status {
            // Without a file, everything is allowed.
            200..300 => Robots::read(&String::from_utf8_lossy(&contents.bytes)),
            400..500 => Robots::default(),
            // If there is no answer, there will be none for the page either, and that says why.
            0 => Robots::default(),
            status => {
                return Err(format!(
                    "The website can't say right now what programs may read there (error {status}). \
                     Ask for this page again later."
                )
                .into());
            }
        })
    }

    /// Asks for a file and waits until it is here.
    fn bring(&mut self, address: &Url) -> Done<Contents> {
        let opens_home = self.session.rights.home;
        let file = read_file(self.side, address, opens_home).ok_or(Stop::Unwanted)?;
        let start = Instant::now();
        while !file.wait(TICK) && start.elapsed() < FILE {
            if self.queue.is_over() {
                return Err(Stop::Unwanted);
            }
        }
        Ok(file.take())
    }

    /// Reads the file of a page.
    fn file(&mut self, address: &Url) -> Done<File> {
        let contents = self.bring(address)?;
        if let Some(why) = contents.failure {
            return Err(explain(contents.address.as_ref().unwrap_or(address), why).into());
        }
        match contents.status {
            200..300 => {}
            0 => return Err("The website takes too long to answer.".into()),
            429 | 503 => {
                let rest = contents.retry_after.and_then(|time| time.parse().ok());
                return Ok(File::Busy(rest.map_or(REST, Duration::from_secs)));
            }
            401 | 403 => {
                return Err(format!(
                    "The website doesn't show this page to everyone ({}). If the person can see it, \
                     open it in their tab.",
                    contents.status
                )
                .into());
            }
            404 | 410 => return Err("The website has no such page (404).".into()),
            status => return Err(format!("The website answered with the error {status}.").into()),
        }
        let kind = contents.kind.as_deref().unwrap_or("text/html");
        let is_text = kind.starts_with("text/")
            || ["json", "xml", "javascript", "yaml"].iter().any(|end| kind.ends_with(end));
        match kind {
            "text/html" | "application/xhtml+xml" => {}
            _ if is_text => return Ok(File::Text(contents)),
            _ => return Err(format!("This is no page, but a file ({}).", clean(kind)).into()),
        }
        let address = contents.address.as_ref().unwrap_or(address);
        let document = read_safely(&contents.bytes, contents.charset.as_deref(), address)?;
        Ok(if document.needs_engine() { File::NeedsEngine } else { File::Here(document) })
    }

    /// Opens a page in the engine, and closes it once it is read.
    fn open(&mut self, address: &Url) -> Done<Document> {
        let Some(_room) = self.queue.open() else { return Err(Stop::Unwanted) };
        let result = self.read_open(address.clone());
        self.session.tabs.clear();
        self.session.ask(|browser, seat| {
            browser.agent_closes(seat);
            browser.agent_ends(seat);
        })?;
        result
    }

    fn read_open(&mut self, address: Url) -> Done<Document> {
        let session = &mut self.session;
        let url = address.clone();
        let opens = session.ask(move |browser, seat| browser.agent_opens_to_read(seat, &url))?;
        if !matches!(opens, Opening::Done) {
            return Err(Stop::Unwanted);
        }
        session.acts(REACTING);
        session.settle(QUIET)?;
        let look = session.ask_there(|browser, seat| browser.agent_looks(seat))?;
        if let Some((address, why)) = &look.failure {
            return Err(explain(address, *why).into());
        }
        if look.has_crashed {
            return Err("The page crashed.".into());
        }
        let later = session.page(Page::file)?;
        let file = session.wait_for(&later, ANSWERING)?;
        read_safely(file.as_bytes(), Some("utf-8"), look.address.as_ref().unwrap_or(&address))
    }
}

/// Reads the file of a page. Whatever a website wrote there, it must not end more than this.
fn read_safely(file: &[u8], charset: Option<&str>, address: &Url) -> Done<Document> {
    let read = AssertUnwindSafe(|| Document::read(file, charset, address));
    catch_unwind(read).map_err(|_| "Hedgewren can't read this page.".into())
}

fn links(document: &Document) -> String {
    let mut text = String::new();
    let mut is_main = true;
    for link in document.links() {
        if std::mem::replace(&mut is_main, link.is_main) && !link.is_main && !text.is_empty() {
            text.push_str("\n# Menus and what else is around the page\n");
        }
        text.push_str(&format!("{} -> {}\n", link.name, shown(&link.address)));
    }
    text
}

fn tables(document: &Document) -> String {
    let mut text = String::new();
    for table in document.tables() {
        text.push_str(&format!("\n# {}\n", table.name));
        for row in table.rows {
            text.push_str(&row.join(" | "));
            text.push('\n');
        }
    }
    text
}

/// Words the answer about all pages, in the order in which the agent asked for them.
fn word(wanted: &ReadPages, outcomes: &[Option<Outcome>]) -> Answer {
    let ReadPages { addresses: Addresses(addresses), get, find, from_line, .. } = wanted;
    let from = from_line.unwrap_or(1);
    let find = find.as_deref().map(str::trim).filter(|find| !find.is_empty());
    let lengths = outcomes.iter().map(|outcome| match outcome {
        Some(Ok(found)) => found.text.letters(),
        _ => 0,
    });
    let shares = shares(&lengths.collect::<Vec<_>>());
    let (mut parts, mut longer, mut late) = (Vec::new(), Vec::new(), Vec::new());
    let mut here = 0;
    for (index, (address, outcome)) in addresses.iter().zip(outcomes).enumerate() {
        let number = index + 1;
        let start = format!("Page {number}: {}", clean(address));
        let found = match outcome {
            Some(Ok(found)) => found,
            Some(Err(why)) => {
                parts.push(format!("{start}\n{why}"));
                continue;
            }
            None => {
                late.push(number);
                continue;
            }
        };
        here += 1;
        let mut inside = Vec::new();
        if found.address.as_str().trim_end_matches('/') != address.trim_end_matches('/') {
            inside.push(format!("Address: {}", shown(&found.address)));
        }
        if !found.title.is_empty() {
            inside.push(format!("Title: {}", found.title));
        }
        let mut note = String::new();
        if let Some(find) = find {
            let (text, total, next) = found.text.matches(find, from, shares[index]);
            note = match (total, next) {
                (0, _) => "No line has this text.".to_owned(),
                (_, Some((_, next))) => {
                    longer.push(number);
                    format!("{total} lines have this text. Go on with from_line {next}.")
                }
                _ => String::new(),
            };
            inside.push(text);
        } else {
            let (text, end) = found.text.part(from, shares[index]);
            let total = found.text.len();
            if text.is_empty() {
                note = match get {
                    _ if total > 0 => format!("It has only {total} lines."),
                    Kind::Text => "This page has no text.".to_owned(),
                    Kind::Links => "This page has no links.".to_owned(),
                    Kind::Tables => "This page has no tables.".to_owned(),
                };
            } else if end < total {
                longer.push(number);
                note =
                    format!("Lines {from} to {end} of {total}. Go on with from_line {}.", end + 1);
            }
            inside.push(text);
        }
        inside.retain(|part| !part.is_empty());
        parts.push(start);
        if !inside.is_empty() {
            parts.push(page_block(&inside.join("\n")));
        }
        if !note.is_empty() {
            parts.push(note);
        }
    }
    let count = addresses.len();
    let mut end =
        if count > 1 { vec![format!("{here} of {count} pages are here.")] } else { vec![] };
    if !late.is_empty() {
        end.push(format!("There was no time for {}. Ask for them again.", listed(&late)));
    }
    if longer.len() > 1 {
        end.push(format!(
            "For more of {}, ask for that page alone with its from_line, or for all with find.",
            listed(&longer)
        ));
    }
    if !end.is_empty() {
        parts.push(end.join(" "));
    }
    Answer { text: parts.join("\n"), picture: None, failed: here == 0 }
}

/// Such as `page 3` or `pages 1, 4 and 7`.
fn listed(numbers: &[usize]) -> String {
    let words: Vec<_> = numbers.iter().map(usize::to_string).collect();
    match &words[..] {
        [] => String::new(),
        [one] => format!("page {one}"),
        [others @ .., last] => format!("pages {} and {last}", others.join(", ")),
    }
}

/// How many letters of each page fit into the answer. What a short page doesn't need goes to the
/// longer ones.
fn shares(lengths: &[usize]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by_key(|index| lengths[*index]);
    let (mut shares, mut rest) = (vec![0; lengths.len()], MOST_LETTERS);
    for (count, index) in order.into_iter().enumerate() {
        let fair = rest / (lengths.len() - count);
        shares[index] = lengths[index].min(fair).min(MOST_OF_ONE);
        rest -= shares[index];
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(address: &str, text: &str) -> Outcome {
        let (address, text) = (Url::parse(address).unwrap(), Outline::new(text));
        Ok(Found { address, title: "Owls".to_owned(), text })
    }

    fn wanted(count: usize) -> ReadPages {
        let addresses = (1..=count).map(|page| format!("https://owls.example/{page}")).collect();
        let addresses = Addresses(addresses);
        ReadPages { addresses, get: Kind::Text, find: None, from_line: None, scripts: false }
    }

    #[test]
    fn short_pages_leave_room_for_long_ones() {
        assert_eq!(shares(&[100, 1_000_000]), [100, MOST_OF_ONE]);
        let many = shares(&[1_000_000; 20]);
        assert!(many.iter().all(|share| *share == MOST_LETTERS / 20));
        let mut some = vec![1_000; 19];
        some.push(1_000_000);
        assert_eq!(shares(&some)[19], MOST_OF_ONE);
        assert_eq!(shares(&[]), [0; 0]);
    }

    #[test]
    fn the_answer_says_what_to_do_next() {
        let long = (0..5000).map(|line| format!("line {line}\n")).collect::<String>();
        let outcomes = [
            Some(found("https://owls.example/1", "One\nTwo")),
            Some(found("https://owls.example/elsewhere", &long)),
            Some(Err("The website has no such page (404).".to_owned())),
            None,
        ];
        let answer = word(&wanted(4), &outcomes);
        assert!(!answer.failed);
        let lines: Vec<_> = answer.text.lines().collect();
        assert_eq!(lines[0], "Page 1: https://owls.example/1");
        assert_eq!(lines[2..5], ["Title: Owls", "One", "Two"]);
        assert!(lines[1].starts_with("<page ") && lines[5].starts_with("</page "));
        assert_eq!(lines[6], "Page 2: https://owls.example/2");
        assert_eq!(lines[8], "Address: https://owls.example/elsewhere");
        let end = &lines[lines.len() - 4..];
        assert!(
            end[0].starts_with("Lines 1 to ") && end[0].contains(" of 5000. Go on with from_line ")
        );
        assert_eq!(
            end[1..3],
            ["Page 3: https://owls.example/3", "The website has no such page (404)."]
        );
        assert_eq!(
            end[3],
            "2 of 4 pages are here. There was no time for page 4. Ask for them again."
        );
        assert!(answer.text.len() < MOST_LETTERS);

        let find = ReadPages { find: Some(" LINE 4999 ".to_owned()), ..wanted(4) };
        let answer = word(&find, &outcomes).text;
        assert!(answer.contains("4999: line 4998\n5000: line 4999\n"), "{answer}");
        assert!(answer.contains("No line has this text."));
        assert!(word(&wanted(1), &[Some(Err("No.".to_owned()))]).failed);
    }

    #[test]
    fn the_agent_can_go_on_in_a_page() {
        let mut memory = Memory::default();
        let wish = |address: &str, get| (address.to_owned(), get, false);
        let long = found("https://owls.example/", &"x".repeat(MOST_KEPT / 2)).unwrap();
        memory.add(wish("a", Kind::Text), &long);
        assert!(memory.get(&wish("a", Kind::Text)).is_some());
        assert!(memory.get(&wish("a", Kind::Links)).is_none());
        memory.add(wish("b", Kind::Text), &long);
        memory.add(wish("c", Kind::Text), &long);
        let known = ["a", "b", "c"].map(|address| memory.get(&wish(address, Kind::Text)).is_some());
        assert_eq!(known, [false, false, true]);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(
            [&[1][..], &[1, 2], &[1, 2, 5]].map(listed),
            ["page 1", "pages 1 and 2", "pages 1, 2 and 5"]
        );
    }
}
