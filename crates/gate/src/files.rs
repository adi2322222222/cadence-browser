//! Lets the browser forget the files that the network keeps for the next time, once nobody has the
//! website open for which they came.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use servo_url::{Host, ServoUrl};

use crate::site;

/// The website that a tab shows, the way the network notes it on every file.
pub type SiteName = Host;

/// The files that the network keeps in memory.
pub trait FileCache: Send + Sync {
    /// Forgets all files except those that came for one of these websites.
    fn keep_only(&self, sites: &HashSet<SiteName>);
}

static CACHE: Mutex<Option<Arc<dyn FileCache>>> = Mutex::new(None);

/// The network calls this once.
pub fn use_cache(cache: Arc<dyn FileCache>) {
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = Some(cache);
}

/// Forgets the files of all websites except these.
pub fn forget_files_except(sites: &HashSet<SiteName>) {
    let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(cache) = cache {
        cache.keep_only(sites);
    }
}

/// The website that a tab with this address shows. Addresses such as `data:` have none.
pub fn site_name(address: &ServoUrl) -> Option<SiteName> {
    site(&address.origin())
}
