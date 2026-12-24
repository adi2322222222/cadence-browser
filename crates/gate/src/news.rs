//! Tells the browser about answers that no page can deal with: files, and pages that never came.
//!
//! The network runs in the browser process, so a page process that was taken over can't make
//! any of this up.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use net_traits::NetworkError;
use net_traits::request::{Destination, Request};
use net_traits::response::Response;
use servo_base::id::WebViewId;
use servo_url::ServoUrl;

use crate::Download;
use crate::home::close_home;

pub enum News {
    /// The page at this address couldn't be loaded. Servo shows an error page in its place.
    Failed { address: ServoUrl, why: Failure },
    /// A website sent a file.
    File { download: Download, in_tab: bool },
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
}

/// What the network needs to reach the browser.
struct Browser {
    /// Where files stay until the person decides about them.
    folder: PathBuf,
    wake: Box<dyn Fn() + Send + Sync>,
    /// What each open tab hasn't read yet.
    unread: Mutex<HashMap<WebViewId, Vec<News>>>,
}

static BROWSER: OnceLock<Browser> = OnceLock::new();

/// Starts to collect news. `wake` runs whenever there is some, on any thread. Files that arrive
/// go to `folder`, which has to exist.
pub fn listen(folder: &Path, wake: impl Fn() + Send + Sync + 'static) {
    let browser =
        Browser { folder: folder.to_owned(), wake: Box::new(wake), unread: Mutex::default() };
    // There is only one browser in a process, so nobody else is listening yet.
    let _ = BROWSER.set(browser);
}

impl Browser {
    fn unread(&self) -> MutexGuard<'_, HashMap<WebViewId, Vec<News>>> {
        self.unread.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Receives the news about one tab. There is no news about tabs without one.
pub struct Mailbox(WebViewId);

impl Mailbox {
    pub fn new(tab: WebViewId) -> Self {
        if let Some(browser) = BROWSER.get() {
            browser.unread().insert(tab, Vec::new());
        }
        Self(tab)
    }

    pub fn take(&self) -> Vec<News> {
        let mut unread = BROWSER.get().map(Browser::unread);
        unread
            .as_mut()
            .and_then(|unread| unread.get_mut(&self.0))
            .map(std::mem::take)
            .unwrap_or_default()
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        // Files nobody was asked about are deleted, which is better done without the lock.
        let unread = BROWSER.get().and_then(|browser| browser.unread().remove(&self.0));
        drop(unread);
        close_home(self.0, false);
    }
}

/// The folder for files that arrive.
pub(crate) fn folder() -> Option<&'static Path> {
    BROWSER.get().map(|browser| browser.folder.as_path())
}

pub(crate) fn wake() {
    if let Some(browser) = BROWSER.get() {
        (browser.wake)();
    }
}

pub(crate) fn tell(tab: WebViewId, news: News) {
    let Some(browser) = BROWSER.get() else { return };
    let mut unread = browser.unread();
    let unwanted = match unread.get_mut(&tab) {
        Some(unread) => {
            unread.push(news);
            None
        }
        None => Some(news),
    };
    drop(unread);
    drop(unwanted);
    wake();
}

/// Tells the browser if the page for a tab couldn't be loaded.
pub fn report_failure(request: &Request, response: &Response) {
    let (Destination::Document, Some(tab)) = (request.destination, request.target_webview_id)
    else {
        return;
    };
    let why = match response.get_network_error() {
        // The browser cancels requests itself, and Servo reports crashes in another way.
        None | Some(NetworkError::LoadCancelled | NetworkError::Crash(_)) => return,
        Some(NetworkError::SslValidation(..)) => Failure::Certificate,
        Some(NetworkError::TooManyRedirects | NetworkError::RedirectError) => Failure::Circles,
        Some(_) => Failure::NoAnswer,
    };
    tell(tab, News::Failed { address: request.current_url(), why });
}
