//! Tells the browser about answers that no page can deal with, such as files and pages that never
//! came, and about the requests of pages.
//!
//! The network runs in the browser process, so a page process that was taken over can't make
//! any of this up.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use hedgewren_core::{Unwanted, Url};
use net_traits::NetworkError;
use net_traits::request::{Destination, Request};
use net_traits::response::Response;
use servo_base::id::WebViewId;
use servo_url::ServoUrl;

use crate::home::close_home;
use crate::{Download, Rules};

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
}

impl Failure {
    /// Why a page doesn't open that the rules are against.
    pub fn of(why: Unwanted) -> Self {
        if why == Unwanted::Harmful { Self::Harmful } else { Self::Blocked }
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
    /// The requests that have no whole answer yet, by their number, and since when.
    underway: Vec<(u64, Instant)>,
    /// When the last answer was complete.
    answered: Option<Instant>,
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
    number: u64,
}

/// Notes that the network begins to work on a request, so that the browser can tell when a page has
/// everything it asked for. There is nothing for a request that never leaves this computer.
pub fn underway(request: &Request) -> Option<Underway> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tab = request.target_webview_id?;
    if !matches!(request.current_url().scheme(), "http" | "https" | "ws" | "wss") {
        return None;
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    BROWSER.get()?.tabs().get_mut(&tab)?.underway.push((number, Instant::now()));
    Some(Underway { tab, number })
}

impl Drop for Underway {
    fn drop(&mut self) {
        let Some(browser) = BROWSER.get() else { return };
        // The tab may be closed by now.
        if let Some(tab) = browser.tabs().get_mut(&self.tab) {
            tab.underway.retain(|(number, _)| *number != self.number);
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
        self.change(|tab| tab.page = Page { address: Some(address), is_empty });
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

/// Tells the browser if the page for a tab couldn't be loaded.
pub fn report_failure(request: &Request, response: &Response) {
    let (Destination::Document, Some(tab)) = (request.destination, request.target_webview_id)
    else {
        return;
    };
    let Some(why) = Failure::in_answer(response) else { return };
    tell(tab, News::Failed { address: request.current_url(), why });
}
