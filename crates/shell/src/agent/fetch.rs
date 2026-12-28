//! Brings pages that an agent only reads.
//!
//! First comes the file of a page, which is enough for most of them. A page that needs its scripts
//! opens in the engine as a clean page that loads no pictures and that nobody draws.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use hedgewren_core::Url;
use hedgewren_engine::{Contents, Page, Stay, read_file};
use hedgewren_reader::{Document, Robots};

use super::queue::{Job, Open, Queue};
use super::{ANSWERING, Done, QUIET, REACTING, Session, Stop, clean};
use crate::guest::Opening;

/// How long the file of a page may take.
const FILE: Duration = Duration::from_secs(10);
/// How long a page may take to load in the engine.
const OPENING: Duration = Duration::from_secs(12);
/// How long a website rests if it wants a rest and doesn't say how long.
const REST: Duration = Duration::from_secs(2);
/// How often to look whether someone still wants it.
const TICK: Duration = Duration::from_millis(50);

const CLOSED_TO_PROGRAMS: &str = "Its website asks programs not to read this address (robots.txt). \
                                  If the person needs exactly this page, use open_page.";

/// Someone who does a part of a call at the same time as others.
pub(super) struct Reader<'a, T> {
    pub session: Session,
    side: &'a Stay,
    pub queue: &'a Queue<T>,
    /// The room of the page that is open.
    room: Option<Open<'a, T>>,
}

/// What came of a page.
pub(super) enum Source {
    Page(Document),
    /// It is no page, but a text.
    Text(Contents),
    /// Its website wants a rest, so the queue has it again.
    Later,
    /// Its website wants a rest that is too long.
    GivesUp(String),
}

/// What came of asking a website for the file of a page.
enum File {
    Page(Document),
    Text(Contents),
    /// The website has too much to do.
    Busy(Duration),
}

impl<'a, T> Reader<'a, T> {
    pub fn new(session: &Session, side: &'a Stay, queue: &'a Queue<T>) -> Self {
        let agent = session.agent.clone();
        let desk = agent.desks().new_desk();
        let mut helper = Session::new(agent, Some(desk));
        helper.call.clone_from(&session.call);
        helper.rights = session.rights;
        helper.opening = OPENING;
        helper.only_reads = true;
        Self { session: helper, side, queue, room: None }
    }

    /// Brings a page. `asks_file` says whether its file could do, and `is_enough` whether it does.
    /// Otherwise, the page is open afterwards.
    pub fn bring(
        &mut self,
        job: &Job,
        asks_file: bool,
        is_enough: impl Fn(&Document) -> bool,
    ) -> Done<Source> {
        // The person may have changed their mind.
        self.session.look_at_rights()?;
        if job.asks_robots {
            let robots = self.robots(&job.url)?;
            self.queue.learn(&job.url, robots);
        }
        if !self.queue.allows(&job.url) {
            return Err(CLOSED_TO_PROGRAMS.into());
        }
        if asks_file {
            let url = job.url.clone();
            self.session.ask(move |browser, seat| browser.agent_visits(seat.session, &url))?;
            match self.page(&job.url)? {
                File::Page(document) if is_enough(&document) => return Ok(Source::Page(document)),
                File::Page(_) => {}
                File::Text(contents) => return Ok(Source::Text(contents)),
                File::Busy(rest) if self.queue.postpone(job, rest) => return Ok(Source::Later),
                File::Busy(rest) => {
                    return Ok(Source::GivesUp(format!(
                        "The website has too much to do. Ask for this page again in {} seconds.",
                        rest.as_secs().max(1)
                    )));
                }
            }
        }
        self.open(&job.url).map(Source::Page)
    }

    /// Asks a website what programs may read there.
    fn robots(&mut self, url: &Url) -> Done<Robots> {
        let Ok(address) = url.join("/robots.txt") else { return Ok(Robots::default()) };
        let contents = self.file(&address)?;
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
    fn file(&mut self, address: &Url) -> Done<Contents> {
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
    fn page(&mut self, address: &Url) -> Done<File> {
        let contents = self.file(address)?;
        if let Some(why) = contents.failure {
            return Err(self
                .session
                .agent
                .explain(contents.address.as_ref().unwrap_or(address), why)
                .into());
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
        Ok(File::Page(document))
    }

    /// Opens a page in the engine and reads it. It stays open until [`Self::close`].
    pub fn open(&mut self, address: &Url) -> Done<Document> {
        self.close()?;
        self.room = Some(self.queue.open().ok_or(Stop::Unwanted)?);
        self.read_open(address.clone())
    }

    pub fn is_open(&self) -> bool {
        self.room.is_some()
    }

    /// Closes the page, if one is open.
    pub fn close(&mut self) -> Done<()> {
        if self.room.is_none() {
            return Ok(());
        }
        self.session.tabs.clear();
        let closed = self.session.ask(|browser, seat| {
            browser.agent_closes(seat);
            browser.agent_ends(seat);
        });
        self.room = None;
        closed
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
            return Err(self.session.agent.explain(address, *why).into());
        }
        if look.has_crashed {
            return Err("The page crashed.".into());
        }
        session.document(look.address.as_ref().unwrap_or(&address))
    }
}

impl<T> Drop for Reader<'_, T> {
    fn drop(&mut self) {
        // If the window is gone, so is the page.
        let _ = self.close();
        let desk = self.session.seat.desk;
        desk.into_iter().for_each(|desk| self.session.agent.desks().leave(desk));
    }
}

impl Session {
    /// The page as it is now.
    pub(super) fn document(&mut self, address: &Url) -> Done<Document> {
        let later = self.page(Page::file)?;
        let file = self.wait_for(&later, ANSWERING)?;
        read_safely(file.as_bytes(), Some("utf-8"), address)
    }
}

/// Reads the file of a page. Whatever a website wrote there, it must not end more than this.
fn read_safely(file: &[u8], charset: Option<&str>, address: &Url) -> Done<Document> {
    let read = AssertUnwindSafe(|| Document::read(file, charset, address));
    catch_unwind(read).map_err(|_| "Hedgewren can't read this page.".into())
}
