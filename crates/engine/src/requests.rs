//! Asks the browser's rules about every request before it leaves this computer.

use std::rc::Rc;

use cadence_core::{Request, RequestKind, Url, Verdict};
use http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue};
use servo::{ServoDelegate, WebResourceLoad, WebResourceRequest, WebResourceResponse};

/// Decides about a request. It runs for every request, one after the other, so it has to be quick.
pub type Rules = Rc<dyn Fn(&Request) -> Verdict>;

/// What happened to a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It never touches the network, so nobody needs to know about it.
    Internal,
    Sent,
    Blocked,
    Replaced,
}

/// Answers a request according to `rules`. `page` is the page in the tab, if there is one.
pub(crate) fn answer(rules: &Rules, load: WebResourceLoad, page: Option<Url>) -> Outcome {
    let request = load.request();
    match request.url.scheme() {
        "about" | "blob" | "data" => return Outcome::Internal,
        "http" | "https" | "ws" | "wss" => {}
        // A website must never reach local files or anything else.
        _ => {
            block(load);
            return Outcome::Blocked;
        }
    }
    let request = Request {
        url: request.url.clone().into_url(),
        page,
        kind: kind(request),
        method: request.method.as_str().to_owned(),
    };
    match rules(&request) {
        Verdict::Allow => Outcome::Sent,
        Verdict::Block => {
            block(load);
            Outcome::Blocked
        }
        Verdict::OpenInstead(address) => {
            let headers = HeaderMap::from_iter([
                (CONTENT_TYPE, HeaderValue::from_static("text/html")),
                // Without this, the next address would look as if its own site had asked for it,
                // and would get cookies that are only meant for that. A sandboxed page can only move
                // on by itself if scripts are allowed; it has none.
                (CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox allow-scripts")),
            ]);
            let mut answer = load.intercept(WebResourceResponse::new(request.url).headers(headers));
            answer.send_body_data(page_that_opens(&address).into_bytes());
            answer.finish();
            Outcome::Replaced
        }
    }
}

fn block(load: WebResourceLoad) {
    let request = load.request();
    let address = request.url.clone().into_url();
    if kind(request) == RequestKind::Frame {
        // Servo waits forever for a frame whose request was cancelled, and the page around it
        // never finishes loading. An empty page takes the place of the answer instead.
        let headers = [(CONTENT_TYPE, HeaderValue::from_static("text/html"))].into_iter().collect();
        load.intercept(WebResourceResponse::new(address).headers(headers)).finish();
    } else {
        load.intercept(WebResourceResponse::new(address)).cancel();
    }
}

/// Servo has no way to change the address of a request. This tiny page takes the place of the
/// answer and moves on at once, without telling the next site where it came from.
fn page_that_opens(address: &Url) -> String {
    let address = address.as_str().replace('&', "&amp;").replace('"', "&quot;");
    format!(
        "<!doctype html><meta name=\"referrer\" content=\"no-referrer\">\
         <meta http-equiv=\"refresh\" content=\"0; url={address}\">"
    )
}

pub(crate) fn kind(request: &WebResourceRequest) -> RequestKind {
    if request.is_for_main_frame {
        return RequestKind::Page;
    }
    match request.destination.as_str() {
        "frame" | "iframe" => RequestKind::Frame,
        "script" | "worker" | "sharedworker" | "serviceworker" => RequestKind::Script,
        "style" => RequestKind::Style,
        "image" => RequestKind::Image,
        "font" => RequestKind::Font,
        "audio" | "video" | "track" => RequestKind::Media,
        "object" | "embed" => RequestKind::Object,
        "" => RequestKind::Data,
        _ => RequestKind::Other,
    }
}

/// Handles requests from background workers, which belong to no page.
pub(crate) struct Workers(pub(crate) Rules);

impl ServoDelegate for Workers {
    fn load_web_resource(&self, load: WebResourceLoad) {
        let page = load.request().referrer_url.clone().map(|url| url.into_url());
        answer(&self.0, load, page);
    }
}
