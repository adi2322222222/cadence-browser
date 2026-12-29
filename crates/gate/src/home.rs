//! Knows which addresses lead to the person's own computer or home network.
//!
//! For most, the address says it. But anyone can give a name on the internet to a device at home,
//! as many storage boxes do, so the browser also remembers where names led.
//!
//! The owner of a name can lead it somewhere else at any time. So a name that ever led to the
//! internet leads nowhere else until the browser restarts. Otherwise a website could be looked up
//! once for the rules, and lead to a device at home a moment later.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hedgewren_core::Url;
use net_traits::request::Request;
use servo_base::id::WebViewId;
use servo_url::Host;

use crate::route::is_proxied;

/// How long the browser believes that a name leads home before it looks again. A laptop can move
/// to another network, and a hotel may lead every name to its own sign-in page at first.
const FRESH: Duration = Duration::from_secs(60);

/// How many names the browser remembers. After that, every new name counts as being on the internet,
/// so that no page can fill the memory with names.
const MOST_NAMES: usize = 50_000;

/// The tabs in which nothing at home opens at all, whoever asks.
static CLOSED: LazyLock<Mutex<HashSet<WebViewId>>> = LazyLock::new(Mutex::default);

static NAMES: LazyLock<Mutex<Names>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Names {
    names: HashMap<String, Name>,
    is_full: bool,
}

enum Name {
    Outside,
    AtHome { since: Instant },
}

impl Names {
    /// Remembers where a name leads, and returns the addresses that the browser may connect to.
    fn learn(&mut self, name: &str, found: Vec<SocketAddr>, now: Instant) -> Vec<SocketAddr> {
        if found.is_empty() || is_nearby(&Host::Domain(name.to_owned())) {
            return found;
        }
        let is_at_home = |address: &SocketAddr| is_nearby(&host(address.ip()));
        let was_outside = matches!(self.get(name), Some(Name::Outside));
        let is_home = !was_outside && found.iter().all(is_at_home);
        if !was_outside {
            let what = if is_home { Name::AtHome { since: now } } else { Name::Outside };
            self.names.insert(key(name).to_owned(), what);
            if self.names.len() == MOST_NAMES {
                // From now on, only names at home need a note.
                self.is_full = true;
                self.names.retain(|_, known| matches!(known, Name::AtHome { .. }));
            }
        }
        if is_home {
            found
        } else {
            found.into_iter().filter(|address| !is_at_home(address)).collect()
        }
    }

    fn get(&self, name: &str) -> Option<&Name> {
        self.names.get(key(name)).or(self.is_full.then_some(&Name::Outside))
    }

    fn is_known(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn is_outdated(&self, name: &str, now: Instant) -> bool {
        matches!(self.get(name), Some(Name::AtHome { since })
            if now.duration_since(*since) >= FRESH)
    }

    fn is_at_home(&self, name: &str) -> bool {
        matches!(self.get(name), Some(Name::AtHome { .. }))
    }
}

/// Tells the browser where a name leads, and returns the addresses that it may connect to. The
/// network calls this for every name it looks up.
pub fn learn(name: &str, found: Vec<SocketAddr>) -> Vec<SocketAddr> {
    names(|names| names.learn(name, found, Instant::now()))
}

/// The name in the address of `request`, if the browser never looked it up. Until it does, nobody
/// can say whether the request leads home.
pub fn unknown_name(request: &Request) -> Option<String> {
    name(request).filter(|name| !names(|names| names.is_known(name)))
}

/// The name in the address of `request`, if it led home when the browser looked it up, but that
/// was a while ago.
pub fn outdated_name(request: &Request) -> Option<String> {
    name(request).filter(|name| names(|names| names.is_outdated(name, Instant::now())))
}

/// The name in the address of `request`, if the address alone doesn't say where it leads.
fn name(request: &Request) -> Option<String> {
    let url = request.current_url();
    // A proxy finds the names by itself, and the browser must not ask anyone else for them.
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") || is_proxied(request) {
        return None;
    }
    match url.host()?.to_owned() {
        Host::Domain(name) if !is_nearby(&Host::Domain(name.clone())) => Some(name),
        _ => None,
    }
}

/// From now on, nothing at home opens in this tab, not even if the person seems to ask. An agent
/// opens addresses that it found on websites, so what it asks for is no wish of the person.
pub fn close_home(tab: WebViewId, closes: bool) {
    let mut closed = CLOSED.lock().unwrap_or_else(PoisonError::into_inner);
    if closes {
        closed.insert(tab);
    } else {
        closed.remove(&tab);
    }
}

/// Opens a tab in which nothing at home opens. `open` starts it and returns its name with it. The
/// network has to wait for that, or the first request could be faster.
pub fn open_away_from_home<T>(open: impl FnOnce() -> (WebViewId, T)) -> T {
    let mut closed = CLOSED.lock().unwrap_or_else(PoisonError::into_inner);
    let (tab, page) = open();
    closed.insert(tab);
    page
}

/// Whether nothing at home opens in this tab.
pub fn is_home_closed(tab: WebViewId) -> bool {
    is_closed(Some(tab))
}

pub(crate) fn is_closed(tab: Option<WebViewId>) -> bool {
    let closed = CLOSED.lock().unwrap_or_else(PoisonError::into_inner);
    tab.is_some_and(|tab| closed.contains(&tab))
}

/// Whether an address leads to the person's own computer or home network, as far as the browser
/// knows.
pub fn leads_home(address: &Url) -> bool {
    address.host().is_some_and(|host| is_at_home(&host.to_owned()))
}

/// Whether this is something at home, as far as the browser knows.
pub(crate) fn is_at_home(host: &Host) -> bool {
    is_nearby(host) || matches!(host, Host::Domain(name) if names(|names| names.is_at_home(name)))
}

fn names<T>(ask: impl FnOnce(&mut Names) -> T) -> T {
    ask(&mut NAMES.lock().unwrap_or_else(PoisonError::into_inner))
}

fn key(name: &str) -> &str {
    name.trim_end_matches('.')
}

fn host(address: IpAddr) -> Host {
    match address {
        IpAddr::V4(address) => Host::Ipv4(address),
        IpAddr::V6(address) => Host::Ipv6(address),
    }
}

/// Whether the address alone says that this is the person's own computer or something in the same
/// house or office.
pub(crate) fn is_nearby(host: &Host) -> bool {
    match host {
        Host::Domain(name) => {
            let name = key(name);
            let ending = name.rsplit('.').next().unwrap_or(name);
            // A name without a dot can't be on the internet.
            ending == name
                || ["localhost", "local", "internal"].contains(&ending)
                || name.ends_with(".home.arpa")
        }
        Host::Ipv4(address) => {
            address.is_loopback()
                || address.is_private()
                || address.is_link_local()
                // 0.0.0.0/8 means "here".
                || address.octets()[0] == 0
                || is_shared(*address)
        }
        Host::Ipv6(address) => match inner(address) {
            Some(address) => is_nearby(&Host::Ipv4(address)),
            None => {
                address.is_loopback()
                    || address.is_unique_local()
                    || address.is_unicast_link_local()
                    || address.is_unspecified()
                    // fec0::/10, which networks used before fc00::/7.
                    || address.segments()[0] & 0xffc0 == 0xfec0
            }
        },
    }
}

/// The old kind of address inside a new one: `::ffff:192.168.0.1`, and `64:ff9b::192.168.0.1`, which
/// leads there in networks that only have the new kind.
fn inner(address: &Ipv6Addr) -> Option<Ipv4Addr> {
    match address.segments() {
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            Some(Ipv4Addr::from_bits(u32::from(high) << 16 | u32::from(low)))
        }
        _ => address.to_ipv4_mapped(),
    }
}

/// 100.64.0.0/10. Private networks between someone's own devices, such as Tailscale, use it.
fn is_shared(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 100 && second & 0b1100_0000 == 64
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1)), 0);
    const OUTSIDE: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)), 0);

    #[test]
    fn addresses_of_private_networks_are_at_home() {
        for (address, expected) in [
            ("100.64.0.1", true),
            ("100.127.255.255", true),
            ("100.63.0.1", false),
            ("100.128.0.1", false),
            ("8.8.8.8", false),
            ("0.0.0.0", true),
            ("0.1.2.3", true),
            ("::1", true),
            ("::", true),
            ("::ffff:192.168.0.1", true),
            ("::ffff:8.8.8.8", false),
            ("64:ff9b::192.168.0.1", true),
            ("64:ff9b::8.8.8.8", false),
            ("fd00::1", true),
            ("fe80::1", true),
            ("fec0::1", true),
            ("2606:4700::1111", false),
        ] {
            assert_eq!(is_nearby(&host(address.parse().unwrap())), expected, "{address}");
        }
    }

    #[test]
    fn a_name_is_at_home_only_if_all_of_its_addresses_are() {
        let mut names = Names::default();
        let now = Instant::now();
        let private = "[fd00::1]:0".parse().unwrap();
        assert_eq!(names.learn("nas.example.", vec![], now), []);
        assert!(!names.is_known("nas.example"));
        assert_eq!(names.learn("nas.example.", vec![ROUTER, private], now), [ROUTER, private]);
        assert!(names.is_at_home("nas.example"));
        assert_eq!(names.learn("nas.example", vec![ROUTER, OUTSIDE], now), [OUTSIDE]);
        assert!(names.is_known("nas.example") && !names.is_at_home("nas.example"));
    }

    #[test]
    fn a_website_cant_lead_its_name_to_a_device_later() {
        let mut names = Names::default();
        let now = Instant::now();
        names.learn("evil.example", vec![ROUTER], now);
        names.learn("evil.example", vec![OUTSIDE], now);
        assert_eq!(names.learn("evil.example", vec![ROUTER], now), []);
        assert!(!names.is_at_home("evil.example"));
    }

    #[test]
    fn a_page_cant_fill_the_memory_with_names() {
        let mut names = Names::default();
        let now = Instant::now();
        names.learn("nas.example", vec![ROUTER], now);
        for number in 0..MOST_NAMES + 10 {
            names.learn(&format!("{number}.example"), vec![OUTSIDE], now);
        }
        assert_eq!(names.names.len(), 1);
        // None of them leads home later, nor does a new one. What the browser knew stays.
        for name in ["7.example", "new.example"] {
            assert!(names.is_known(name));
            assert_eq!(names.learn(name, vec![ROUTER, OUTSIDE], now), [OUTSIDE], "{name}");
        }
        assert!(names.is_at_home("nas.example"));
        names.learn("nas.example", vec![OUTSIDE], now);
        assert_eq!(names.learn("nas.example", vec![ROUTER], now), []);

        let mut names = Names::default();
        for number in 0..MOST_NAMES + 10 {
            names.learn(&format!("{number}.example"), vec![ROUTER], now);
        }
        assert_eq!(names.names.len(), MOST_NAMES);
    }

    #[test]
    fn the_browser_looks_again_after_a_while() {
        let mut names = Names::default();
        let now = Instant::now();
        assert!(!names.is_outdated("nas.example", now));
        names.learn("nas.example", vec![ROUTER], now);
        assert!(!names.is_outdated("nas.example", now));
        // What it knows counts until the new answer is here, so there is no moment without a rule.
        assert!(names.is_outdated("nas.example", now + FRESH) && names.is_at_home("nas.example"));
    }

    #[test]
    fn a_name_that_says_where_it_leads_needs_no_rule() {
        let mut names = Names::default();
        assert_eq!(names.learn("printer", vec![OUTSIDE], Instant::now()), [OUTSIDE]);
        assert!(!names.is_known("printer") && is_at_home(&Host::Domain("printer".to_owned())));
    }
}
