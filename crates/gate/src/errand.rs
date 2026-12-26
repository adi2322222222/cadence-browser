//! Files that the person asks for, such as a picture that they want to save.
//!
//! The browser asks the network for them itself. The page that shows the picture has no part in it
//! and never hears of it, but the website gets no more than what that page would have sent: the same
//! cookies, and nothing for a program at the person's home if the page is from somewhere else.
//!
//! An agent can also read files on the clean side, where no website knows the person.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use hedgewren_core::{RequestKind, Url, Verdict};
use http::{HeaderMap, HeaderName, HeaderValue};
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::policy_container::PolicyContainer;
use net_traits::pub_domains::Site;
use net_traits::request::{
    CredentialsMode, Destination, Origin, Referrer, Request, RequestBuilder, RequestId, RequestMode,
};
use net_traits::{CoreResourceMsg, FetchChannels, ReferrerPolicy, ResourceThreads};
use servo_base::generic_channel::GenericSend;
use servo_base::id::WebViewId;
use servo_url::{ImmutableOrigin, ServoUrl};
use storage_traits::StorageThreads;

use crate::clean::{self, Stay};
use crate::download::Arriving;
use crate::gate::client;
use crate::news::{self, Failure};
use crate::{Download, PageFile, Rules};

/// Only the browser's copy of a request has this. It never goes to a website.
const NOTE: HeaderName = HeaderName::from_static("hedgewren-errand");

/// The browser's own connection to the network.
static NETWORK: Mutex<Option<ResourceThreads>> = Mutex::new(None);

/// The files that nobody has answered for yet.
static ERRANDS: LazyLock<Mutex<HashMap<RequestId, Asked>>> = LazyLock::new(Mutex::default);

struct Asked {
    file: Arriving,
    /// Whether the person knows nothing of it, because an agent reads it.
    is_reading: bool,
}

/// A file to bring.
#[derive(Clone, Debug, PartialEq)]
pub struct Errand {
    pub address: Url,
    /// The page with the link or the picture. Without one, the person knows the address themselves.
    pub page: Option<Url>,
    /// Whether the page shows it as a picture. Otherwise the page only links to it.
    pub is_picture: bool,
    /// What the page calls it. The website has the last word.
    pub name: Option<String>,
}

impl Errand {
    /// The same for an address without tracking codes.
    pub fn without_codes(mut self, rules: &Rules) -> Self {
        if !self.is_picture && matches!(self.address.scheme(), "http" | "https") {
            let is_wish = self.page.is_none();
            self.address = without_codes(rules, self.address, is_wish);
        }
        self
    }
}

fn without_codes(rules: &Rules, address: Url, asked_by_person: bool) -> Url {
    let request = hedgewren_core::Request {
        url: address.clone(),
        page: Some(address.clone()),
        kind: RequestKind::Page,
        method: "GET".to_owned(),
        asked_by_person,
    };
    match rules.judge(&request) {
        Verdict::OpenInstead(address) => address,
        _ => address,
    }
}

/// Reads the start of the file at an address on the clean side, whatever it is. It stays in memory.
/// Nothing on the person's own computer and in their home network answers, unless `may_go_home`.
/// Returns nothing if there is no network. While the engine starts, this waits for it.
pub fn read_file(side: &Stay, address: &Url, may_go_home: bool) -> Option<PageFile> {
    let address = without_codes(news::rules()?, address.clone(), false);
    let origin = ImmutableOrigin::new_opaque();
    let mut client = client(Origin::Origin(origin.clone()));
    if !may_go_home {
        // Then a website asks for the page, and not the person. Websites get nothing at home.
        client.network_partition_key = Some(Site::from_origin(&origin));
    }
    let address = UrlWithBlobClaim::new(ServoUrl::from_url(address), None);
    let request = RequestBuilder::new(None, address, Referrer::NoReferrer)
        .destination(Destination::Document)
        .mode(RequestMode::Navigate)
        .credentials_mode(CredentialsMode::Include)
        .policy_container(Arc::new(PolicyContainer::default()))
        .origin(origin)
        .client(client);
    let file = Arriving::in_memory();
    let asked = Asked { file: file.clone(), is_reading: true };
    let id = request.id;
    lock(&ERRANDS).insert(id, asked);
    if side.send(CoreResourceMsg::Fetch(request, FetchChannels::Prefetch)).is_none() {
        lock(&ERRANDS).remove(&id);
        return None;
    }
    Some(PageFile::new(file))
}

/// Asks the network for a file. It arrives in the temporary folder of the browser, whatever it is.
/// Returns nothing if there is no network yet.
pub fn fetch(tab: WebViewId, errand: Errand) -> Option<Download> {
    let network = lock(&NETWORK).clone()?;
    let request = request(tab, &errand);
    let (download, arriving) = Download::ask_for(errand)?;
    lock(&ERRANDS).insert(request.id, Asked { file: arriving, is_reading: false });
    network.send(CoreResourceMsg::Fetch(request, FetchChannels::Prefetch)).ok()?;
    Some(download)
}

fn request(tab: WebViewId, errand: &Errand) -> RequestBuilder {
    let page = errand.page.clone().map(ServoUrl::from_url);
    let origin = page.as_ref().map_or_else(ImmutableOrigin::new_opaque, ServoUrl::origin);
    let referrer = page.map_or(Referrer::NoReferrer, Referrer::ReferrerUrl);
    let mut client = client(Origin::Origin(origin.clone()));
    // For a page, this is the one that asked, and for a picture, it is the one around it.
    client.network_partition_key = errand.page.is_some().then(|| Site::from_origin(&origin));
    let (destination, mode) = if errand.is_picture {
        (Destination::Image, RequestMode::NoCors)
    } else {
        (Destination::Document, RequestMode::Navigate)
    };
    let address = ServoUrl::from_url(errand.address.clone());
    RequestBuilder::new(Some(tab), UrlWithBlobClaim::new(address, None), referrer)
        .destination(destination)
        .mode(mode)
        .credentials_mode(CredentialsMode::Include)
        .referrer_policy(ReferrerPolicy::StrictOriginWhenCrossOrigin)
        .policy_container(Arc::new(PolicyContainer::default()))
        .origin(origin)
        .client(client)
}

/// Remembers how to reach the network for the pages of the person, and what the clean side has of its
/// own. The engine calls this once it starts.
pub fn use_networks(
    network: &ResourceThreads,
    clean_network: &ResourceThreads,
    clean_storage: &StorageThreads,
) {
    lock(&NETWORK).get_or_insert_with(|| network.clone());
    clean::use_threads(clean_network, clean_storage);
}

/// The file that this request was sent for. The network asks once it has an answer.
pub(crate) fn take(request: &Request) -> Option<Arriving> {
    lock(&ERRANDS).remove(&request.id).map(|asked| asked.file)
}

/// Whether the browser reads this file on the clean side. No tab has to do with that.
pub(crate) fn is_reading(request: &Request) -> bool {
    lock(&ERRANDS).get(&request.id).is_some_and(|asked| asked.is_reading)
}

/// Notes why the browser doesn't ask for a file that it reads.
pub(crate) fn refuse(request: &Request, why: Failure) {
    if let Some(asked) = lock(&ERRANDS).get(&request.id) {
        asked.file.refuse(why);
    }
}

/// Writes down whether the browser itself sent a request.
pub(crate) fn note(request: &Request, headers: &mut HeaderMap) {
    // Replaces what a page may have written there.
    headers.remove(&NOTE);
    if is_known(request) {
        headers.insert(NOTE, HeaderValue::from_static("yes"));
    }
}

/// Whether the browser itself sent this request.
pub(crate) fn is_known(request: &Request) -> bool {
    lock(&ERRANDS).contains_key(&request.id)
}

/// Whether the browser itself sent a request with these headers, to [`fetch`] a file.
pub fn is_errand(headers: &HeaderMap) -> bool {
    headers.contains_key(&NOTE)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets a test act as the network.
#[cfg(test)]
pub(crate) fn expect(request: &Request, arriving: Arriving) {
    lock(&ERRANDS).insert(request.id, Asked { file: arriving, is_reading: false });
}
