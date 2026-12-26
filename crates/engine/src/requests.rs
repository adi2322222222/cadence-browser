//! Asks the browser's rules about every page before it is loaded, and about files that the person
//! wants. The network asks them about everything else by itself, see `check_part` in the gate.

use hedgewren_core::{Request, RequestKind, Url, Verdict};
use hedgewren_gate::{Asker, Decision, Errand, Rules, decide, is_errand, kind};
use http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue};
use servo::{ServoDelegate, WebResourceLoad, WebResourceRequest, WebResourceResponse};

/// Carries out what the browser decided about a request.
pub(crate) fn carry_out(load: WebResourceLoad, decision: &Decision) {
    match decision {
        Decision::Internal | Decision::Send => {}
        Decision::Skip | Decision::Block(..) => block(load),
        Decision::OpenInstead(address) => {
            let headers = HeaderMap::from_iter([
                (CONTENT_TYPE, HeaderValue::from_static("text/html")),
                // Without this, the next address would look as if its own site had asked for it,
                // and would get cookies that are only meant for that. A sandboxed page can only move
                // on by itself if scripts are allowed; it has none.
                (CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox allow-scripts")),
            ]);
            let url = load.request().url.clone().into_url();
            let mut answer = load.intercept(WebResourceResponse::new(url).headers(headers));
            answer.send_body_data(page_that_opens(address).into_bytes());
            answer.finish();
        }
    }
}

/// Decides about a page, or about a file that the person asked for. `page` is the page in the tab,
/// if there is one.
pub(crate) fn judge(
    rules: &Rules,
    request: &WebResourceRequest,
    page: Option<Url>,
    asker: Asker,
) -> Decision {
    let asked = Request {
        url: request.url.clone().into_url(),
        page,
        kind: kind(request.destination),
        method: request.method.as_str().to_owned(),
        asked_by_person: asker == Asker::Person,
    };
    match decide(rules, &asked, asker) {
        // A page that leads somewhere else would become the file.
        Decision::OpenInstead(_) if is_errand(&request.headers) => Decision::Send,
        decision => decision,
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
    if let Verdict::OpenInstead(address) = rules.judge(&request) {
        errand.address = address;
    }
    errand
}

fn block(load: WebResourceLoad) {
    let request = load.request();
    let address = request.url.clone().into_url();
    if kind(request.destination) == RequestKind::Page && !is_errand(&request.headers) {
        // Servo would wait forever for a page whose request was cancelled. An empty page takes the
        // place of the answer instead, and the browser covers it with a message.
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

/// Handles pages whose tab has just closed.
pub(crate) struct Closed(pub(crate) Rules);

impl ServoDelegate for Closed {
    fn load_web_resource(&self, load: WebResourceLoad) {
        let request = load.request();
        let page = request.referrer_url.clone().map(|url| url.into_url());
        let decision = judge(&self.0, request, page, Asker::read(&request.headers));
        carry_out(load, &decision);
    }
}
