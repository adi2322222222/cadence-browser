//! The way to the internet: who finds names, and whether everything goes through a proxy.
//!
//! What is at home never takes this way. Nobody outside knows the names there, and a proxy leads to
//! another home.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hedgewren_core::{Proxy, Resolver, Route};
use net_traits::pub_domains::reg_suffix;
use net_traits::request::Request;
use servo_url::Host;

use crate::dns::Found;
use crate::home::is_nearby;

/// Endings that no website has. Routers and companies give them to devices.
const HOME_ENDINGS: [&str; 7] = ["lan", "home", "corp", "private", "intranet", "test", "fritz.box"];
/// Endings that the domain name system must never hear of. The first one belongs to Tor (RFC 7686), and
/// the second one to other systems for names (RFC 9476). A question would tell the provider, or
/// whoever finds names, which hidden website someone wants to visit.
const OTHER_ENDINGS: [&str; 2] = ["onion", "alt"];
/// How long an answer counts, whatever it says. A tracker could ask for a second, to see every visit.
const SHORTEST: Duration = Duration::from_mins(1);
const LONGEST: Duration = Duration::from_hours(1);
/// How many names the browser remembers.
const MOST_NAMES: usize = 5_000;

static WAY: LazyLock<Mutex<Current>> = LazyLock::new(Mutex::default);
/// Which way this is. It is another one after every change.
static NUMBER: AtomicU64 = AtomicU64::new(0);

/// How to reach a website.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WayOut {
    Direct,
    Through(Arc<Proxy>),
    /// Not at all. Going there directly would show who is there.
    Nowhere,
}

#[derive(Default)]
struct Current {
    is_hidden: bool,
    proxy: Option<Arc<Proxy>>,
    resolver: Option<Arc<Resolver>>,
    found: HashMap<String, (Found, Instant)>,
    /// The keys that hide names of websites.
    keys: HashMap<String, (Vec<u8>, Instant)>,
}

fn way() -> MutexGuard<'static, Current> {
    WAY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on, all new connections take this way.
pub fn use_route(route: &Route) {
    let mut way = way();
    way.is_hidden = route.is_hidden;
    way.proxy = route.proxy.clone().map(Arc::new);
    way.resolver = route.names.resolver().map(Arc::new);
    way.found.clear();
    way.keys.clear();
    NUMBER.fetch_add(1, Ordering::Release);
}

/// The number of the way that new connections take. Connections that were opened under another
/// number must not be used again.
pub fn route_number() -> u64 {
    NUMBER.load(Ordering::Acquire)
}

/// The way that a connection to `host` has to take. `tab` is the site in the tab that it is for.
pub fn way_to(host: &Host, tab: Option<&Host>) -> WayOut {
    let way = way();
    match &way.proxy {
        _ if way.is_hidden && is_nearby(host) => WayOut::Nowhere,
        None if way.is_hidden => WayOut::Nowhere,
        Some(proxy) if way.is_hidden => {
            // The proxy keeps connections with different names apart. An empty one isn't allowed.
            let user = tab.map_or("-".to_owned(), Host::to_string);
            WayOut::Through(Arc::new(Proxy { user, ..Proxy::clone(proxy) }))
        }
        Some(proxy) if !is_nearby(host) => WayOut::Through(proxy.clone()),
        _ => WayOut::Direct,
    }
}

/// Whether someone wants to hide behind a proxy. Then nothing may ask the internet around it.
pub fn has_proxy() -> bool {
    let way = way();
    way.is_hidden || way.proxy.is_some()
}

/// Whether the computer may open a connection to this place by itself. In a hidden window, only the
/// proxy is such a place. The question comes right before every connection, whoever wants it.
pub fn may_connect(host: &str, port: Option<u16>) -> bool {
    let way = way();
    let is_proxy = |proxy: &Arc<Proxy>| proxy.host == host && Some(proxy.port) == port;
    !way.is_hidden || way.proxy.as_ref().is_some_and(is_proxy)
}

/// Whether nobody may look up a name here, because that would tell others what a hidden window does.
pub fn is_hidden() -> bool {
    way().is_hidden
}

pub(crate) fn is_proxied(request: &Request) -> bool {
    let url = request.current_url();
    url.host().is_some_and(|host| way_to(&host.to_owned(), None) != WayOut::Direct)
}

/// The service that has to find this name, or nothing if the computer does. There is no other way
/// if the service doesn't answer: otherwise, anyone who can block it could read all names.
pub fn resolver_of(name: &str) -> Option<Arc<Resolver>> {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let has = |ending: &&str| {
        name.strip_suffix(ending).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    let resolver = way().resolver.clone()?;
    let is_service = resolver.address.host_str() == Some(name.as_str());
    let is_at_home = HOME_ENDINGS.iter().any(has) || is_nearby(&Host::Domain(name));
    (!is_at_home && !is_service).then_some(resolver)
}

/// Whether nobody may be asked for this name, because it means something only elsewhere.
pub fn is_never_asked(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    let ending = name.rsplit('.').next().unwrap_or(name);
    OTHER_ENDINGS.iter().any(|other| ending.eq_ignore_ascii_case(other))
}

/// Remembers where a name leads. `number` is the way on which the browser found it.
pub fn remember(name: &str, found: Found, number: u64) {
    let mut way = way();
    if number == route_number() {
        let fresh = found.fresh;
        keep(&mut way.found, name, found, fresh);
    }
}

/// Remembers the key that hides the name of a website, or that there is none. `place` is what the
/// browser asked for, and `number` the way on which it asked.
pub fn remember_key(place: &str, key: Vec<u8>, fresh: Duration, number: u64) {
    let mut way = way();
    if number == route_number() {
        keep(&mut way.keys, place, key, fresh);
    }
}

/// The key for a place, if the browser asked a moment ago. It is empty if there is none.
pub fn remembered_key(place: &str) -> Option<Vec<u8>> {
    let way = way();
    let (key, until) = way.keys.get(place)?;
    (*until > Instant::now()).then(|| key.clone())
}

fn keep<T>(all: &mut HashMap<String, (T, Instant)>, name: &str, what: T, fresh: Duration) {
    let now = Instant::now();
    if all.len() >= MOST_NAMES {
        all.retain(|_, (_, until)| *until > now);
        if all.len() >= MOST_NAMES {
            all.clear();
        }
    }
    all.insert(name.to_owned(), (what, now + fresh.clamp(SHORTEST, LONGEST)));
}

/// Where a name leads, if the browser asked a moment ago.
pub fn remembered(name: &str) -> Option<Vec<IpAddr>> {
    let way = way();
    let (found, until) = way.found.get(name)?;
    (*until > Instant::now()).then(|| found.addresses.clone())
}

/// The names behind the one in the address of a request, if they belong to someone else. Trackers
/// use this to look like a part of the website.
pub(crate) fn aliases(host: &Host<&str>) -> Vec<String> {
    let Host::Domain(name) = host else { return Vec::new() };
    let owner = reg_suffix(name);
    let way = way();
    let found = way.found.get(*name).map(|(found, _)| found.aliases.as_slice()).unwrap_or_default();
    found.iter().filter(|alias| reg_suffix(alias) != owner).cloned().collect()
}

/// Whether the rules should look at a request again, now that the browser knows where its name
/// leads.
pub fn has_alias(request: &Request) -> bool {
    request.current_url().host().is_some_and(|host| !aliases(&host).is_empty())
}

#[cfg(test)]
mod tests {
    use hedgewren_core::{Names, ProxyKind};

    use super::*;

    #[test]
    fn names_of_tor_are_nobodys_business() {
        for name in ["duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion", "a.b.ONION."]
        {
            assert!(is_never_asked(name), "{name}");
        }
        for name in ["onion.example", "myonion", "alternative.example", ""] {
            assert!(!is_never_asked(name), "{name}");
        }
    }

    /// The way is one for the whole program, so there is one test for all of it.
    #[test]
    fn what_is_at_home_never_goes_outside() {
        let domain = |name: &str| Host::Domain(name.to_owned());
        assert_eq!(way_to(&domain("news.example"), None), WayOut::Direct);
        assert!(resolver_of("news.example").is_none());

        let proxy = Proxy::parse(ProxyKind::Socks5, "127.0.0.1:9050").ok();
        use_route(&Route { names: Names::Quad9, proxy, ..Route::default() });
        assert_ne!(way_to(&domain("news.example"), None), WayOut::Direct);
        for name in ["localhost", "printer", "nas.local"] {
            assert_eq!(way_to(&domain(name), None), WayOut::Direct, "{name}");
        }
        assert!(resolver_of("news.example").is_some());
        // The computer has to find the service itself.
        for name in ["localhost", "printer", "nas.lan", "Fritz.Box.", "fritz.box", "dns.quad9.net"]
        {
            assert!(resolver_of(name).is_none(), "{name}");
        }
        assert!(resolver_of("wlan").is_none() && resolver_of("my-lan.example").is_some());

        let aliases_of = |name| aliases(&Host::Domain(name));
        let found = Found {
            aliases: vec!["cdn.news.example".to_owned(), "x.tracker.example".to_owned()],
            ..Found::default()
        };
        let number = route_number();
        remember("a.news.example", found.clone(), number);
        assert_eq!(aliases_of("a.news.example"), ["x.tracker.example"]);
        assert_eq!(remembered("a.news.example"), Some(vec![]));
        assert_eq!(remembered("news.example"), None);
        remember_key("a.news.example", vec![1], Duration::ZERO, number);
        assert_eq!(remembered_key("a.news.example"), Some(vec![1]));

        use_route(&Route::default());
        assert!(aliases_of("a.news.example").is_empty());
        assert_eq!(remembered_key("a.news.example"), None);
        // The answer to a question from before the change comes too late.
        remember("a.news.example", found, number);
        assert_eq!(remembered("a.news.example"), None);

        // In a hidden window, there is no way at all before there is a proxy.
        let mut route = Route { is_hidden: true, ..Route::default() };
        use_route(&route);
        assert!(has_proxy() && is_hidden());
        for name in ["news.example", "news.onion", "localhost", "printer"] {
            assert_eq!(way_to(&domain(name), None), WayOut::Nowhere, "{name}");
        }
        assert!(!may_connect("127.0.0.1", Some(9050)) && !may_connect("192.0.2.1", Some(443)));

        route.proxy = Proxy::parse(ProxyKind::Socks5, "me:secret@127.0.0.1:9050").ok();
        use_route(&route);
        let user = |tab: Option<&str>| {
            let tab = tab.map(domain);
            match way_to(&domain("cdn.example"), tab.as_ref()) {
                WayOut::Through(proxy) => {
                    assert_eq!(
                        (proxy.address(), &*proxy.password),
                        ("127.0.0.1:9050".into(), "secret")
                    );
                    proxy.user.clone()
                }
                way => panic!("{way:?}"),
            }
        };
        assert_eq!(user(Some("news.example")), "news.example");
        assert_eq!(user(Some("shop.onion")), "shop.onion");
        assert_eq!(user(None), "-");
        for name in ["localhost", "printer", "nas.local"] {
            assert_eq!(way_to(&domain(name), None), WayOut::Nowhere, "{name}");
        }
        assert!(may_connect("127.0.0.1", Some(9050)));
        for (host, port) in
            [("127.0.0.1", Some(9051)), ("127.0.0.1", None), ("192.0.2.1", Some(9050))]
        {
            assert!(!may_connect(host, port), "{host} {port:?}");
        }
        use_route(&Route::default());
        assert!(may_connect("192.0.2.1", Some(443)) && !is_hidden());
    }
}
