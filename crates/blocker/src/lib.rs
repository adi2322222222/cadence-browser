//! Decides which requests are ads or trackers, using EasyList and EasyPrivacy.
//!
//! See `lists/README.md` for the lists, their licence and how to update them.

use cadence_core::{Request, RequestKind};

/// The lists, prepared by the build script.
static RULES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rules.dat"));

pub struct Blocker(adblock::Engine);

impl Default for Blocker {
    fn default() -> Self {
        let mut engine = adblock::Engine::new_with_filter_set(adblock::FilterSet::new(false));
        engine.deserialize(RULES).expect("the build script wrote these rules with the same code");
        Self(engine)
    }
}

impl Blocker {
    /// Whether the lists say that `request` is an ad or a tracker.
    pub fn blocks(&self, request: &Request) -> bool {
        let kind = match request.kind {
            // The person asked for this page, so it always opens.
            RequestKind::Page => return false,
            RequestKind::Frame => "subdocument",
            RequestKind::Script => "script",
            RequestKind::Style => "stylesheet",
            RequestKind::Image => "image",
            RequestKind::Font => "font",
            RequestKind::Media => "media",
            RequestKind::Object => "object",
            RequestKind::Data => "xmlhttprequest",
            RequestKind::Other => "other",
        };
        let page = request.page.as_ref().map_or("", |page| page.as_str());
        adblock::request::Request::new(request.url.as_str(), page, kind, &request.method)
            .is_ok_and(|request| self.0.check_network_request(&request).should_block())
    }
}

#[cfg(test)]
mod tests {
    use cadence_core::Url;

    use super::*;

    fn blocks(kind: RequestKind, url: &str, page: &str) -> bool {
        Blocker::default().blocks(&Request {
            url: Url::parse(url).unwrap(),
            page: Url::parse(page).ok(),
            kind,
            method: "GET".to_owned(),
        })
    }

    /// Every address in this file has to be blocked, as the plan for this phase demands.
    #[test]
    fn blocks_every_known_tracker() {
        let list = include_str!("../tests/trackers.txt");
        let mut missed = Vec::new();
        for line in list.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (kind, url) = line.split_once(' ').unwrap();
            let kind = match kind {
                "script" => RequestKind::Script,
                "image" => RequestKind::Image,
                "frame" => RequestKind::Frame,
                "data" => RequestKind::Data,
                other => panic!("unknown kind {other}"),
            };
            if !blocks(kind, url, "https://news.example/") {
                missed.push(line);
            }
        }
        assert!(missed.is_empty(), "not blocked: {missed:#?}");
    }

    #[test]
    fn leaves_ordinary_requests_alone() {
        let page = "https://en.wikipedia.org/wiki/Rust";
        for (kind, url) in [
            (RequestKind::Script, "https://en.wikipedia.org/w/load.php?modules=startup"),
            (RequestKind::Image, "https://upload.wikimedia.org/wikipedia/commons/a/a9/x.jpg"),
            (RequestKind::Style, "https://cdnjs.cloudflare.com/ajax/libs/normalize/8.0.1/n.css"),
        ] {
            assert!(!blocks(kind, url, page), "{url}");
        }
    }

    #[test]
    fn a_page_someone_asked_for_always_opens() {
        let ad = "https://googleads.g.doubleclick.net/pagead/ads?client=ca-pub-1234";
        assert!(blocks(RequestKind::Frame, ad, "https://news.example/"));
        assert!(!blocks(RequestKind::Page, ad, "https://news.example/"));
    }

    #[test]
    fn requests_that_belong_to_no_page_are_still_checked() {
        assert!(blocks(RequestKind::Script, "https://www.google-analytics.com/analytics.js", ""));
    }
}
