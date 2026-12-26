//! Requests for the unit tests.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};

use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::pub_domains::Site;
use net_traits::request::{Destination, Origin, Referrer, RequestBuilder};
use servo_base::id::{PipelineNamespace, PipelineNamespaceId, TEST_PIPELINE_ID, TEST_WEBVIEW_ID};
// Brings along the list of domain endings.
use servo_default_resources as _;
use servo_url::{ImmutableOrigin, ServoUrl};

use crate::gate::client;

/// Lets this test make up names that no other test uses.
pub(crate) fn allow_names() {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    thread_local!(static DONE: Cell<bool> = const { Cell::new(false) });
    if !DONE.replace(true) {
        PipelineNamespace::install(PipelineNamespaceId(NEXT.fetch_add(1, Ordering::Relaxed)));
    }
}

pub(crate) fn url(address: &str) -> ServoUrl {
    ServoUrl::parse(address).unwrap()
}

pub(crate) fn origin(address: &str) -> ImmutableOrigin {
    url(address).origin()
}

pub(crate) fn site(address: &str) -> Site {
    Site::from_origin(&origin(address))
}

/// A request for `address` that a page of `asked_by` sends.
pub(crate) fn request(address: &str, kind: Destination, asked_by: &str) -> RequestBuilder {
    let asked_by = Origin::Origin(origin(asked_by));
    let client = client(asked_by.clone());
    let address = UrlWithBlobClaim::new(url(address), None);
    let mut request =
        RequestBuilder::new(Some(TEST_WEBVIEW_ID), address, Referrer::NoReferrer).destination(kind);
    request.origin = asked_by;
    request.client = Some(client);
    request.pipeline_id = Some(TEST_PIPELINE_ID);
    request
}
