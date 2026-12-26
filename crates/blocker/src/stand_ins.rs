//! Empty scripts, pictures and texts for pages that can't go on without what was blocked.
//!
//! The lists call them by the names that uBlock Origin uses. Everything in them is our own.

use std::collections::HashMap;
use std::sync::LazyLock;

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use hedgewren_core::{RequestKind, StandIn};

const SCRIPT: &str = "application/javascript";

/// The names of each one, its media type, and what is in it.
const ALL: [(&[&str], &str, &[u8]); 24] = [
    (&["noop.js", "noopjs", "abp-resource:blank-js"], SCRIPT, b"(() => {})();"),
    (&["noop.txt", "nooptext", "empty"], "text/plain", b""),
    (&["noop.css", "noopcss", "blank-css"], "text/css", b""),
    (&["noop.html", "noopframe"], "text/html", b"<!DOCTYPE html><title></title>"),
    (&["noop.json", "noopjson"], "application/json", b"{}"),
    (&["noop-vast2.xml", "noopvast-2.0"], "text/xml", b"<VAST version=\"2.0\"></VAST>"),
    (&["noop-vast3.xml", "noopvast-3.0"], "text/xml", b"<VAST version=\"3.0\"></VAST>"),
    (&["noop-vast4.xml", "noopvast-4.0"], "text/xml", b"<VAST version=\"4.0\"></VAST>"),
    (
        &["noop-vmap1.xml", "noopvmap-1.0"],
        "text/xml",
        b"<vmap:VMAP xmlns:vmap=\"http://www.iab.net/videosuite/vmap\" version=\"1.0\"></vmap:VMAP>",
    ),
    (&["1x1.gif", "1x1-transparent.gif"], "image/gif", include_bytes!("stand_ins/1x1.gif")),
    (&["2x2.png", "2x2-transparent.png"], "image/png", include_bytes!("stand_ins/2x2.png")),
    (&["3x2.png", "3x2-transparent.png"], "image/png", include_bytes!("stand_ins/3x2.png")),
    (&["32x32.png", "32x32-transparent.png"], "image/png", include_bytes!("stand_ins/32x32.png")),
    (
        &["google-analytics_analytics.js", "google-analytics.com/analytics.js"],
        SCRIPT,
        include_bytes!("stand_ins/analytics.js"),
    ),
    (
        &["google-analytics_ga.js", "google-analytics.com/ga.js"],
        SCRIPT,
        include_bytes!("stand_ins/ga.js"),
    ),
    (
        &["google-analytics_cx_api.js", "google-analytics.com/cx/api.js"],
        SCRIPT,
        b"window.cxApi = { chooseVariation: () => 0, getChosenVariation: () => 0, setAllowHash() {},\
          setChosenVariation() {}, setCookiePath() {}, setDomainName() {} };",
    ),
    (
        &["googletagmanager_gtm.js", "googletagmanager.com/gtm.js"],
        SCRIPT,
        include_bytes!("stand_ins/gtm.js"),
    ),
    (
        &["googletagservices_gpt.js", "googletagservices.com/gpt.js", "googletagservices-gpt"],
        SCRIPT,
        include_bytes!("stand_ins/gpt.js"),
    ),
    (
        &["googlesyndication_adsbygoogle.js", "googlesyndication.com/adsbygoogle.js"],
        SCRIPT,
        include_bytes!("stand_ins/adsbygoogle.js"),
    ),
    (&["google-ima.js", "google-ima3"], SCRIPT, include_bytes!("stand_ins/ima.js")),
    (
        &["fingerprint2.js", "fingerprint3.js", "fingerprintjs.js"],
        SCRIPT,
        include_bytes!("stand_ins/fingerprint.js"),
    ),
    (
        &["prebid-ads.js", "nitropay_ads.js"],
        SCRIPT,
        b"window.canRunAds = true; window.isAdBlockActive = false;",
    ),
    (&["amazon_apstag.js"], SCRIPT, include_bytes!("stand_ins/apstag.js")),
    (
        &["scorecardresearch_beacon.js", "scorecardresearch.com/beacon.js"],
        SCRIPT,
        b"window.COMSCORE = { purge() { window._comscore = []; }, beacon() {} };",
    ),
];

/// The library gives back an address that contains the whole thing.
static BY_ADDRESS: LazyLock<HashMap<String, StandIn>> = LazyLock::new(|| {
    let entry = |(_, media, body): (_, _, &'static [u8])| {
        let address = format!("data:{media};base64,{}", BASE64_STANDARD.encode(body));
        (address, StandIn { media, body })
    };
    ALL.into_iter().map(entry).collect()
});

pub(crate) fn all() -> impl Iterator<Item = Resource> {
    ALL.into_iter().map(|(names, media, body)| Resource {
        name: names[0].to_owned(),
        aliases: names[1..].iter().map(|&name| name.to_owned()).collect(),
        kind: ResourceType::Mime(MimeType::from(media)),
        content: BASE64_STANDARD.encode(body),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    })
}

pub(crate) fn find(address: &str) -> Option<StandIn> {
    BY_ADDRESS.get(address).copied()
}

/// What takes the place of something that the page shows, so that nobody sees the sign for a broken
/// picture.
pub(crate) fn nothing(kind: RequestKind) -> Option<StandIn> {
    let name = match kind {
        RequestKind::Image => "1x1.gif",
        RequestKind::Frame => "noop.html",
        _ => return None,
    };
    let (_, media, body) = ALL.into_iter().find(|(names, ..)| names[0] == name)?;
    Some(StandIn { media, body })
}
