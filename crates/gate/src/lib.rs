//! Keeps websites apart, so that nobody can recognise a person on another website.
//!
//! A website that is part of other websites, such as an advertiser or a video player, gets no
//! cookies there. What it stores is kept separately for every website it is part of.
//!
//! Servo doesn't do this. Our copies of its network and coordination parts call this crate, and
//! all the rules are here. Each page process reaches the network and the storage only through a
//! [`Gate`] in the browser process, so a page process that was taken over can't skip them.

pub mod apart;
mod asker;
mod clean;
mod cookies;
pub mod dns;
mod doors;
mod download;
pub mod drawing;
mod early;
mod errand;
pub mod fence;
mod files;
mod font;
#[cfg(fuzzing)]
pub mod fuzz;
mod gate;
mod home;
mod kept;
mod news;
pub mod opaque;
mod page_file;
pub mod pictures;
mod route;
mod rules;
mod running;
mod sleep;
#[cfg(any(test, fuzzing))]
mod test_requests;
pub mod through;

use net_traits::pub_domains::{Site, reg_suffix};
use net_traits::request::{Destination, Request};
use servo_url::{Host, ImmutableOrigin};

pub use asker::{Asker, headers_with_asker, is_stranger};
pub use clean::{Purpose, Stay, clean_side, close_clean, is_clean, is_opening_clean, open_clean};
pub use cookies::Cookies;
pub use doors::{Ahead, Doors};
pub use download::{Arriving, Download, Progress, show_text};
pub use errand::{Errand, fetch, is_errand, read_file, use_networks};
pub use files::{FileCache, SiteName, forget_files_except, site_name, use_cache};
pub use font::clean_font;
pub use gate::{
    Gate, Load, Move, Next, Tab, Way, after, allow_checks, allow_fast_scripts, hand_over,
};
pub use hedgewren_core::{Dressing, Proxy, ProxyKind, Resolver, StandIn};
pub use hedgewren_names::behind as names_behind;
pub use home::{
    close_home, is_home_closed, leads_home, learn, open_away_from_home, outdated_name, unknown_name,
};
pub use kept::{
    CookieJar, SiteStore, cookies_changed, forget_site, forget_sites, gather, keep_sites, use_jar,
};
pub use news::{
    Failure, File, FileAnswer, Log, Mailbox, News, Traffic, Underway, listen, report_failure,
    underway,
};
pub use page_file::{Contents, PageFile};
pub use route::{
    WayOut, has_alias, has_proxy, is_hidden, is_never_asked, may_connect, remember, remember_key,
    remembered, remembered_key, resolver_of, route_number, use_route, way_to,
};
pub use rules::{
    Decision, Reply, Rules, add_policy, check_part, decide, dress, hides_origin, kind,
    shorten_referrer,
};
pub use running::{Parts, Running, ask as ask_for_parts, running};
pub use sleep::{Sending, has_to_sleep, is_sending, note_sleep, send_to_sleep, sleeps};

/// The part of an origin that belongs to one owner: `example.co.uk` for
/// `https://shop.example.co.uk`. Pages without an address, such as `data:` pages, have none.
///
/// The scheme doesn't count, because everything outside this computer is encrypted.
fn site(origin: &ImmutableOrigin) -> Option<Host> {
    match origin {
        ImmutableOrigin::Tuple(_, Host::Domain(domain), _) => {
            Some(Host::Domain(reg_suffix(domain).to_owned()))
        }
        ImmutableOrigin::Tuple(_, address, _) => Some(address.clone()),
        ImmutableOrigin::Opaque(_) => None,
    }
}

/// The site in the tab that a request belongs to, or `None` if nobody noted it.
pub fn tab(request: &Request) -> Option<Host> {
    match request.destination {
        Destination::Document => site(&request.current_url().origin()),
        _ => host(request.client.as_ref()?.network_partition_key.as_ref()?).cloned(),
    }
}

fn host(site: &Site) -> Option<&Host> {
    match site {
        Site::Tuple { host, .. } => Some(host),
        Site::Opaque(_) => None,
    }
}
