use std::fmt;
use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::without_tracking_codes;

/// The website that answers a search from the address bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Search {
    #[default]
    DuckDuckGo,
    Brave,
    Mojeek,
    Startpage,
    Google,
}

impl Search {
    pub const ALL: [Self; 5] =
        [Self::DuckDuckGo, Self::Brave, Self::Mojeek, Self::Startpage, Self::Google];

    pub fn name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Brave => "Brave Search",
            Self::Mojeek => "Mojeek",
            Self::Startpage => "Startpage",
            Self::Google => "Google",
        }
    }

    fn address(self, text: &str) -> Url {
        let (address, name) = match self {
            // The page for browsers without scripts. It is small and quick.
            Self::DuckDuckGo => ("https://html.duckduckgo.com/html/", "q"),
            Self::Brave => ("https://search.brave.com/search", "q"),
            Self::Mojeek => ("https://www.mojeek.com/search", "q"),
            Self::Startpage => ("https://www.startpage.com/sp/search", "query"),
            Self::Google => ("https://www.google.com/search", "q"),
        };
        let mut url = Url::parse(address).expect("the search addresses are valid");
        url.query_pairs_mut().append_pair(name, text);
        url
    }
}

/// Kinds of address that must never open from the address bar. They read local files or run
/// code inside the current page, and scammers ask people to paste them.
const REFUSED_SCHEMES: [&str; 5] = ["blob", "data", "file", "javascript", "view-source"];

/// Why something typed in the address bar can't be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressError {
    Empty,
    Refused,
}

impl std::error::Error for AddressError {}

impl fmt::Display for AddressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "Type an address or a search.",
            Self::Refused => "Hedgewren opens only web addresses that start with http or https.",
        })
    }
}

/// Turns what someone typed into the address to open: either the site they named, without
/// tracking codes, or a search.
pub fn parse_address(text: &str, search: Search) -> Result<Url, AddressError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AddressError::Empty);
    }
    if let Ok(url) = Url::parse(text) {
        match url.scheme() {
            "http" | "https" => return Ok(without_tracking_codes(&url).unwrap_or(url)),
            "about" if url.path() == "blank" => return Ok(url),
            // One letter is a Windows drive, as in C:\Users.
            scheme if REFUSED_SCHEMES.contains(&scheme) || scheme.len() == 1 => {
                return Err(AddressError::Refused);
            }
            _ if text.contains("://") => return Err(AddressError::Refused),
            _ => {}
        }
    }
    let Some(url) = parse_site(text) else { return Ok(search.address(text)) };
    Ok(without_tracking_codes(&url).unwrap_or(url))
}

/// Reads an address without `https://` in front, such as `example.com/page`.
fn parse_site(text: &str) -> Option<Url> {
    let site = text.split(['/', '?', '#']).next()?;
    if site.contains(|c: char| c.is_whitespace() || c == '@') {
        return None;
    }
    let mut url = Url::parse(&format!("https://{text}")).ok()?;
    let needs_no_certificate = match url.host()? {
        Host::Domain("localhost") => true,
        // Its name is its key, so nobody else can answer, and most have no certificate.
        Host::Domain(name) if is_onion(name) => true,
        Host::Domain(domain) => {
            let (_, ending) = domain.trim_end_matches('.').rsplit_once('.')?;
            // Real endings have no digits, apart from encoded international ones.
            if !ending.starts_with("xn--") && !ending.bytes().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            false
        }
        Host::Ipv4(address) => {
            // The URL standard reads a plain number such as 42 as an address too.
            site.split(':').next()?.parse::<Ipv4Addr>().ok()?;
            address.is_loopback()
        }
        Host::Ipv6(address) => address.is_loopback(),
    };
    if needs_no_certificate {
        // Programs under development rarely have one either, and this never leaves the computer.
        url.set_scheme("http").ok()?;
    }
    Some(url)
}

/// Whether this is the name of a website that exists only inside the Tor network.
pub fn is_onion(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.rsplit_once('.').is_some_and(|(_, ending)| ending.eq_ignore_ascii_case("onion"))
}

/// The part of an address that says whose site it is, such as `example.co.uk` in
/// `https://login.example.co.uk/`. Everything before it can be chosen freely by that site.
pub fn site(url: &Url) -> Option<&str> {
    match url.host()? {
        Host::Domain(domain) => Some(psl::domain_str(domain).unwrap_or(domain)),
        Host::Ipv4(_) | Host::Ipv6(_) => url.host_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> String {
        parse_address(text, Search::default()).unwrap().into()
    }

    #[test]
    fn sites_open_over_https() {
        assert_eq!(open("example.com"), "https://example.com/");
        assert_eq!(open("  example.com/a b?q=1 "), "https://example.com/a%20b?q=1");
        assert_eq!(open("example.com:8443"), "https://example.com:8443/");
        assert_eq!(open("example.com/a?utm_source=mail"), "https://example.com/a");
        assert_eq!(open("192.168.1.1/setup"), "https://192.168.1.1/setup");
        assert_eq!(open("[2001:db8::1]"), "https://[2001:db8::1]/");
        assert_eq!(open("bücher.example"), "https://xn--bcher-kva.example/");
        assert_eq!(open("https://example.com/x"), "https://example.com/x");
        assert_eq!(open("about:blank"), "about:blank");
    }

    #[test]
    fn this_computer_opens_over_http() {
        assert_eq!(open("localhost:8080/a"), "http://localhost:8080/a");
        assert_eq!(open("127.0.0.1:3000"), "http://127.0.0.1:3000/");
    }

    #[test]
    fn onion_sites_open_over_http() {
        let name = "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion";
        assert_eq!(open(&format!("{name}/a")), format!("http://{name}/a"));
        assert_eq!(open(&format!("https://{name}/a")), format!("https://{name}/a"));
        assert_eq!(open("news.onion.example"), "https://news.onion.example/");
        for (name, is_there) in [("a.onion", true), ("b.a.ONION.", true), ("onion", false)] {
            assert_eq!(is_onion(name), is_there, "{name}");
        }
    }

    #[test]
    fn everything_else_is_a_search() {
        for text in ["rust", "what is 1.5", "42", "3.14", "me@example.com", "note:this", "c++ &?#"]
        {
            let url = parse_address(text, Search::DuckDuckGo).unwrap();
            assert_eq!(url.host_str(), Some("html.duckduckgo.com"), "{text}");
            let pairs: Vec<_> = url.query_pairs().into_owned().collect();
            assert_eq!(pairs, [("q".to_owned(), text.to_owned())]);
        }
        for search in Search::ALL {
            let url = parse_address("two words", search).unwrap();
            assert_eq!(url.scheme(), "https");
            assert!(url.query().unwrap().ends_with("=two+words"), "{url}");
        }
    }

    #[test]
    fn dangerous_addresses_are_refused_and_not_searched() {
        for text in [
            "javascript:alert(1)",
            " JavaScript:alert(1)",
            "data:text/html,hi",
            "file:///C:/Users/me/secret.txt",
            r"C:\Users\me\secret.txt",
            "ftp://example.com",
        ] {
            assert_eq!(
                parse_address(text, Search::default()),
                Err(AddressError::Refused),
                "{text}"
            );
        }
        assert_eq!(parse_address("  ", Search::default()), Err(AddressError::Empty));
    }

    #[test]
    fn the_site_is_the_part_a_scammer_cannot_choose() {
        for (address, expected) in [
            ("https://login.example.co.uk/a", Some("example.co.uk")),
            ("https://bank.com.evil.example/", Some("evil.example")),
            ("https://someone.github.io/", Some("someone.github.io")),
            ("http://localhost:80/", Some("localhost")),
            ("http://127.0.0.1/", Some("127.0.0.1")),
            ("about:blank", None),
        ] {
            assert_eq!(site(&Url::parse(address).unwrap()), expected, "{address}");
        }
    }
}
