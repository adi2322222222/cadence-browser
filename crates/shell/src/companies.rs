//! Who is behind the addresses that trackers use.
//!
//! These are the ones that turn up most, written down by hand. A name is there so that people
//! recognise it, so it is the one that they know, and not the one in the register of companies.

use hedgewren_core::{Url, site};

/// The websites of each company.
const COMPANIES: &[(&str, &[&str])] = &[
    ("Adform", &["adform.net", "adformdsp.net"]),
    (
        "Adobe",
        &[
            "2o7.net",
            "adobedtm.com",
            "demdex.net",
            "everesttech.net",
            "omtrdc.net",
            "typekit.net",
            "adobe.com",
            "adobe.io",
        ],
    ),
    (
        "Amazon",
        &["amazon-adsystem.com", "amazon.com", "amazon.de", "amazon.co.uk", "media-amazon.com"],
    ),
    ("Amplitude", &["amplitude.com"]),
    ("AppsFlyer", &["appsflyer.com", "appsflyersdk.com"]),
    ("Branch", &["app.link", "branch.io"]),
    ("Chartbeat", &["chartbeat.com", "chartbeat.net"]),
    ("Cloudflare", &["cloudflareinsights.com", "cloudflare.com"]),
    ("Comscore", &["comscore.com", "scorecardresearch.com"]),
    ("Contentsquare", &["contentsquare.com", "contentsquare.net", "hotjar.com", "hotjar.io"]),
    ("Cookiebot", &["cookiebot.com", "cookiebot.eu"]),
    ("Crazy Egg", &["crazyegg.com"]),
    ("Criteo", &["bidswitch.net", "criteo.com", "criteo.net"]),
    ("Datadog", &["datadoghq-browser-agent.com", "datadoghq.com", "datadoghq.eu"]),
    ("DoubleVerify", &["doubleverify.com", "dv.tech"]),
    ("Fullstory", &["fullstory.com"]),
    ("Gemius", &["gemius.com", "gemius.pl"]),
    (
        "Google",
        &[
            "admob.com",
            "adsensecustomsearchads.com",
            "doubleclick.com",
            "doubleclick.net",
            "google-analytics.com",
            "google.com",
            "google.ro",
            "googleadservices.com",
            "imasdk.googleapis.com",
            "googlesyndication.com",
            "googletagmanager.com",
            "googletagservices.com",
            "gstatic.com",
            "youtube.com",
            "ytimg.com",
        ],
    ),
    ("HubSpot", &["hs-analytics.net", "hs-banner.com", "hs-scripts.com", "hubspot.com"]),
    ("Index Exchange", &["casalemedia.com", "indexww.com"]),
    ("Integral Ad Science", &["adsafeprotected.com"]),
    ("LiveRamp", &["pippio.com", "rlcdn.com"]),
    ("Lotame", &["crwdcntrl.net"]),
    ("Magnite", &["rubiconproject.com", "spotxchange.com"]),
    ("Meta", &["facebook.com", "facebook.net", "fbcdn.net", "instagram.com", "threads.com"]),
    (
        "Microsoft",
        &["adnxs.com", "adnxs-simple.com", "bing.com", "clarity.ms", "microsoft.com", "msn.com"],
    ),
    ("LinkedIn", &["licdn.com", "linkedin.com"]),
    ("Mixpanel", &["mixpanel.com", "mxpnl.com"]),
    ("New Relic", &["newrelic.com", "nr-data.net"]),
    ("Nielsen", &["exelator.com", "imrworldwide.com"]),
    ("OneTrust", &["cookielaw.org", "onetrust.com"]),
    ("OpenX", &["openx.net"]),
    ("Optimizely", &["optimizely.com"]),
    ("Outbrain", &["outbrain.com", "outbrainimg.com"]),
    ("Pinterest", &["pinimg.com", "pinterest.com"]),
    ("PubMatic", &["pubmatic.com"]),
    ("Quantcast", &["quantcast.com", "quantcount.com", "quantserve.com"]),
    ("Reddit", &["reddit.com", "redditstatic.com"]),
    ("Segment", &["segment.com", "segment.io"]),
    ("Sentry", &["sentry-cdn.com", "sentry.io"]),
    ("Smart AdServer", &["sascdn.com", "smartadserver.com"]),
    ("Snapchat", &["sc-static.net", "snapchat.com"]),
    ("Taboola", &["taboola.com", "taboolasyndication.com"]),
    ("Teads", &["teads.tv"]),
    ("The Trade Desk", &["adsrvr.org"]),
    ("TikTok", &["byteoversea.com", "tiktok.com", "tiktokcdn.com", "ttwstatic.com"]),
    ("TripleLift", &["3lift.com"]),
    ("X", &["ads-twitter.com", "t.co", "twimg.com", "twitter.com", "x.com"]),
    ("Yahoo", &["yahoo.com", "yimg.com"]),
    ("Yandex", &["yandex.net", "yandex.ru", "yastatic.net"]),
];

/// The company that this address belongs to, if it is one of the well-known ones.
pub fn company(address: &Url) -> Option<&'static str> {
    let site = site(address)?;
    let is_its = |(_, sites): &&(&str, &[&str])| sites.contains(&site);
    COMPANIES.iter().find(is_its).map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_site_is_written_down_once_and_as_a_site() {
        let mut known = HashSet::new();
        for (name, sites) in COMPANIES {
            assert!(!sites.is_empty() && known.insert(*name), "{name}");
            for name in *sites {
                assert!(known.insert(name), "{name} is there twice");
                let address = Url::parse(&format!("https://www.{name}/")).unwrap();
                assert_eq!(site(&address), Some(*name), "it would never be found");
            }
        }
    }

    #[test]
    fn a_company_has_many_addresses() {
        let of = |address| company(&Url::parse(address).unwrap());
        assert_eq!(of("https://www.google-analytics.com/g/collect"), Some("Google"));
        assert_eq!(of("https://securepubads.g.doubleclick.net/tag/js/gpt.js"), Some("Google"));
        assert_eq!(of("https://connect.facebook.net/en_US/fbevents.js"), Some("Meta"));
        assert_eq!(of("https://google.com.example.org/"), None);
        assert_eq!(of("about:blank"), None);
    }
}
