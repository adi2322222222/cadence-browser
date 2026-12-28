//! Lets what a website stored come back the next time the browser starts, if the person wants that.
//!
//! Servo could do this by itself, but it writes everything into files that every program can read.
//! So it keeps nothing, and this puts everything into the hands of a [`SiteStore`] instead.
//!
//! It is only about websites in a tab. What a website stores inside another one is still forgotten.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use log::warn;
use serde::{Deserialize, Serialize};
use servo_base::generic_channel::{GenericSend, GenericSender, channel};
use servo_base::id::{TEST_WEBVIEW_ID, WebViewId};
use servo_url::{Host, ImmutableOrigin, ServoUrl};
use storage_traits::StorageThreads;
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};

use crate::site;

/// The storage asks which tab a message is for, and then uses that only for what a tab forgets.
const NO_TAB: WebViewId = TEST_WEBVIEW_ID;
const LOCAL: WebStorageType = WebStorageType::Local;

/// How many bytes of a site's `localStorage` come back. Every part of a site may store 5 MB, and a
/// site can have any number of parts.
const MOST_STORED: usize = 10 << 20;

/// Where the browser keeps what websites store.
pub trait SiteStore: Send + Sync {
    /// Returns what [`gather`] returned for this site the last time.
    fn load(&self, site: &str) -> Option<Vec<u8>>;

    /// The site stored or deleted something. The network and the storage wait for this, so it
    /// can't call [`gather`] itself.
    fn changed(&self, site: &str);
}

/// The cookies in the browser's network.
pub trait CookieJar: Send + Sync {
    /// The cookies of a site that are meant to outlast the browser, each as a text.
    fn lasting(&self, site: &str) -> Vec<String>;

    /// Puts cookies back. One that is there already is newer, so it stays.
    fn put_back(&self, site: &str, cookies: Vec<String>);

    /// Forgets all cookies of a site.
    fn forget(&self, site: &str);

    fn empty(&self);
}

#[derive(Default)]
struct Parts {
    store: Option<Arc<dyn SiteStore>>,
    jar: Option<Arc<dyn CookieJar>>,
    storage: Option<StorageThreads>,
}

/// Never locked for longer than it takes to look at it, because the network needs it while it holds
/// its cookies.
static PARTS: LazyLock<Mutex<Parts>> = LazyLock::new(Mutex::default);

/// The sites whose things are back. Locked until they are, so that nobody saves half of them.
static LOADED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

/// What a site stored, as the [`SiteStore`] gets it.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    cookies: Vec<String>,
    /// The `localStorage` of each part of the site.
    storage: Vec<(ServoUrl, Vec<(String, String)>)>,
}

/// Sets where to keep what websites store. Without a place, they are forgotten.
pub fn keep_sites(store: Option<Arc<dyn SiteStore>>) {
    let mut loaded = lock(&LOADED);
    lock(&PARTS).store = store;
    // The new place may know more about them.
    loaded.clear();
}

/// The network calls this once.
pub fn use_jar(jar: Arc<dyn CookieJar>) {
    lock(&PARTS).jar = Some(jar);
}

/// The network calls this whenever a cookie comes or goes in the person's own tabs. `site` is the one
/// that owns it.
pub fn cookies_changed(site: &str) {
    let store = lock(&PARTS).store.clone();
    if let Some(store) = store {
        store.changed(site);
    }
}

pub(crate) fn storage_changed(site: &Host) {
    cookies_changed(&name(site));
}

/// Brings back what a site stored, before its first page asks for it.
pub(crate) fn bring_back(site: &Host, storage: &StorageThreads) {
    lock(&PARTS).storage.get_or_insert_with(|| storage.clone());
    bring_back_once(&name(site));
}

fn bring_back_once(site: &str) {
    let mut loaded = lock(&LOADED);
    let (store, jar, storage) = {
        let parts = lock(&PARTS);
        (parts.store.clone(), parts.jar.clone(), parts.storage.clone())
    };
    let (Some(store), Some(jar), Some(storage)) = (store, jar, storage) else { return };
    if !loaded.insert(site.to_owned()) {
        return;
    }
    let Some(kept) = store.load(site) else { return };
    let Ok(kept) = serde_json::from_slice::<Kept>(&kept) else {
        warn!("What a site stored is unreadable");
        return;
    };
    jar.put_back(site, kept.cookies);
    for (address, items) in kept.storage {
        let origin = address.origin();
        // A page may have stored something before the person unlocked the file, and that is newer.
        let known =
            ask(&storage, |reply| WebStorageThreadMsg::Keys(reply, LOCAL, NO_TAB, origin.clone()));
        let known: HashSet<String> = known.unwrap_or_default().into_iter().collect();
        for (key, value) in items.into_iter().filter(|(key, _)| !known.contains(key)) {
            // The storage only refuses what is too much, and it has room for what it had before.
            let _ = ask(&storage, |reply| {
                WebStorageThreadMsg::SetItem(reply, LOCAL, NO_TAB, origin.clone(), key, value)
            });
        }
    }
}

/// Returns everything of a site that should be there the next time, which is empty if there is
/// nothing. Returns `None` if the browser isn't ready or closes already.
pub fn gather(site: &str) -> Option<Vec<u8>> {
    // Whoever saves this must not lose what the site stored earlier.
    bring_back_once(site);
    let (jar, storage) = {
        let parts = lock(&PARTS);
        (parts.jar.clone()?, parts.storage.clone()?)
    };
    let mut kept = Kept { cookies: jar.lasting(site), storage: Vec::new() };
    let mut length = 0;
    for address in addresses(&storage)? {
        let origin = address.origin();
        if self::site(&origin).is_none_or(|owner| name(&owner) != site) {
            continue;
        }
        let keys =
            ask(&storage, |reply| WebStorageThreadMsg::Keys(reply, LOCAL, NO_TAB, origin.clone()));
        let mut items = Vec::new();
        for key in keys? {
            let value = ask(&storage, |reply| {
                WebStorageThreadMsg::GetItem(reply, LOCAL, NO_TAB, origin.clone(), key.clone())
            });
            // The page may have deleted it in between.
            let Some(value) = value? else { continue };
            length += key.len() + value.len();
            items.push((key, value));
        }
        if !items.is_empty() && length <= MOST_STORED {
            kept.storage.push((address, items));
        }
    }
    if kept.cookies.is_empty() && kept.storage.is_empty() {
        return Some(Vec::new());
    }
    Some(serde_json::to_vec(&kept).expect("all of this is text"))
}

/// Deletes the cookies and the stored data of all websites. Whoever keeps them has to do the same.
pub fn forget_sites() {
    forget(|jar| jar.empty(), |_| true);
}

/// Deletes the cookies and the stored data of one website, as in [`forget_sites`]. This doesn't reach
/// what it stored inside of other ones, because that is gone once they close.
pub fn forget_site(site: &str) {
    let is_own =
        |origin: &ImmutableOrigin| self::site(origin).is_some_and(|own| name(&own) == site);
    forget(|jar| jar.forget(site), is_own);
}

fn forget(cookies: impl FnOnce(&dyn CookieJar), is_meant: impl Fn(&ImmutableOrigin) -> bool) {
    // Nothing may come back in the meantime.
    let _loaded = lock(&LOADED);
    let (jar, storage) = {
        let parts = lock(&PARTS);
        (parts.jar.clone(), parts.storage.clone())
    };
    if let Some(jar) = jar {
        cookies(&*jar);
    }
    let Some(storage) = storage else { return };
    for origin in origins(&storage, LOCAL).unwrap_or_default().into_iter().filter(is_meant) {
        let _ =
            ask(&storage, |reply| WebStorageThreadMsg::Clear(reply, LOCAL, NO_TAB, origin.clone()));
    }
}

/// The addresses that stored something, without websites inside other ones.
fn addresses(storage: &StorageThreads) -> Option<Vec<ServoUrl>> {
    let origins = origins(storage, LOCAL)?.into_iter();
    let addresses = origins.filter_map(|origin| match &origin {
        ImmutableOrigin::Tuple(scheme, ..) if matches!(&**scheme, "http" | "https") => {
            ServoUrl::parse(&origin.ascii_serialization()).ok()
        }
        _ => None,
    });
    Some(addresses.collect())
}

/// Everyone who stored something, as the [`Gate`](crate::Gate) told the storage.
pub(crate) fn origins(
    storage: &StorageThreads,
    kind: WebStorageType,
) -> Option<Vec<ImmutableOrigin>> {
    let names = ask(storage, |reply| WebStorageThreadMsg::ListOrigins(reply, kind))?;
    let origin = |name: &str| {
        let address = ServoUrl::parse(name).ok()?;
        match address.origin() {
            // The gate makes up a scheme for a website inside another one.
            ImmutableOrigin::Opaque(_) => Some(ImmutableOrigin::Tuple(
                address.scheme().to_owned(),
                Host::Domain(address.host_str()?.to_owned()),
                address.port()?,
            )),
            origin => Some(origin),
        }
    };
    Some(names.iter().filter_map(|descriptor| origin(&descriptor.name)).collect())
}

/// Sends a question and waits for the answer. The storage ends with an error if nobody waits.
pub(crate) fn ask<T>(
    storage: &StorageThreads,
    question: impl FnOnce(GenericSender<T>) -> WebStorageThreadMsg,
) -> Option<T>
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    let (reply, answer) = channel()?;
    storage.send(question(reply)).ok()?;
    answer.recv().ok()
}

/// The name of a site, as the network's cookies have it.
fn name(site: &Host) -> String {
    match site {
        Host::Ipv6(address) => address.to_string(),
        site => site.to_string(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
