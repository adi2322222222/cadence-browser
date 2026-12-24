//! Asks the browser's rules about every request before it leaves this computer.

use std::rc::Rc;

use hedgewren_core::{Request, RequestKind, Url, Verdict};
use hedgewren_gate::{Asker, Errand, is_errand};
use http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue};
use servo::{ServoDelegate, WebResourceLoad, WebResourceRequest, WebResourceResponse};

/// Decides about a request. It runs for every request, one after the other, so it has to be quick.
pub type Rules = Rc<dyn Fn(&Request) -> Verdict>;

/// What happened to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It never touches the network, so nobody needs to know about it.
    Internal,
    Sent,
    Blocked,
    /// A tiny page takes its place and moves on to this address.
    Replaced {
        by: Url,
        asker: Asker,
    },
}

/// Answers a request according to `rules`. `page` is the page in the tab, if there is one.
/// `asker` is who really asked, if the request itself can't tell.
///
/// Hedgewren can't play video or sound yet, so it never loads them. Servo would wait forever for a
/// player to start, and the page would never finish loading.
pub(crate) fn answer(
    rules: &Rules,
    load: WebResourceLoad,
    page: Option<Url>,
    asker: Option<Asker>,
) -> Outcome {
    let request = load.request();
    match request.url.scheme() {
        "about" | "blob" | "data" => {
            if kind(request) == RequestKind::Media {
                block(load);
            }
            return Outcome::Internal;
        }
        "http" | "https" | "ws" | "wss" => {}
        // A website must never reach local files or anything else.
        _ => {
            block(load);
            return Outcome::Blocked;
        }
    }
    let asker = asker.unwrap_or_else(|| Asker::read(&request.headers));
    if asker == Asker::Stranger {
        block(load);
        return Outcome::Blocked;
    }
    let is_errand = is_errand(&request.headers);
    let request = Request {
        url: request.url.clone().into_url(),
        page,
        kind: kind(request),
        method: request.method.as_str().to_owned(),
        asked_by_person: asker == Asker::Person,
    };
    match rules(&request) {
        Verdict::Allow if request.kind == RequestKind::Media => {
            block(load);
            Outcome::Internal
        }
        Verdict::Allow => Outcome::Sent,
        // A page that leads somewhere else would become the file.
        Verdict::OpenInstead(_) if is_errand => Outcome::Sent,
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
            Outcome::Replaced { by: address, asker }
        }
    }
}

/// The same errand for an address without tracking codes.
pub(crate) fn without_codes(rules: &Rules, mut errand: Errand) -> Errand {
    if errand.is_picture || !matches!(errand.address.scheme(), "http" | "https") {
        return errand;
    }
    let request = Request {
        url: errand.address.clone(),
        page: Some(errand.address.clone()),
        kind: RequestKind::Page,
        method: "GET".to_owned(),
        asked_by_person: errand.page.is_none(),
    };
    if let Verdict::OpenInstead(address) = rules(&request) {
        errand.address = address;
    }
    errand
}

fn block(load: WebResourceLoad) {
    let request = load.request();
    let address = request.url.clone().into_url();
    let is_in_page = matches!(kind(request), RequestKind::Page | RequestKind::Frame);
    if is_in_page && !is_errand(&request.headers) {
        // Servo waits forever for a frame whose request was cancelled, and the page around it
        // never finishes loading. An empty page takes the place of the answer instead. In a tab,
        // the browser covers it with a message.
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

/// Whether Servo asks for the icon of a page that names none.
pub(crate) fn is_unnamed_icon(request: &WebResourceRequest) -> bool {
    request.url.path() == "/favicon.ico" && kind(request) == RequestKind::Image
}

/// Handles requests that belong to no tab. They come from background workers, or from a page whose
/// tab has just closed.
pub(crate) struct Workers(pub(crate) Rules);

impl ServoDelegate for Workers {
    fn load_web_resource(&self, load: WebResourceLoad) {
        // No worker asks for this, so a tab closed while Servo was about to. Nobody knows any more
        // whether its page was blocked, and the site must not hear from a page that was.
        if is_unnamed_icon(load.request()) {
            block(load);
            return;
        }
        let page = load.request().referrer_url.clone().map(|url| url.into_url());
        answer(&self.0, load, page, None);
    }
}
