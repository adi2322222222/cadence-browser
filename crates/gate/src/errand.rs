//! Files that the person asks for, such as a picture that they want to save.
//!
//! The browser asks the network for them itself. The page that shows the picture has no part in it
//! and never hears of it, but the website gets no more than what that page would have sent: the same
//! cookies, and nothing for a program at the person's home if the page is from somewhere else.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use hedgewren_core::Url;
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

use crate::Download;
use crate::download::Arriving;
use crate::gate::client;

/// Only the browser's copy of a request has this. It never goes to a website.
const NOTE: HeaderName = HeaderName::from_static("hedgewren-errand");

/// The browser's own connection to the network.
static NETWORK: Mutex<Option<ResourceThreads>> = Mutex::new(None);

/// The files that nobody has answered for yet.
static ERRANDS: LazyLock<Mutex<HashMap<RequestId, Arriving>>> = LazyLock::new(Mutex::default);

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

/// Asks the network for a file. It arrives in the temporary folder of the browser, whatever it is.
/// Returns nothing if there is no network yet.
pub fn fetch(tab: WebViewId, errand: Errand) -> Option<Download> {
    let network = lock(&NETWORK).clone()?;
    let request = request(tab, &errand);
    let (download, arriving) = Download::ask_for(errand)?;
    lock(&ERRANDS).insert(request.id, arriving);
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

/// Remembers how to reach the network.
pub(crate) fn use_network(network: &ResourceThreads) {
    lock(&NETWORK).get_or_insert_with(|| network.clone());
}

/// The file that this request was sent for. The network asks once it has an answer.
pub(crate) fn take(request: &Request) -> Option<Arriving> {
    lock(&ERRANDS).remove(&request.id)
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
    lock(&ERRANDS).insert(request.id, arriving);
}
