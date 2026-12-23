//! Tells the browser who asked for something, because Servo doesn't.

use http::{HeaderMap, HeaderName, HeaderValue};
use net_traits::request::{Destination, Origin, Request};
use servo_url::Host;

use crate::{host, site, tab};

/// Only the browser's copy of a request has this. It never goes to a website.
const NOTE: HeaderName = HeaderName::from_static("cadence-asker");
const PERSON: HeaderValue = HeaderValue::from_static("person");
const PAGE: HeaderValue = HeaderValue::from_static("page");

/// Who wants something from the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    /// The person typed the address of this page, or opened it from a list.
    Person,
    Page,
    /// A website that wants something from the person's own computer or home network. The programs
    /// there often do whatever they are asked, because they don't expect anyone else.
    Stranger,
}

impl Asker {
    fn of(request: &Request) -> Self {
        let client = request.client.as_ref();
        let asked_by = client.and_then(|client| match &client.origin {
            Origin::Origin(origin) => site(origin),
            Origin::Client => None,
        });
        let is_at_home = |host: Option<Host>| host.is_some_and(|host| is_nearby(&host));
        let to_home = is_at_home(site(&request.current_url().origin()));

        if request.destination == Destination::Document {
            // The gate writes down which site asked for a page, unless the person did.
            let Some(asked_by) = client.and_then(|client| client.network_partition_key.as_ref())
            else {
                return Self::Person;
            };
            // Some sign-ins end with a visit to a program on this computer. The person sees that,
            // and a visit alone changes nothing there.
            let is_visit = request.method == http::Method::GET;
            return if to_home && !is_visit && !is_at_home(host(asked_by).cloned()) {
                Self::Stranger
            } else {
                Self::Page
            };
        }
        if to_home && !(is_at_home(tab(request)) && is_at_home(asked_by)) {
            Self::Stranger
        } else {
            Self::Page
        }
    }

    /// Reads the note in the headers that [`headers_with_asker`] made.
    pub fn read(headers: &HeaderMap) -> Self {
        match headers.get(NOTE) {
            Some(note) if note == PERSON => Self::Person,
            Some(note) if note == PAGE => Self::Page,
            _ => Self::Stranger,
        }
    }
}

/// The headers of a request with a note about who asked, for the browser and nobody else.
pub fn headers_with_asker(request: &Request) -> HeaderMap {
    let mut headers = request.headers.clone();
    let note = match Asker::of(request) {
        Asker::Person => PERSON,
        Asker::Page => PAGE,
        Asker::Stranger => HeaderValue::from_static("stranger"),
    };
    // Replaces what a page may have written there.
    headers.insert(NOTE, note);
    headers
}

/// Whether this is the person's own computer or something in the same house or office.
fn is_nearby(host: &Host) -> bool {
    match host {
        Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            let ending = name.rsplit('.').next().unwrap_or(name);
            // A name without a dot can't be on the internet.
            ending == name || ["localhost", "local", "internal"].contains(&ending)
        }
        Host::Ipv4(address) => {
            address.is_loopback()
                || address.is_private()
                || address.is_link_local()
                || address.is_unspecified()
        }
        Host::Ipv6(address) => match address.to_ipv4_mapped() {
            Some(address) => is_nearby(&Host::Ipv4(address)),
            None => {
                address.is_loopback()
                    || address.is_unique_local()
                    || address.is_unicast_link_local()
                    || address.is_unspecified()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use http::Method;

    use super::*;
    use crate::test_requests::{request, site};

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
                assert_eq!(asker(address, kind, HOME, HOME), Asker::Page, "{address}");
            }
        }
        assert_eq!(asker(NEWS, Destination::Image, NEWS, NEWS), Asker::Page);
        assert_eq!(asker(NEWS, Destination::Image, HOME, HOME), Asker::Page);
    }

    #[test]
    fn a_page_without_an_address_is_a_stranger_at_home() {
        let nameless = "data:text/html,";
        assert_eq!(asker(HOME, Destination::Image, nameless, nameless), Asker::Stranger);
    }

    #[test]
    fn a_website_may_lead_home_but_not_send_anything_there() {
        let page = |method: Method, asked_by: Option<&str>| {
            let mut request = request(HOME, Destination::Document, NEWS).method(method).build();
            request.client.as_mut().unwrap().network_partition_key = asked_by.map(site);
            Asker::read(&headers_with_asker(&request))
        };
        assert_eq!(page(Method::GET, None), Asker::Person);
        assert_eq!(page(Method::POST, None), Asker::Person);
        assert_eq!(page(Method::GET, Some(NEWS)), Asker::Page);
        assert_eq!(page(Method::POST, Some(NEWS)), Asker::Stranger);
        assert_eq!(page(Method::POST, Some(HOME)), Asker::Page);
    }

    #[test]
    fn a_page_cannot_write_the_note() {
        let mut request = request(HOME, Destination::None, NEWS).build();
        request.headers.insert(NOTE, PERSON);
        assert_eq!(Asker::read(&headers_with_asker(&request)), Asker::Stranger);
    }
}
