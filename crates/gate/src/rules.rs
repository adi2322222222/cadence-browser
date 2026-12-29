//! Decides about every request before it leaves this computer.
//!
//! The window decides about pages, because it knows what the person wanted. For everything inside a
//! page, the network asks here and doesn't wait for the window, which may be busy with drawing.

use std::sync::Arc;

use content_security_policy::{CspList, PolicyDisposition, PolicySource};
use hedgewren_core::{Dressing, Judge, Request, RequestKind, StandIn, Unwanted, Url, Verdict};
use http::header::{CONTENT_SECURITY_POLICY, HeaderValue};
use net_traits::request::{self, Destination, RequestMode};
use net_traits::response::Response;
use servo_base::id::WebViewId;
use servo_url::{Host, ImmutableOrigin, ServoUrl};

use crate::news::{self, Failure, News, Page};
use crate::route::aliases;
use crate::{Asker, clean, early, errand, fence, site};

/// The browser's own rules.
pub type Rules = Arc<dyn Judge>;

/// What happens to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// It never touches the network, so nobody needs to know about it.
    Internal,
    Send,
    /// It stays here, although no rule is against it.
    Skip,
    /// A page can get something in its place that does nothing.
    Block(Unwanted, Option<StandIn>),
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
    /// Pages often wait for a script that was blocked. This one takes its place.
    StandIn(StandIn),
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
        _ => return Decision::Block(Unwanted::AtHome, None),
    }
    match asker {
        Asker::Stranger => return Decision::Block(Unwanted::AtHome, None),
        Asker::Escape => return Decision::Block(Unwanted::Escape, None),
        Asker::Person | Asker::Page | Asker::Neighbor => {}
    }
    match rules.judge(request) {
        Verdict::Allow if is_media => Decision::Skip,
        Verdict::Allow => Decision::Send,
        Verdict::Block(why, stand_in) => Decision::Block(why, stand_in),
        Verdict::OpenInstead(address) => Decision::OpenInstead(address),
    }
}

/// Decides about a part of a page, such as a picture, a script or a frame, and tells the browser.
///
/// Returns nothing if the window has to decide: about the page in a tab, and about files that the
/// person asked for. What an agent reads without a tab is decided here.
pub fn check_part(request: &request::Request) -> Option<Reply> {
    let is_reading = errand::is_reading(request);
    if !is_reading && (request.destination == Destination::Document || errand::is_known(request)) {
        return None;
    }
    // Without the browser there are no rules.
    let Some(rules) = news::rules() else { return Some(Reply::Cancel) };
    let tab = request.target_webview_id;
    if tab.is_some_and(|tab| clean::does_without(tab, request.destination)) {
        return Some(Reply::Cancel);
    }
    let decision = decide_part(rules, request, tab.and_then(news::page_in));
    let blocked = match decision {
        Decision::Block(why, _) => Some(why),
        _ => None,
    };
    if let (Some(tab), Decision::Send | Decision::Block(..)) = (tab, &decision) {
        let url = request.current_url().into_url();
        news::tell(tab, News::Requested { url, blocked });
        if let Some(why) = blocked {
            news::note_blocked(tab, request, why);
        }
    }
    if decision == Decision::Send {
        fence::uses(request);
    }
    if let Some(why) = blocked.filter(|_| is_reading) {
        errand::refuse(request, Failure::of(why));
    }
    Some(match decision {
        // Only a page can go there instead.
        Decision::OpenInstead(_) if is_reading => Reply::GoOn,
        Decision::Internal | Decision::Send => Reply::GoOn,
        Decision::Block(_, Some(stand_in)) => Reply::StandIn(stand_in),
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
    let mut asked = Request { url, page, kind, method, asked_by_person: false };
    let decision = decide(rules, &asked, Asker::of(request));
    if decision != Decision::Send {
        return decision;
    }
    let aliases = asked.url.host().map(|host| aliases(&host)).unwrap_or_default();
    for alias in aliases {
        if asked.url.set_host(Some(&alias)).is_ok()
            && let Verdict::Block(why, stand_in) = rules.judge(&asked)
        {
            return Decision::Block(why, stand_in);
        }
    }
    decision
}

/// What a website hears about the page that someone comes from. Another website only hears the name of
/// the first one, or nothing at all.
pub fn shorten_referrer(referrer: ServoUrl, address: &ServoUrl) -> Option<ServoUrl> {
    let hides =
        is_onion(&referrer.origin()) || news::rules().is_none_or(|rules| rules.hides_referrer());
    shorten(referrer, address, hides)
}

/// Whether the website at `address` must not hear who asks. The name of an onion site is often a
/// secret, and others don't need to know that someone just came from there.
pub fn hides_origin(origin: &ImmutableOrigin, address: &ServoUrl) -> bool {
    is_onion(origin) && site(origin) != site(&address.origin())
}

fn is_onion(origin: &ImmutableOrigin) -> bool {
    matches!(origin.host(), Some(Host::Domain(name)) if hedgewren_core::is_onion(name))
}

fn shorten(mut referrer: ServoUrl, address: &ServoUrl, hides: bool) -> Option<ServoUrl> {
    if site(&referrer.origin()) == site(&address.origin()) {
        return Some(referrer);
    }
    if hides {
        return None;
    }
    referrer.as_mut_url().set_path("");
    referrer.as_mut_url().set_query(None);
    Some(referrer)
}

/// What the page at `address` gets from the browser before its own parts. `is_whole` is whether it
/// fills the tab.
pub fn dress(tab: WebViewId, address: &ServoUrl, is_whole: bool) -> Dressing {
    let (Some(rules), "http" | "https") = (news::rules(), address.scheme()) else {
        return Dressing::default();
    };
    let address = address.clone().into_url();
    let around = if is_whole {
        Some(address.clone())
    } else {
        news::page_in(tab).and_then(|page| page.address)
    };
    rules.dress(&address, around.as_ref())
}

/// Gives a page or a frame the policy that the rules have for it. Several policies count together, so
/// this never takes a protection away that the website chose itself.
pub fn add_policy(request: &request::Request, response: &mut Response) {
    if request.mode == RequestMode::Navigate {
        add_own_policy(request, response);
        early::note(request, response);
    }
}

fn add_own_policy(request: &request::Request, response: &mut Response) {
    let Some(rules) = news::rules() else { return };
    let url = request.current_url().into_url();
    let kind = kind(request.destination);
    let page = if kind == RequestKind::Page {
        Some(url.clone())
    } else {
        request.target_webview_id.and_then(news::page_in).and_then(|page| page.address)
    };
    let method = request.method.as_str().to_owned();
    let asked = Request { url, page, kind, method, asked_by_person: false };
    let Some(policy) = rules.policy(&asked) else { return };
    let Ok(policy) = HeaderValue::from_str(&without_reports(&policy)) else { return };
    if let Some(inside) = &mut response.internal_response {
        inside.headers.append(CONTENT_SECURITY_POLICY, policy.clone());
    }
    response.headers.append(CONTENT_SECURITY_POLICY, policy);
}

/// The same policy without the parts that name someone who hears about it when a page breaks it. That
/// would tell them which page is open. The rules come from lists that others write, and the website's
/// own policy may still have such parts.
fn without_reports(policy: &str) -> String {
    let mut all = CspList::parse(policy, PolicySource::Header, PolicyDisposition::Enforce);
    for policy in &mut all.0 {
        policy.directive_set.retain(|part| !["report-uri", "report-to"].contains(&&*part.name));
    }
    all.0.retain(|policy| !policy.directive_set.is_empty());
    all.to_string()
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
    const AD: Decision = Decision::Block(Unwanted::Ad, None);
    const HOME: &str = "http://127.0.0.1:3000/";

    /// Blocks everything from the advertiser, but only on this page.
    fn rules_for(page: &'static str) -> Rules {
        Arc::new(move |request: &Request| {
            assert!(!request.asked_by_person);
            let is_there = request.page.as_ref().is_some_and(|there| there.as_str() == page);
            if is_there && request.url.as_str().starts_with(ADS) {
                Verdict::Block(Unwanted::Ad, None)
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
            assert_eq!(decide_part(&rules, &ad, at(NEWS)), AD);
            assert_eq!(decide_part(&rules, &ad, at("https://other.example/")), Decision::Send);
            assert_eq!(decide_part(&rules, &part(NEWS, kind), at(NEWS)), Decision::Send);
        }
        // A worker belongs to the page that it says it comes from.
        let mut ad = part(ADS, Destination::Script);
        ad.referrer = Referrer::ReferrerUrl(url(NEWS));
        assert_eq!(decide_part(&rules, &ad, None), AD);
    }

    #[test]
    fn a_page_reaches_only_websites() {
        let rules = rules_for(NEWS);
        let part = |address, kind| decide_part(&rules, &part(address, kind), at(NEWS));
        for kind in [Destination::None, Destination::Image, Destination::IFrame] {
            assert_eq!(part(HOME, kind), Decision::Block(Unwanted::AtHome, None));
            assert_eq!(part("file:///etc/passwd", kind), Decision::Block(Unwanted::AtHome, None));
            assert_eq!(part("ftp://files.example/", kind), Decision::Block(Unwanted::AtHome, None));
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
        assert_eq!(decide_part(&rules, &ad, at(NEWS)), AD);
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
    fn a_policy_of_the_rules_tells_nobody() {
        for (policy, left) in [
            ("worker-src 'none'; Frame-Src *;", "worker-src 'none'; frame-src *"),
            ("img-src *;\tReport-URI //ads.example/ a", "img-src *"),
            (
                "report-to ads, img-src 'none';report-to ads,,font-src *",
                "img-src 'none',font-src *",
            ),
            ("report-uri https://ads.example/", ""),
        ] {
            assert_eq!(without_reports(policy), left);
        }
    }

    #[test]
    fn another_website_hears_at_most_a_name() {
        let page = url("https://www.news.example/story?id=1");
        for address in ["https://www.news.example/", "https://cdn.news.example/a.js"] {
            assert_eq!(shorten(page.clone(), &url(address), true), Some(page.clone()));
        }
        let name = url("https://www.news.example/");
        assert_eq!(shorten(page.clone(), &url(ADS), false), Some(name));
        assert_eq!(shorten(page, &url(ADS), true), None);
    }

    #[test]
    fn nobody_hears_the_name_of_an_onion_site() {
        let secret = url("http://www.secret.onion/page");
        for (address, hides) in [
            ("http://secret.onion/", false),
            ("https://cdn.secret.onion/a.js", false),
            (NEWS, true),
            ("http://other.onion/", true),
        ] {
            assert_eq!(hides_origin(&secret.origin(), &url(address)), hides, "{address}");
            let referrer = shorten_referrer(secret.clone(), &url(address));
            assert_eq!(referrer.is_none(), hides, "{address}");
        }
        assert!(!hides_origin(&url(NEWS).origin(), &url(ADS)));
        assert!(!hides_origin(&url("https://myonion/").origin(), &url(ADS)));
    }

    #[test]
    fn the_window_decides_about_pages() {
        assert_eq!(check_part(&part(NEWS, Destination::Document)), None);
    }
}
