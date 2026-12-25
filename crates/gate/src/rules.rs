//! Decides about every request before it leaves this computer.
//!
//! The window decides about pages, because it knows what the person wanted. For everything inside a
//! page, the network asks here and doesn't wait for the window, which may be busy with drawing.

use std::sync::Arc;

use hedgewren_core::{Request, RequestKind, Url, Verdict};
use net_traits::request::{self, Destination};

use crate::news::{self, News, Page};
use crate::{Asker, errand};

/// The browser's own rules. They run for every request, on any thread, so they have to be quick.
/// Only a page can open another address instead.
pub type Rules = Arc<dyn Fn(&Request) -> Verdict + Send + Sync>;

/// What happens to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// It never touches the network, so nobody needs to know about it.
    Internal,
    Send,
    /// It stays here, although no rule is against it.
    Skip,
    Block,
    /// This address opens in the tab instead.
    OpenInstead(Url),
}

/// What the network does with a part of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    GoOn,
    Cancel,
    /// Servo waits forever for a frame whose request was cancelled, and the page around it never
    /// finishes loading. An empty page takes the place of the answer instead.
    EmptyPage,
}

/// Decides about a request that `asker` sends.
///
/// Hedgewren can't play video or sound yet, so it never loads them. Servo would wait forever for a
/// player to start, and the page would never finish loading.
pub fn decide(rules: &Rules, request: &Request, asker: Asker) -> Decision {
    let is_media = request.kind == RequestKind::Media;
    match request.url.scheme() {
        "about" | "blob" | "data" if is_media => return Decision::Skip,
        "about" | "blob" | "data" => return Decision::Internal,
        "http" | "https" | "ws" | "wss" => {}
        // A website must never reach local files or anything else.
        _ => return Decision::Block,
    }
    if asker == Asker::Stranger {
        return Decision::Block;
    }
    match rules(request) {
        Verdict::Allow if is_media => Decision::Skip,
        Verdict::Allow => Decision::Send,
        Verdict::Block => Decision::Block,
        Verdict::OpenInstead(address) => Decision::OpenInstead(address),
    }
}

/// Decides about a part of a page, such as a picture, a script or a frame, and tells the browser.
///
/// Returns nothing if the window has to decide: about the page in a tab, and about files that the
/// person asked for.
pub fn check_part(request: &request::Request) -> Option<Reply> {
    if request.destination == Destination::Document || errand::is_known(request) {
        return None;
    }
    // Without the browser there are no rules.
    let Some(rules) = news::rules() else { return Some(Reply::Cancel) };
    let tab = request.target_webview_id;
    let decision = decide_part(rules, request, tab.and_then(news::page_in));
    let blocked = decision == Decision::Block;
    if let (Some(tab), Decision::Send | Decision::Block) = (tab, &decision) {
        let url = request.current_url().into_url();
        news::tell(tab, News::Requested { url, blocked });
    }
    Some(match decision {
        Decision::Internal | Decision::Send => Reply::GoOn,
        _ if kind(request.destination) == RequestKind::Frame => Reply::EmptyPage,
        _ => Reply::Cancel,
    })
}

/// `page` is the one in the tab. Background workers belong to no tab, and the tab of other requests
/// may just have closed.
fn decide_part(rules: &Rules, request: &request::Request, page: Option<Page>) -> Decision {
    let url = request.current_url().into_url();
    let kind = kind(request.destination);
    // Servo asks for this icon if a page names none. The site must not hear that from a page that
    // was blocked. Once the tab is closed, nobody knows any more whether its page was, and no worker
    // asks for it.
    let is_unnamed_icon = kind == RequestKind::Image && url.path() == "/favicon.ico";
    if is_unnamed_icon && page.as_ref().is_none_or(|page| page.is_empty) {
        return Decision::Skip;
    }
    let page = match page {
        Some(page) => page.address,
        None => request.referrer.to_url().map(|address| address.clone().into_url()),
    };
    let method = request.method.as_str().to_owned();
    let asked = Request { url, page, kind, method, asked_by_person: false };
    decide(rules, &asked, Asker::of(request))
}

pub fn kind(destination: Destination) -> RequestKind {
    match destination {
        Destination::Document => RequestKind::Page,
        Destination::Frame | Destination::IFrame => RequestKind::Frame,
        Destination::Script
        | Destination::Worker
        | Destination::SharedWorker
        | Destination::ServiceWorker => RequestKind::Script,
        Destination::Style => RequestKind::Style,
        Destination::Image => RequestKind::Image,
        Destination::Font => RequestKind::Font,
        Destination::Audio | Destination::Video | Destination::Track => RequestKind::Media,
        Destination::Object | Destination::Embed => RequestKind::Object,
        Destination::None => RequestKind::Data,
        _ => RequestKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use net_traits::request::Referrer;

    use super::*;
    use crate::test_requests::{request, site, url};

    const NEWS: &str = "https://www.news.example/";
    const ADS: &str = "https://ads.example/";
    const HOME: &str = "http://127.0.0.1:3000/";

    /// Blocks everything from the advertiser, but only on this page.
    fn rules_for(page: &'static str) -> Rules {
        Arc::new(move |request| {
            assert!(!request.asked_by_person);
            let is_there = request.page.as_ref().is_some_and(|there| there.as_str() == page);
            if is_there && request.url.as_str().starts_with(ADS) {
                Verdict::Block
            } else {
                Verdict::Allow
            }
        })
    }

    fn part(address: &str, kind: Destination) -> request::Request {
        let mut part = request(address, kind, NEWS).build();
        part.client.as_mut().unwrap().network_partition_key = Some(site(NEWS));
        part
    }

    fn at(address: &str) -> Option<Page> {
        Some(Page { address: Url::parse(address).ok(), is_empty: false })
    }

    #[test]
    fn the_rules_hear_about_the_page_in_the_tab() {
        let rules = rules_for(NEWS);
        for kind in [Destination::Script, Destination::Image, Destination::IFrame] {
            let ad = part(ADS, kind);
            assert_eq!(decide_part(&rules, &ad, at(NEWS)), Decision::Block);
            assert_eq!(decide_part(&rules, &ad, at("https://other.example/")), Decision::Send);
            assert_eq!(decide_part(&rules, &part(NEWS, kind), at(NEWS)), Decision::Send);
        }
        // A worker belongs to the page that it says it comes from.
        let mut ad = part(ADS, Destination::Script);
        ad.referrer = Referrer::ReferrerUrl(url(NEWS));
        assert_eq!(decide_part(&rules, &ad, None), Decision::Block);
    }

    #[test]
    fn a_page_reaches_only_websites() {
        let rules = rules_for(NEWS);
        let part = |address, kind| decide_part(&rules, &part(address, kind), at(NEWS));
        for kind in [Destination::None, Destination::Image, Destination::IFrame] {
            assert_eq!(part(HOME, kind), Decision::Block);
            assert_eq!(part("file:///etc/passwd", kind), Decision::Block);
            assert_eq!(part("ftp://files.example/", kind), Decision::Block);
            assert_eq!(part("data:text/html,hello", kind), Decision::Internal);
            assert_eq!(part("wss://chat.example/", kind), Decision::Send);
        }
    }

    #[test]
    fn films_stay_away() {
        let rules = rules_for(NEWS);
        for address in [NEWS, "data:video/mp4,"] {
            let film = part(address, Destination::Video);
            assert_eq!(decide_part(&rules, &film, at(NEWS)), Decision::Skip);
        }
        let ad = part(ADS, Destination::Video);
        assert_eq!(decide_part(&rules, &ad, at(NEWS)), Decision::Block);
    }

    #[test]
    fn a_blocked_page_asks_for_no_icon() {
        let rules = rules_for(NEWS);
        let icon = part("https://www.news.example/favicon.ico", Destination::Image);
        assert_eq!(decide_part(&rules, &icon, at(NEWS)), Decision::Send);
        let empty = Page { is_empty: true, ..at(NEWS).unwrap() };
        assert_eq!(decide_part(&rules, &icon, Some(empty)), Decision::Skip);
        // The tab is closed.
        assert_eq!(decide_part(&rules, &icon, None), Decision::Skip);
    }

    #[test]
    fn the_window_decides_about_pages() {
        assert_eq!(check_part(&part(NEWS, Destination::Document)), None);
    }
}
