//! Which cookies a request may use.

use std::time::Duration;

use cookie::SameSite;
use http::Method;
use net_traits::request::{Destination, Origin, Request};
use servo_url::ServoUrl;

use crate::{host, site};

/// A cookie without a `SameSite` rule still comes along with a form that another site sends, but
/// only this long after it was set. Some sign-ins need that, and other browsers do the same.
const GRACE: Duration = Duration::from_secs(120);

/// The cookies that a request may bring along and that its answer may set.
///
/// It follows the [cookie standard](https://www.ietf.org/archive/id/draft-ietf-httpbis-rfc6265bis-20.html#section-5.2),
/// and also gives websites inside other websites no cookies at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cookies {
    /// The address belongs to another site than the tab, or another site would get the answer.
    None,
    /// The address belongs to the site in the tab, but another site inside it leads there.
    AskedByAnother,
    /// Another site sent the person here with a form.
    SentWithForm,
    /// Another site sent the person here with a link.
    SentWithLink,
    /// No other site is involved.
    All,
}

impl Cookies {
    /// The rule for the last address in the request's list of addresses.
    ///
    /// The [`Gate`](crate::Gate) wrote down on the request whose page this is.
    pub fn of(request: &Request) -> Self {
        let Some(client) = &request.client else { return Self::None };
        let address = request.current_url();
        let Some(target) = site(&address.origin()) else { return Self::None };
        let noted = client.network_partition_key.as_ref();

        if request.destination == Destination::Document {
            let Some(asked_by) = noted else { return Self::All };
            return if host(asked_by) == Some(&target) && stayed_on_site(request, &address) {
                Self::All
            } else if matches!(request.method, Method::GET | Method::HEAD) {
                Self::SentWithLink
            } else {
                Self::SentWithForm
            };
        }

        if noted.and_then(host) != Some(&target) {
            return Self::None;
        }
        let asked_by_own =
            matches!(&request.origin, Origin::Origin(asked_by) if site(asked_by) == Some(target));
        let is_page = matches!(request.destination, Destination::IFrame | Destination::Frame);
        if asked_by_own && stayed_on_site(request, &address) {
            Self::All
        } else if asked_by_own || is_page {
            Self::AskedByAnother
        } else {
            // The process of the other site gets the whole answer, and it may be a hacked one.
            Self::None
        }
    }

    /// Whether to send a cookie with this rule that was set `age` ago.
    pub fn may_send(self, rule: Option<SameSite>, age: Duration) -> bool {
        match self {
            Self::None => false,
            Self::AskedByAnother => rule == Some(SameSite::None),
            Self::SentWithForm => rule == Some(SameSite::None) || (rule.is_none() && age <= GRACE),
            Self::SentWithLink => rule != Some(SameSite::Strict),
            Self::All => true,
        }
    }

    /// Whether to store a cookie with this rule from an answer.
    pub fn may_store(self, rule: Option<SameSite>) -> bool {
        match self {
            Self::None => false,
            Self::AskedByAnother => rule == Some(SameSite::None),
            Self::SentWithForm | Self::SentWithLink | Self::All => true,
        }
    }
}

/// Whether the request never left the site on its way to `address`. Otherwise another site chose
/// the address, even if the request started here.
fn stayed_on_site(request: &Request, address: &ServoUrl) -> bool {
    let target = site(&address.origin());
    request.url_list.iter().all(|visited| site(&visited.origin()) == target)
}

#[cfg(test)]
mod tests {
    use net_traits::blob_url_store::UrlWithBlobClaim;

    use super::*;
    use crate::test_requests::{request, site as noted, url};

    const BANK: &str = "https://www.bank.example/";
    const OTHER: &str = "https://other.example/";

    /// The rule for a request that went through `addresses`, one after the other.
    fn rule(
        kind: Destination,
        addresses: &[&str],
        method: Method,
        asked_by: &str,
        note: Option<&str>,
    ) -> Cookies {
        let mut request = request(addresses[0], kind, asked_by).method(method).build();
        request.client.as_mut().unwrap().network_partition_key = note.map(noted);
        request.url_list =
            addresses.iter().map(|address| UrlWithBlobClaim::new(url(address), None)).collect();
        Cookies::of(&request)
    }

    #[test]
    fn a_page_in_a_tab() {
        let page = |addresses: &[&str], method, asked_by: Option<&str>| {
            rule(Destination::Document, addresses, method, asked_by.unwrap_or(OTHER), asked_by)
        };
        // The person typed the address or picked it from a list.
        assert_eq!(page(&[BANK], Method::GET, None), Cookies::All);
        assert_eq!(page(&[OTHER, BANK], Method::GET, None), Cookies::All);
        // A page of the same site has the link, even if it is on another part of the site.
        assert_eq!(page(&[BANK], Method::GET, Some("https://bank.example/")), Cookies::All);
        assert_eq!(page(&[BANK], Method::POST, Some(BANK)), Cookies::All);
        // Another site has the link or the form, or was visited on the way.
        assert_eq!(page(&[BANK], Method::GET, Some(OTHER)), Cookies::SentWithLink);
        assert_eq!(page(&[BANK], Method::POST, Some(OTHER)), Cookies::SentWithForm);
        assert_eq!(page(&[BANK, OTHER, BANK], Method::GET, Some(BANK)), Cookies::SentWithLink);
        // A page without an address, such as one that was put in a box of its own.
        assert_eq!(page(&[BANK], Method::GET, Some("data:text/html,")), Cookies::SentWithLink);
    }

    #[test]
    fn a_part_of_a_page() {
        let part = |addresses: &[&str], asked_by, tab| {
            rule(Destination::Image, addresses, Method::GET, asked_by, tab)
        };
        assert_eq!(part(&[BANK], BANK, Some(BANK)), Cookies::All);
        assert_eq!(part(&[BANK], BANK, Some(OTHER)), Cookies::None);
        assert_eq!(part(&[BANK], OTHER, Some(OTHER)), Cookies::None);
        // An advertiser on the bank's page asks the bank for something.
        assert_eq!(part(&[BANK], OTHER, Some(BANK)), Cookies::None);
        // It opens a page of the bank inside the bank's page.
        let frame = rule(Destination::IFrame, &[BANK], Method::GET, OTHER, Some(BANK));
        assert_eq!(frame, Cookies::AskedByAnother);
        assert_eq!(part(&[BANK, OTHER, BANK], BANK, Some(BANK)), Cookies::AskedByAnother);
        // Nobody noted whose page it is.
        assert_eq!(part(&[BANK], BANK, None), Cookies::None);
    }

    #[test]
    fn a_request_that_belongs_to_no_page_gets_nothing() {
        let mut request = request(BANK, Destination::Document, BANK).build();
        request.client = None;
        assert_eq!(Cookies::of(&request), Cookies::None);
    }

    #[test]
    fn which_cookies_come_along() {
        let new = Duration::from_secs(1);
        let old = GRACE + new;
        let sent = |cookies: Cookies, age| {
            [Some(SameSite::Strict), Some(SameSite::Lax), None, Some(SameSite::None)]
                .map(|rule| cookies.may_send(rule, age))
        };
        assert_eq!(sent(Cookies::None, new), [false; 4]);
        assert_eq!(sent(Cookies::AskedByAnother, new), [false, false, false, true]);
        assert_eq!(sent(Cookies::SentWithForm, new), [false, false, true, true]);
        assert_eq!(sent(Cookies::SentWithForm, old), [false, false, false, true]);
        assert_eq!(sent(Cookies::SentWithLink, old), [false, true, true, true]);
        assert_eq!(sent(Cookies::All, old), [true; 4]);
    }

    #[test]
    fn which_cookies_are_kept() {
        let kept = |cookies: Cookies| {
            [Some(SameSite::Strict), Some(SameSite::Lax), None, Some(SameSite::None)]
                .map(|rule| cookies.may_store(rule))
        };
        assert_eq!(kept(Cookies::None), [false; 4]);
        assert_eq!(kept(Cookies::AskedByAnother), [false, false, false, true]);
        for cookies in [Cookies::SentWithForm, Cookies::SentWithLink, Cookies::All] {
            assert_eq!(kept(cookies), [true; 4]);
        }
    }
}
