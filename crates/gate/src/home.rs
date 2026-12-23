//! Knows which addresses lead to the person's own computer or home network.
//!
//! For most, the address says it. But anyone can give a name on the internet to a device at home,
//! as many storage boxes do, so the browser also remembers where names led.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use net_traits::request::Request;
use servo_url::Host;

/// How long the browser trusts what it knows about a name before it looks again. A laptop can move
/// to another network, and a hotel may lead every name to its own sign-in page at first.
const FRESH: Duration = Duration::from_secs(60);

static NAMES: LazyLock<Mutex<Names>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Names(HashMap<String, Name>);

struct Name {
    leads_home: bool,
    /// Whether it ever led to the internet. A page from there may still be open, and its owner
    /// could now lead the name to a device at home to get the rights of that device.
    was_outside: bool,
    looked_up: Instant,
}

impl Names {
    fn learn(&mut self, name: &str, addresses: &[IpAddr], now: Instant) {
        if addresses.is_empty() {
            return;
        }
        let leads_home = addresses.iter().all(|address| is_nearby(&host(*address)));
        let was_outside = self.0.get(key(name)).is_some_and(|name| name.was_outside);
        let name_now = Name { leads_home, was_outside: was_outside || !leads_home, looked_up: now };
        self.0.insert(key(name).to_owned(), name_now);
    }

    fn fresh(&self, name: &str, now: Instant) -> Option<&Name> {
        self.0.get(key(name)).filter(|name| now.duration_since(name.looked_up) < FRESH)
    }

    fn is_from_home(&self, name: &str) -> bool {
        self.0.get(key(name)).is_some_and(|name| name.leads_home && !name.was_outside)
    }
}

/// Tells the browser where a name leads. The network calls this for every name it looks up.
pub fn learn(name: &str, addresses: &[IpAddr]) {
    names(|names| names.learn(name, addresses, Instant::now()));
}

/// The name to look up before anyone can say who may send `request`, or `None` if that is clear.
pub fn unknown_name(request: &Request) -> Option<String> {
    let url = request.current_url();
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
        return None;
    }
    let host = url.host()?.to_owned();
    match &host {
        Host::Domain(name) if !is_nearby(&host) => {
            let is_known = names(|names| names.fresh(name, Instant::now()).is_some());
            (!is_known).then(|| name.clone())
        }
        _ => None,
    }
}

/// Whether a request for this host reaches something at home, as far as the browser knows.
pub(crate) fn leads_home(host: &Host) -> bool {
    is_nearby(host)
        || matches!(host, Host::Domain(name)
            if names(|names| names.fresh(name, Instant::now()).is_some_and(|name| name.leads_home)))
}

/// Whether a page of this host came from home.
pub(crate) fn is_from_home(host: &Host) -> bool {
    is_nearby(host) || matches!(host, Host::Domain(name) if names(|names| names.is_from_home(name)))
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
fn is_nearby(host: &Host) -> bool {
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
                || address.is_unspecified()
                || is_shared(*address)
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

/// 100.64.0.0/10. Private networks between someone's own devices, such as Tailscale, use it.
fn is_shared(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 100 && second & 0b1100_0000 == 64
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1));
    const OUTSIDE: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7));

    #[test]
    fn addresses_of_private_networks_are_at_home() {
        for (address, expected) in [
            ("100.64.0.1", true),
            ("100.127.255.255", true),
            ("100.63.0.1", false),
            ("100.128.0.1", false),
            ("8.8.8.8", false),
        ] {
            assert_eq!(is_nearby(&host(address.parse().unwrap())), expected, "{address}");
        }
    }

    #[test]
    fn a_name_is_at_home_only_if_all_of_its_addresses_are() {
        let mut names = Names::default();
        let now = Instant::now();
        let leads_home =
            |names: &Names| names.fresh("nas.example", now).map(|name| name.leads_home);
        assert_eq!(leads_home(&names), None);
        names.learn("nas.example.", &[], now);
        assert_eq!(leads_home(&names), None);
        names.learn("nas.example.", &[ROUTER, IpAddr::V6("fd00::1".parse().unwrap())], now);
        assert_eq!(leads_home(&names), Some(true));
        assert!(names.is_from_home("nas.example"));
        names.learn("nas.example", &[ROUTER, OUTSIDE], now);
        assert_eq!(leads_home(&names), Some(false));
    }

    #[test]
    fn a_website_cant_get_the_rights_of_a_device_by_leading_its_name_there() {
        let mut names = Names::default();
        let now = Instant::now();
        names.learn("evil.example", &[ROUTER], now);
        names.learn("evil.example", &[OUTSIDE], now);
        names.learn("evil.example", &[ROUTER], now);
        assert!(names.fresh("evil.example", now).unwrap().leads_home);
        assert!(!names.is_from_home("evil.example"));
    }

    #[test]
    fn the_browser_looks_again_after_a_while() {
        let mut names = Names::default();
        let now = Instant::now();
        names.learn("nas.example", &[ROUTER], now);
        assert!(names.fresh("nas.example", now + FRESH).is_none());
        // Its page stays what it is, however long it is open.
        assert!(names.is_from_home("nas.example"));
    }
}
