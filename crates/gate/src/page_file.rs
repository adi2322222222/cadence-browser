//! Files that an agent reads without a page. They stay in memory, and only their start counts.

use std::time::{Duration, Instant};

use hedgewren_core::Url;
use http::header::RETRY_AFTER;
use net_traits::fetch::headers::extract_mime_type_as_mime;
use net_traits::request::Request;
use net_traits::response::Response;

use crate::Failure;
use crate::download::Arriving;

/// How many bytes count. Hardly any page has more.
const MOST: usize = 4 * 1024 * 1024;
/// How often to look whether the file is here.
const TICK: Duration = Duration::from_millis(4);

/// A file on its way. Dropping it stops it.
pub struct PageFile(Arriving);

/// What a website sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub bytes: Vec<u8>,
    /// The address that it came from in the end.
    pub address: Option<Url>,
    pub status: u16,
    /// What the website says it is, such as `text/html`.
    pub kind: Option<String>,
    /// What the website says about its letters.
    pub charset: Option<String>,
    /// How long the website wants to be left alone, in its own words.
    pub retry_after: Option<String>,
    /// Why there is nothing.
    pub failure: Option<Failure>,
}

impl PageFile {
    pub(crate) fn new(file: Arriving) -> Self {
        Self(file)
    }

    /// Waits until everything is here, but not longer than `most`. Returns whether it is.
    pub fn wait(&self, most: Duration) -> bool {
        let start = Instant::now();
        while self.0.is_wanted() {
            if start.elapsed() >= most {
                return false;
            }
            std::thread::sleep(TICK);
        }
        true
    }

    /// What is here by now.
    pub fn take(self) -> Contents {
        self.0.take_contents()
    }
}

impl Drop for PageFile {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Contents {
    /// Takes over the answer to `request`.
    pub(crate) fn answer(&mut self, request: &Request, response: &Response) {
        let answer = response.actual_response();
        // The browser may have a better reason already.
        self.failure = self.failure.or_else(|| Failure::in_answer(response));
        if self.failure.is_none() && response.is_network_error() {
            self.failure = Some(Failure::NoAnswer);
        }
        self.address = Some(request.current_url().into_url());
        self.status = answer.status.try_code().map_or(0, |status| status.as_u16());
        let kind = extract_mime_type_as_mime(&answer.headers);
        let charset = kind.as_ref().and_then(|kind| kind.get_param("charset"));
        self.charset = charset.map(|name| name.to_string());
        self.kind = kind.map(|kind| kind.essence_str().to_owned());
        let retry_after = answer.headers.get(RETRY_AFTER).and_then(|time| time.to_str().ok());
        self.retry_after = retry_after.map(|time| time.trim().to_owned());
    }

    /// Keeps what has room. Returns whether there is room for more.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> bool {
        let room = MOST - self.bytes.len();
        self.bytes.extend_from_slice(&bytes[..room.min(bytes.len())]);
        bytes.len() < room
    }
}
