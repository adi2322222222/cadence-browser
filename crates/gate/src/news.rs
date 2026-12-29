//! Tells the browser about answers that no page can deal with, such as files and pages that never
//! came, and about the requests of pages.
//!
//! The network runs in the browser process, so a page process that was taken over can't make
//! any of this up.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use hedgewren_core::{RequestKind, Unwanted, Url};
use net_traits::NetworkError;
use net_traits::request::{Destination, Request, RequestId};
use net_traits::response::{Response, ResponseBody};
use servo_base::id::WebViewId;
use servo_url::ServoUrl;

use crate::home::close_home;
use crate::rules::kind;
use crate::{Download, Rules};

/// How many files of a page are in its log. Some pages ask for something every second.
const MOST_IN_LOG: usize = 500;

pub enum News {
    /// The page at this address couldn't be loaded. Servo shows an error page in its place.
    Failed { address: ServoUrl, why: Failure },
    /// A website sent a file.
    File { download: Download, in_tab: bool },
    /// A part of the page asked for something from the internet.
    Requested { url: Url, blocked: Option<Unwanted> },
}

/// Why a page couldn't be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The site can't prove that it is the one in the address.
    Certificate,
    /// The site keeps leading to other addresses.
    Circles,
    /// There was no answer that makes sense.
    NoAnswer,
    /// Hedgewren didn't ask for the page, because a website had no business opening it.
    Blocked,
    /// Hedgewren didn't ask for the page, because it is known to do harm.
    Harmful,
    /// Hedgewren didn't ask for the page, because the script of an agent may have led there.
    Escape,
}

impl Failure {
    /// Why a page doesn't open that the rules are against.
    pub fn of(why: Unwanted) -> Self {
        match why {
            Unwanted::Harmful => Self::Harmful,
            Unwanted::Escape => Self::Escape,
            _ => Self::Blocked,
        }
    }

    /// What this answer says about it, if the network couldn't get the page.
    pub(crate) fn in_answer(response: &Response) -> Option<Self> {
        Some(match response.get_network_error()? {
            // The browser cancels requests itself, and Servo reports crashes in another way.
            NetworkError::LoadCancelled | NetworkError::Crash(_) => return None,
            NetworkError::SslValidation(..) => Self::Certificate,
            NetworkError::TooManyRedirects | NetworkError::RedirectError => Self::Circles,
            _ => Self::NoAnswer,
        })
    }
}

/// What the network needs to reach the browser.
struct Browser {
    /// Where files stay until the person decides about them.
    folder: PathBuf,
    wake: Box<dyn Fn() + Send + Sync>,
    rules: Rules,
    tabs: Mutex<HashMap<WebViewId, Tab>>,
}

/// What the network needs to know about an open tab.
#[derive(Default)]
struct Tab {
    /// What the tab hasn't read yet.
    unread: Vec<News>,
    /// The page that it shows.
    shown: Option<Url>,
    /// The page that it is at or on its way to.
    page: Page,
    /// The requests that have no whole answer yet, and since when.
    underway: Vec<(RequestId, Instant)>,
    /// When the last answer was complete.
    answered: Option<Instant>,
    /// What the page asked for, if someone wants to know.
    log: Option<Log>,
}

/// What a page asked for from the internet, the newest at the end.
#[derive(Clone, Default)]
pub struct Log {
    pub files: VecDeque<File>,
    /// How many older ones are not in here any more.
    pub forgotten: usize,
}

/// Something that a page asked for.
#[derive(Clone)]
pub struct File {
    id: RequestId,
    pub address: Url,
    pub kind: RequestKind,
    pub method: String,
    pub since: Instant,
    /// Why Hedgewren didn't ask for it, if it was in the way of a rule.
    pub blocked: Option<Unwanted>,
    /// Nothing as long as the answer isn't complete.
    pub answer: Option<FileAnswer>,
}

#[derive(Clone)]
pub struct FileAnswer {
    /// Nothing if no answer came.
    pub status: Option<u16>,
    /// Why no answer came, in the engine's words.
    pub failure: Option<String>,
    /// The number of bytes after unpacking.
    pub size: usize,
    pub took: Duration,
    /// Where it came from in the end, if that is another address.
    pub from: Option<Url>,
}

impl Log {
    /// The entry for this request, which may be a new one.
    fn entry(&mut self, request: &Request, since: Instant) -> &mut File {
        let place = self.files.iter().rposition(|file| file.id == request.id);
        let place = place.unwrap_or_else(|| {
            if self.files.len() == MOST_IN_LOG {
                self.files.pop_front();
                self.forgotten += 1;
            }
            self.files.push_back(File {
                id: request.id,
                address: request.url().into_url(),
                kind: kind(request.destination),
                method: request.method.to_string(),
                since,
                blocked: None,
                answer: None,
            });
            self.files.len() - 1
        });
        &mut self.files[place]
    }
}

/// What a tab waits for from the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    /// When the latest request began that has no whole answer yet.
    pub waits_since: Option<Instant>,
    /// When the last answer was complete.
    pub answered: Option<Instant>,
}

/// A request that is on its way, until this is dropped.
pub struct Underway {
    tab: WebViewId,
    id: RequestId,
    since: Instant,
}

/// Notes that the network begins to work on a request, so that the browser can tell when a page has
/// everything it asked for. There is nothing for a request that never leaves this computer.
pub fn underway(request: &Request) -> Option<Underway> {
    let tab = request.target_webview_id?;
    if !matches!(request.current_url().scheme(), "http" | "https" | "ws" | "wss") {
        return None;
    }
    let (id, since) = (request.id, Instant::now());
    if let Some(tab) = BROWSER.get()?.tabs().get_mut(&tab) {
        tab.underway.push((id, since));
        if let Some(log) = &mut tab.log {
            log.entry(request, since);
        }
    }
    Some(Underway { tab, id, since })
}

impl Underway {
    /// Notes what came of the request.
    pub fn done(self, request: &Request, response: &Response) {
        let Some(browser) = BROWSER.get() else { return };
        let mut tabs = browser.tabs();
        let Some(log) = tabs.get_mut(&self.tab).and_then(|tab| tab.log.as_mut()) else { return };
        let file = log.entry(request, self.since);
        let answer = response.actual_response();
        let size = match &*answer.body.lock() {
            ResponseBody::Receiving(body) | ResponseBody::Done(body) => body.len(),
            ResponseBody::Empty => 0,
        };
        let from = answer.url().map(|url| url.clone().into_url());
        file.answer = Some(FileAnswer {
            status: answer.status.try_code().map(|code| code.as_u16()),
            failure: response.get_network_error().map(|error| format!("{error:?}")),
            size,
            took: self.since.elapsed(),
            from: from.filter(|from| *from != file.address),
        });
    }
}

impl Drop for Underway {
    fn drop(&mut self) {
        let Some(browser) = BROWSER.get() else { return };
        // The tab may be closed by now.
        if let Some(tab) = browser.tabs().get_mut(&self.tab) {
            tab.underway.retain(|(id, _)| *id != self.id);
            tab.answered = Some(Instant::now());
        }
    }
}

/// The page that a tab is at or on its way to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Page {
    pub address: Option<Url>,
    /// Whether an empty page is in place of the one that was asked for.
    pub is_empty: bool,
}

static BROWSER: OnceLock<Browser> = OnceLock::new();

/// Starts to collect news. `wake` runs whenever there is some, on any thread. Files that arrive
/// go to `folder`, which has to exist. `rules` decide about everything that pages ask for.
pub fn listen(folder: &Path, rules: Rules, wake: impl Fn() + Send + Sync + 'static) {
    let folder = folder.to_owned();
    let browser = Browser { folder, wake: Box::new(wake), rules, tabs: Mutex::default() };
    // There is only one browser in a process, so nobody else is listening yet.
    let _ = BROWSER.set(browser);
}

impl Browser {
    fn tabs(&self) -> MutexGuard<'_, HashMap<WebViewId, Tab>> {
        self.tabs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Receives the news about one tab, and tells the network about it. There is no news about tabs
/// without one.
pub struct Mailbox(WebViewId);

impl Mailbox {
    pub fn new(tab: WebViewId) -> Self {
        if let Some(browser) = BROWSER.get() {
            browser.tabs().insert(tab, Tab::default());
        }
        Self(tab)
    }

    pub fn take(&self) -> Vec<News> {
        self.change(|tab| std::mem::take(&mut tab.unread)).unwrap_or_default()
    }

    /// The tab goes to this page. The network has to know before it hears that it may load it,
    /// because it decides about the parts of the page by itself. `is_empty` is whether an empty page
    /// takes its place.
    pub fn goes_to(&self, address: Url, is_empty: bool) {
        self.change(|tab| {
            tab.page = Page { address: Some(address), is_empty };
            if let Some(log) = &mut tab.log {
                // Only the request for the new page itself belongs to it.
                let is_new = |file: &File| file.kind == RequestKind::Page && file.answer.is_none();
                log.files.retain(is_new);
                log.forgotten = 0;
            }
        });
    }

    /// Begins to keep a log of what the page asks for, or forgets it.
    pub fn keep_log(&self, keeps: bool) {
        self.change(|tab| tab.log = keeps.then(|| tab.log.take().unwrap_or_default()));
    }

    pub fn log(&self) -> Log {
        self.change(|tab| tab.log.clone()).flatten().unwrap_or_default()
    }

    /// The tab shows this page now.
    pub fn shows(&self, address: Url) {
        self.change(|tab| tab.shown = Some(address));
    }

    pub fn traffic(&self) -> Traffic {
        self.change(|tab| Traffic {
            waits_since: tab.underway.iter().map(|(_, since)| *since).max(),
            answered: tab.answered,
        })
        .unwrap_or_default()
    }

    fn change<T>(&self, change: impl FnOnce(&mut Tab) -> T) -> Option<T> {
        BROWSER.get()?.tabs().get_mut(&self.0).map(change)
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        // Files nobody was asked about are deleted, which is better done without the lock.
        let tab = BROWSER.get().and_then(|browser| browser.tabs().remove(&self.0));
        drop(tab);
        close_home(self.0, false);
    }
}

/// The folder for files that arrive.
pub(crate) fn folder() -> Option<&'static Path> {
    BROWSER.get().map(|browser| browser.folder.as_path())
}

pub(crate) fn rules() -> Option<&'static Rules> {
    BROWSER.get().map(|browser| &browser.rules)
}

/// The page in a tab, or `None` if the tab is closed.
pub(crate) fn page_in(tab: WebViewId) -> Option<Page> {
    BROWSER.get()?.tabs().get(&tab).map(|tab| tab.page.clone())
}

pub(crate) fn wake() {
    if let Some(browser) = BROWSER.get() {
        (browser.wake)();
    }
}

pub(crate) fn tell(tab: WebViewId, news: News) {
    let Some(browser) = BROWSER.get() else { return };
    let mut tabs = browser.tabs();
    let unwanted = match tabs.get_mut(&tab) {
        Some(tab) => {
            if let News::File { in_tab: true, .. } = news {
                // The tab stays where it was.
                tab.page.address = tab.shown.clone();
            }
            tab.unread.push(news);
            None
        }
        None => Some(news),
    };
    drop(tabs);
    drop(unwanted);
    wake();
}

/// Notes in the log of a tab that a rule was in the way of a request.
pub(crate) fn note_blocked(tab: WebViewId, request: &Request, why: Unwanted) {
    if let Some(browser) = BROWSER.get()
        && let Some(log) = browser.tabs().get_mut(&tab).and_then(|tab| tab.log.as_mut())
    {
        log.entry(request, Instant::now()).blocked = Some(why);
    }
}

/// Notes the same for a page that one in the tab wanted to go to.
pub(crate) fn note_escape(tab: WebViewId, address: Url) {
    if let Some(browser) = BROWSER.get()
        && let Some(log) = browser.tabs().get_mut(&tab).and_then(|tab| tab.log.as_mut())
        && log.files.len() < MOST_IN_LOG
    {
        log.files.push_back(File {
            id: RequestId::default(),
            address,
            kind: RequestKind::Page,
            method: "GET".to_owned(),
            since: Instant::now(),
            blocked: Some(Unwanted::Escape),
            answer: None,
        });
    }
}

/// Tells the browser if the page for a tab couldn't be loaded.
pub fn report_failure(request: &Request, response: &Response) {
    let (Destination::Document, Some(tab)) = (request.destination, request.target_webview_id)
    else {
        return;
    };
    let Some(why) = Failure::in_answer(response) else { return };
    tell(tab, News::Failed { address: request.current_url(), why });
}
