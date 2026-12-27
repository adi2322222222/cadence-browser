//! Knows which pages are clean: they are signed in nowhere, and what websites store in them is on a
//! side of its own. Nothing gets from there to the tabs of the person, or the other way round.
//!
//! All clean pages that are open at the same time share one side, so whoever signs in on one page
//! can go on in another. Once the last one is closed, the side is gone with everything on it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;

use net_traits::{CoreResourceMsg, ResourceThreads};
use servo_base::generic_channel::GenericSend;
use servo_base::id::WebViewId;
use servo_url::{Host, ImmutableOrigin};
use storage_traits::StorageThreads;
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};

use crate::kept::{ask, origins};
use crate::site;

/// Stands for a side that is gone. The first real one has the number 1.
const GONE: u64 = 0;

/// Locked while a clean page starts, so that nobody can take it for a page of the person before its
/// name is here.
static CLEAN: LazyLock<Mutex<Clean>> = LazyLock::new(Mutex::default);

thread_local! {
    static IS_OPENING: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
struct Clean {
    /// The side of every clean page that ever was, because news about a page can arrive after it
    /// closed. Then it must not count as a page of the person.
    sides: HashMap<WebViewId, u64>,
    open: HashSet<WebViewId>,
    /// How many sides are gone.
    gone: u64,
    /// How to reach what this side knows, if one of its pages has a process.
    threads: Option<(ResourceThreads, StorageThreads)>,
}

/// Opens a page on the clean side. `open` starts it and returns its name with it.
pub fn open_clean<T>(open: impl FnOnce() -> (WebViewId, T)) -> T {
    let mut clean = lock();
    IS_OPENING.set(true);
    let (tab, page) = open();
    IS_OPENING.set(false);
    let side = clean.gone + 1;
    clean.sides.insert(tab, side);
    clean.open.insert(tab);
    page
}

/// Announces that a page is closed. If it was the last clean one, everything on its side goes.
pub fn close_clean(tab: WebViewId) {
    let mut clean = lock();
    if !clean.open.remove(&tab) || !clean.open.is_empty() {
        return;
    }
    // From now on, no gate of this side lets anything through.
    clean.gone += 1;
    let side = clean.gone;
    let Some((network, storage)) = clean.threads.take() else { return };
    // The network starts anew when it hears this on the clean side. Whatever the pages asked for
    // came before it, and whatever the next side asks for comes after it.
    let _ = network.send(CoreResourceMsg::ClearCache(None));
    drop(clean);
    // The next side uses other names, so nobody has to wait for this.
    let forget = move || forget(side, &storage);
    thread::Builder::new().name("Clean".into()).spawn(forget).expect("can start a thread");
}

/// Whether this thread opens a clean page right now. The engine asks this when it makes a place to
/// draw, which a clean page has for itself.
pub fn is_opening_clean() -> bool {
    IS_OPENING.get()
}

/// Whether a page is or was a clean one.
pub fn is_clean(tab: WebViewId) -> bool {
    lock().sides.contains_key(&tab)
}

/// The number of the side on which a clean page is. A page that nobody announced is on none.
pub fn clean_side(tab: WebViewId) -> u64 {
    lock().sides.get(&tab).copied().unwrap_or(GONE)
}

/// Remembers how to reach what this side knows.
pub(crate) fn use_threads(side: u64, network: &ResourceThreads, storage: &StorageThreads) {
    let mut clean = lock();
    if clean.gone + 1 == side {
        clean.threads.get_or_insert_with(|| (network.clone(), storage.clone()));
    }
}

/// Passes on what a page says, unless it was a clean one and its side is gone.
pub(crate) fn pass_on(side: Option<u64>, send: impl FnOnce()) {
    let Some(side) = side else { return send() };
    let clean = lock();
    if clean.gone + 1 == side {
        send();
    }
}

/// The origin under which a page of this side stores things. The storage of the clean side is
/// another one anyway. But the browser also tells the pages of an origin about each other, and it
/// forgets whole websites by their name.
///
/// `kind` says what is special about it, and may be empty.
pub(crate) fn origin(
    side: u64,
    host: &str,
    kind: &str,
    scheme: String,
    port: u16,
) -> ImmutableOrigin {
    // The storage reads this as an address again, and that has rules for letters of languages that
    // are written from right to left. No website has a name that ends like this.
    let mut host = host.replace("xn--", "xn-_-");
    if host.ends_with('.') {
        host.push_str("dot");
    }
    ImmutableOrigin::Tuple(scheme, Host::Domain(format!("{host}.{}", ending(side, kind))), port)
}

fn ending(side: u64, kind: &str) -> String {
    format!("clean{side}{kind}")
}

/// Deletes what the pages of a side stored.
fn forget(side: u64, storage: &StorageThreads) {
    let endings = ["", "-inside", "-claimed"].map(|kind| ending(side, kind));
    for kind in [WebStorageType::Local, WebStorageType::Session] {
        let sites = origins(storage, kind).unwrap_or_default().into_iter().filter_map(|origin| {
            let Some(Host::Domain(site)) = site(&origin) else { return None };
            let (_, last) = site.rsplit_once('.')?;
            endings.iter().any(|ending| ending == last).then_some(site)
        });
        let sites: HashSet<String> = sites.collect();
        let sites = sites.into_iter().collect();
        let _ = ask(storage, |reply| WebStorageThreadMsg::ClearDataForSites(reply, kind, sites));
    }
}

fn lock() -> MutexGuard<'static, Clean> {
    CLEAN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use servo_url::ServoUrl;

    use super::*;

    const HOSTS: [&str; 7] = [
        "news.example",
        "news.example.",
        "xn--4dbrk0ce.example",
        "xn--kgbechtv",
        "127.0.0.1",
        "9.example",
        "localhost",
    ];

    /// The storage panics at an origin that is no address, and that would end the browser.
    #[test]
    fn every_name_is_an_address() {
        for own in HOSTS {
            for tab in HOSTS {
                for (host, kind) in [
                    (own.to_owned(), ""),
                    (format!("{own}.in-tab.{tab}"), "-inside"),
                    (format!("{own}.in-tab.{tab}"), "-claimed"),
                ] {
                    let origin = origin(3, &host, kind, "https".into(), 443);
                    let address = ServoUrl::parse(&origin.ascii_serialization());
                    let address = address.unwrap_or_else(|error| panic!("{origin:?}: {error}"));
                    assert_eq!(address.origin(), origin);
                }
            }
        }
    }

    #[test]
    fn sides_and_websites_never_share_a_name() {
        let mut names = HashSet::new();
        for (side, kind) in [(1, ""), (1, "-inside"), (1, "-claimed"), (2, ""), (11, "")] {
            for host in HOSTS {
                let origin = origin(side, host, kind, "https".into(), 443);
                assert!(names.insert(origin.ascii_serialization().into_owned()), "{origin:?}");
            }
        }
        assert!(HOSTS.iter().all(|host| !names.contains(&*format!("https://{host}"))));
    }

    #[test]
    fn nothing_passes_once_its_side_is_gone() {
        let is_heard = |side| {
            let mut is_heard = false;
            pass_on(side, || is_heard = true);
            is_heard
        };
        // Other tests don't open clean pages, so this is the side that is open.
        let side = lock().gone + 1;
        assert!(is_heard(None) && is_heard(Some(side)));
        assert!(!is_heard(Some(side + 1)) && !is_heard(Some(side - 1)));
    }
}
