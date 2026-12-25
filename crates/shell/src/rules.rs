//! What the browser does with every request.

use std::sync::Arc;

use hedgewren_blocker::Blocker;
use hedgewren_core::{Request, RequestKind, Verdict, without_tracking_codes};
use hedgewren_engine::Rules;

pub fn rules() -> Rules {
    let blocker = Blocker::default();
    Arc::new(move |request| decide(&blocker, request))
}

fn decide(blocker: &Blocker, request: &Request) -> Verdict {
    if blocker.blocks(request) {
        return Verdict::Block;
    }
    // Anything but a plain visit carries data that a second visit would lose.
    if request.kind == RequestKind::Page
        && request.method == "GET"
        && let Some(clean) = without_tracking_codes(&request.url)
    {
        return Verdict::OpenInstead(clean);
    }
    Verdict::Allow
}

#[cfg(test)]
mod tests {
    use hedgewren_core::Url;

    use super::*;

    fn verdict(kind: RequestKind, method: &str, url: &str) -> Verdict {
        decide(
            &Blocker::default(),
            &Request {
                url: Url::parse(url).unwrap(),
                page: Url::parse("https://news.example/").ok(),
                kind,
                method: method.to_owned(),
                asked_by_person: false,
            },
        )
    }

    #[test]
    fn only_visits_to_pages_lose_their_tracking_codes() {
        let url = "https://example.com/?a=1&utm_source=x";
        let clean = Url::parse("https://example.com/?a=1").unwrap();
        assert_eq!(verdict(RequestKind::Page, "GET", url), Verdict::OpenInstead(clean));
        assert_eq!(verdict(RequestKind::Page, "POST", url), Verdict::Allow);
        assert_eq!(verdict(RequestKind::Image, "GET", url), Verdict::Allow);
    }

    #[test]
    fn trackers_are_blocked() {
        let url = "https://www.google-analytics.com/analytics.js";
        assert_eq!(verdict(RequestKind::Script, "GET", url), Verdict::Block);
    }
}
