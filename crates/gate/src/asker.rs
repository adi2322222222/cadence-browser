//! Tells the browser who asked for something, because Servo doesn't.

use http::{HeaderMap, HeaderName, HeaderValue};
use net_traits::request::{Destination, Origin, Request};
use servo_url::ServoUrl;

use crate::gate::is_led_from_outside;
use crate::home::{is_at_home, is_closed};
use crate::{errand, fence, site, tab};

/// Only the browser's copy of a request has this. It never goes to a website.
const NOTE: HeaderName = HeaderName::from_static("hedgewren-asker");
const PERSON: HeaderValue = HeaderValue::from_static("person");
const PAGE: HeaderValue = HeaderValue::from_static("page");
const NEIGHBOR: HeaderValue = HeaderValue::from_static("neighbor");
const ESCAPE: HeaderValue = HeaderValue::from_static("escape");

/// Who wants something from the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    /// The person typed the address of this page, or opened it from a list.
    Person,
    Page,
    /// A page from the person's own computer or home network that wants something there.
    Neighbor,
    /// A website that wants something from the person's own computer or home network. The programs
    /// there often do whatever they are asked, because they don't expect anyone else. In a tab that an
    /// agent uses, this also stands for the agent.
    Stranger,
    /// A page in which an agent ran a script, and which wants something from a new website.
    Escape,
}

impl Asker {
    pub(crate) fn of(request: &Request) -> Self {
        let client = request.client.as_ref();
        let page = client.and_then(|client| match &client.origin {
            Origin::Origin(origin) => Some(origin),
            Origin::Client => None,
        });
        let is_page_from_home = page.and_then(|page| page.host()).is_some_and(is_at_home);
        let leads_home =
            |url: &ServoUrl| url.host().is_some_and(|host| is_at_home(&host.to_owned()));
        let to_home = leads_home(&request.current_url());
        // The person or a page at home only asked for the first address, and its owner chose this one.
        let is_led = is_led_from_outside(request)
            || request.url_list.iter().any(|before| !leads_home(&before.url()));
        if to_home && (is_led || is_closed(request.target_webview_id)) {
            return Self::Stranger;
        }
        if fence::stops(request) {
            return Self::Escape;
        }

        if request.destination == Destination::Document {
            // The gate writes down which site asked for a page, unless the person did.
            if client.is_none_or(|client| client.network_partition_key.is_none()) {
                return Self::Person;
            }
            // Even a visit can change something there. Some sign-ins end with one, so the person
            // can still open the page.
            return match (to_home, is_page_from_home) {
                (false, _) => Self::Page,
                (true, true) => Self::Neighbor,
                (true, false) => Self::Stranger,
            };
        }
        // The page around it has to be from home too, or belong to the same owner.
        let is_tab_from_home =
            tab(request).is_some_and(|tab| is_at_home(&tab) || page.and_then(site) == Some(tab));
        match (to_home, is_page_from_home && is_tab_from_home) {
            (false, _) => Self::Page,
            (true, true) => Self::Neighbor,
            (true, false) => Self::Stranger,
        }
    }

    /// Reads the note in the headers that [`headers_with_asker`] made.
    pub fn read(headers: &HeaderMap) -> Self {
        match headers.get(NOTE) {
            Some(note) if note == PERSON => Self::Person,
            Some(note) if note == PAGE => Self::Page,
            Some(note) if note == NEIGHBOR => Self::Neighbor,
            Some(note) if note == ESCAPE => Self::Escape,
            _ => Self::Stranger,
        }
    }
}

/// Whether a website wants something from the person's home. Looking up a name can change this.
pub fn is_stranger(request: &Request) -> bool {
    Asker::of(request) == Asker::Stranger
}

/// The headers of a request with a note about who asked, for the browser and nobody else.
pub fn headers_with_asker(request: &Request) -> HeaderMap {
    let mut headers = request.headers.clone();
    let note = match Asker::of(request) {
        Asker::Person => PERSON,
        Asker::Page => PAGE,
        Asker::Neighbor => NEIGHBOR,
        Asker::Escape => ESCAPE,
        Asker::Stranger => HeaderValue::from_static("stranger"),
    };
    // Replaces what a page may have written there.
    headers.insert(NOTE, note);
    errand::note(request, &mut headers);
    headers
}

#[cfg(test)]
mod tests {
    use http::Method;
    use net_traits::blob_url_store::UrlWithBlobClaim;
    use servo_base::id::{
        BrowsingContextId, PipelineNamespaceId, TEST_BROWSING_CONTEXT_INDEX, TEST_WEBVIEW_ID,
        WebViewId,
    };

    use super::*;
    use crate::home::{close_home, learn, unknown_name};
    use crate::test_requests::{request, site, url};

    const NEWS: &str = "https://www.news.example/";
    const HOME: &str = "http://127.0.0.1:3000/";
    const ROUTER: &str = "https://192.168.0.1/";

    /// Who asks if a page of `page` in a tab with `tab` wants `address`.
    fn asker(address: &str, kind: Destination, page: &str, tab: &str) -> Asker {
        let mut request = request(address, kind, page).build();
        request.client.as_mut().unwrap().network_partition_key = Some(site(tab));
        Asker::read(&headers_with_asker(&request))
    }

    #[test]
    fn websites_reach_nothing_at_home() {
        for address in [
            HOME,
            ROUTER,
            "ws://localhost:9000/",
            "http://app.localhost/",
            "https://printer.local/",
            "https://printer/",
            "https://router.home.arpa/",
            "https://100.101.102.103/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "https://0.0.0.0/",
            "https://[fe80::1]/",
        ] {
            for kind in [Destination::None, Destination::Image, Destination::IFrame] {
                assert_eq!(asker(address, kind, NEWS, NEWS), Asker::Stranger, "{address}");
                // An advertiser inside a page at home, and a frame from home inside a website.
                assert_eq!(asker(address, kind, NEWS, HOME), Asker::Stranger, "{address}");
                assert_eq!(asker(address, kind, HOME, NEWS), Asker::Stranger, "{address}");
                assert_eq!(asker(address, kind, HOME, HOME), Asker::Neighbor, "{address}");
            }
        }
        assert_eq!(asker(NEWS, Destination::Image, NEWS, NEWS), Asker::Page);
        assert_eq!(asker(NEWS, Destination::Image, HOME, HOME), Asker::Page);
    }

    #[test]
    fn a_name_on_the_internet_can_belong_to_a_device_at_home() {
        const NAS: &str = "https://nas.family.example/";
        const FAMILY: &str = "https://www.family.example/";
        let ask = |kind, page, tab| asker(NAS, kind, page, tab);
        assert_eq!(ask(Destination::Image, NEWS, NEWS), Asker::Page);
        assert_eq!(
            unknown_name(&request(NAS, Destination::Image, NEWS).build()).as_deref(),
            Some("nas.family.example")
        );
        learn("nas.family.example", vec!["192.168.0.7:0".parse().unwrap()]);
        learn("www.family.example", vec!["203.0.113.7:0".parse().unwrap()]);
        assert_eq!(unknown_name(&request(NAS, Destination::Image, NEWS).build()), None);

        for kind in [Destination::None, Destination::Image, Destination::IFrame] {
            assert_eq!(ask(kind, NEWS, NEWS), Asker::Stranger);
            assert_eq!(ask(kind, FAMILY, FAMILY), Asker::Stranger);
            assert_eq!(ask(kind, NAS, NEWS), Asker::Stranger);
            assert_eq!(ask(kind, NAS, NAS), Asker::Neighbor);
            assert_eq!(asker(HOME, kind, NAS, NAS), Asker::Neighbor);
        }
        let form = |from| {
            let mut form = request(NAS, Destination::Document, from).method(Method::POST).build();
            form.client.as_mut().unwrap().network_partition_key = Some(site(from));
            Asker::read(&headers_with_asker(&form))
        };
        assert_eq!(form(NAS), Asker::Neighbor);
        assert_eq!(form(FAMILY), Asker::Stranger);
        assert_eq!(form(NEWS), Asker::Stranger);
    }

    #[test]
    fn a_page_without_an_address_is_a_stranger_at_home() {
        let nameless = "data:text/html,";
        assert_eq!(asker(HOME, Destination::Image, nameless, nameless), Asker::Stranger);
    }

    #[test]
    fn only_the_person_can_go_from_a_website_to_home() {
        for method in [Method::GET, Method::POST] {
            let page = |asked_by: Option<&str>| {
                let from = asked_by.unwrap_or(NEWS);
                let request = request(HOME, Destination::Document, from).method(method.clone());
                let mut request = request.build();
                request.client.as_mut().unwrap().network_partition_key = asked_by.map(site);
                Asker::read(&headers_with_asker(&request))
            };
            assert_eq!(page(None), Asker::Person);
            assert_eq!(page(Some(NEWS)), Asker::Stranger);
            assert_eq!(page(Some(HOME)), Asker::Neighbor);
        }
    }

    #[test]
    fn nothing_at_home_opens_in_a_tab_of_an_agent() {
        let of_agent = WebViewId::mock_for_testing(BrowsingContextId {
            namespace_id: PipelineNamespaceId(1),
            index: TEST_BROWSING_CONTEXT_INDEX,
        });
        let ask = |address: &str, tab| {
            let mut request = request(address, Destination::Document, HOME).build();
            request.client.as_mut().unwrap().network_partition_key = None;
            request.target_webview_id = Some(tab);
            Asker::of(&request)
        };
        close_home(of_agent, true);
        assert_eq!(ask(HOME, of_agent), Asker::Stranger);
        assert_eq!(ask(NEWS, of_agent), Asker::Person);
        // The other tabs belong to the person.
        assert_eq!(ask(HOME, TEST_WEBVIEW_ID), Asker::Person);
        close_home(of_agent, false);
        assert_eq!(ask(HOME, of_agent), Asker::Person);
    }

    #[test]
    fn a_picture_from_the_internet_cannot_lead_home() {
        let picture = |from: &str| {
            let mut request = request(from, Destination::Image, HOME).build();
            request.client.as_mut().unwrap().network_partition_key = Some(site(HOME));
            request.url_list.push(UrlWithBlobClaim::new(url(ROUTER), None));
            Asker::read(&headers_with_asker(&request))
        };
        assert_eq!(picture(NEWS), Asker::Stranger);
        assert_eq!(picture(HOME), Asker::Neighbor);
    }

    #[test]
    fn a_page_cannot_write_the_note() {
        let mut request = request(HOME, Destination::None, NEWS).build();
        request.headers.insert(NOTE, PERSON);
        assert_eq!(Asker::read(&headers_with_asker(&request)), Asker::Stranger);
    }
}
