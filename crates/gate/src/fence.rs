//! Keeps a page on the websites that it already used, once an agent ran a script in it.
//!
//! A website can hide orders for an agent in its text. An agent that follows them could run a script
//! that reads a page and sends what is there to whoever wrote the orders. So from the moment of the
//! script on, the page and everything inside it get nothing from a website that they didn't use
//! before, and the page can't go there either. That lasts until the page is gone, because a script
//! can also wait. A click or a key still leads to another website, as anyone expects from a link.
//!
//! Windows that the page opened, or that opened it, can be told what to do by its script if they are
//! of the same website. They are in the same process then, so the fence is around all of them.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hedgewren_core::{Unwanted, Url};
use net_traits::request::{Destination, Request};
use servo_base::id::{PipelineId, WebViewId};
use servo_url::{Host, ServoUrl};

use crate::gate::{self, Gate};
use crate::news::{self, News};
use crate::site;

/// A script that the browser runs begins with this and the website if it comes from an agent. Only the
/// browser can ask for scripts this way.
const BY_AGENT: &str = "/*Hedgewren: by an agent, for ";
const END: &str = "*/";

/// How long after a click or key a page may go to a new website. Pages may open a tab for as long.
const CLICK: Duration = Duration::from_secs(5);
/// How long the last requests of a page that is gone may take to get here.
const FAREWELL: Duration = Duration::from_secs(60);
/// No honest page uses more websites than this.
const MOST_SITES: usize = 2000;

static FENCES: LazyLock<Mutex<Fences>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Fences {
    places: HashMap<PipelineId, Place>,
    /// What is known about each page that fills a tab.
    wholes: HashMap<PipelineId, Whole>,
    /// When someone last did something on purpose in a tab whose page can't go everywhere.
    acted: HashMap<WebViewId, Instant>,
    /// The tabs in which a page with a fence just went elsewhere without a click, and where it may
    /// arrive.
    leaving: HashMap<WebViewId, HashSet<Host>>,
}

/// Where a page is.
#[derive(Clone, Copy)]
struct Place {
    /// The page that fills the tab. That can be the page itself.
    whole: PipelineId,
    /// The number of the page process.
    process: u64,
}

/// A page that fills a tab, together with everything inside it.
struct Whole {
    tab: WebViewId,
    used: HashSet<Host>,
    is_fenced: bool,
    /// When an agent last ran a script in it.
    ran: Option<Instant>,
    /// Where it may come from, and where it may go on to without a click. That is anywhere, unless a
    /// script of an agent may have led here.
    way: Option<HashSet<Host>>,
    /// When it closed. Its last requests can arrive after that.
    ended: Option<Instant>,
}

/// A page that begins to load.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    pub page: PipelineId,
    pub tab: WebViewId,
    /// The page around it, if there is one.
    pub around: Option<PipelineId>,
    /// The page that opened the tab for it, if one just did.
    pub opener: Option<PipelineId>,
    /// Whether a page asked for it, and not the person.
    pub is_led: bool,
    pub address: &'a ServoUrl,
}

/// Announces a page. One that goes on in another process is announced again.
pub fn begins(start: &Start, gate: &Gate) {
    lock().begin(start, gate.number, Instant::now());
}

/// Announces that a page is gone.
pub fn ends(page: PipelineId) {
    lock().end(page, Instant::now());
}

/// What the script of an agent has to begin with. It then runs only in a page of the website at this
/// address, because another one could take its place in the meantime.
pub fn mark(address: Option<&Url>) -> String {
    let site = address.and_then(|address| name(&ServoUrl::from_url(address.clone())));
    format!("{BY_AGENT}{}{END}", site.unwrap_or_default())
}

/// Whether a script of the browser may run in the page of a tab. If it comes from an agent, this puts a
/// fence around the page first.
pub fn may_run(script: &str, page: PipelineId, address: &ServoUrl) -> bool {
    let Some(script) = script.strip_prefix(BY_AGENT) else { return true };
    let site = script.split_once(END).map(|(site, _)| site);
    let is_there = site == Some(&name(address).unwrap_or_default());
    if is_there {
        lock().fence(page, Instant::now());
    }
    is_there
}

fn name(address: &ServoUrl) -> Option<String> {
    site(&address.origin()).map(|site| site.to_string())
}

/// Ends the script that is running in the page of a tab, if an agent ran one there. It may not end by
/// itself.
pub fn stop_script(tab: WebViewId) {
    let process = lock().process_of(tab);
    if let Some(process) = process {
        gate::stop_script(process);
    }
}

/// Announces that someone clicked or typed in a tab.
pub fn acted(tab: WebViewId) {
    lock().act(tab, Instant::now());
}

/// Whether a page may go to this address by itself. If not, the browser hears of it. `is_written` is
/// whether a script wrote the page there, and no website.
pub fn may_leave(page: PipelineId, address: &ServoUrl, is_written: bool) -> bool {
    let mut fences = lock();
    let tab = fences.whole_of(page).map(|whole| whole.tab);
    let may_leave = fences.may_leave(page, address, is_written, Instant::now());
    drop(fences);
    if let Some(tab) = tab.filter(|_| !may_leave) {
        let url = address.clone().into_url();
        news::note_escape(tab, url.clone());
        news::tell(tab, News::Requested { url, blocked: Some(Unwanted::Escape) });
    }
    may_leave
}

/// Whether a page may give a message to a page that isn't in the same tab. It could belong to a new
/// website.
pub fn may_tell(from: PipelineId, to: PipelineId) -> bool {
    lock().may_tell(from, to)
}

/// Whether a request leads to a website where the script of an agent can't send anything.
pub(crate) fn stops(request: &Request) -> bool {
    lock().stops(request)
}

/// Whether a process may ask in the name of this page, or of none. If there is a fence around one of
/// its pages, the network has to know which page asks.
pub(crate) fn may_ask(process: u64, page: Option<PipelineId>) -> bool {
    lock().may_ask(process, page)
}

/// Notes that a page uses the website that a request goes to.
pub(crate) fn uses(request: &Request) {
    if let (Some(page), Some(site)) = (request.pipeline_id, site(&request.current_url().origin())) {
        lock().uses(page, site);
    }
}

impl Fences {
    fn begin(&mut self, start: &Start, process: u64, now: Instant) {
        self.clean_up(now);
        if let Some(around) = start.around {
            let whole = self.places.get(&around).map_or(around, |place| place.whole);
            self.places.insert(start.page, Place { whole, process });
            return;
        }
        // It may arrive only where it could have gone at once, however many addresses are between.
        let way = self.leaving.remove(&start.tab).filter(|_| start.is_led);
        let before = self.wholes.remove(&start.page).and_then(|before| before.way);
        let mut whole = Whole {
            tab: start.tab,
            used: site(&start.address.origin()).into_iter().collect(),
            is_fenced: false,
            ran: None,
            way: way.or(before),
            ended: None,
        };
        for other in self.near(process).into_iter().filter_map(|other| self.wholes.get(&other)) {
            if other.is_fenced && other.tab != start.tab {
                whole.is_fenced = true;
                whole.used.extend(other.used.iter().cloned());
            }
        }
        // The click was for the new tab.
        let clicked = start.opener.and_then(|opener| self.whole_of(opener));
        if let Some(when) = clicked.and_then(|opener| self.acted.get(&opener.tab).copied()) {
            self.acted.insert(start.tab, when);
        }
        self.places.insert(start.page, Place { whole: start.page, process });
        self.wholes.insert(start.page, whole);
    }

    fn end(&mut self, page: PipelineId, now: Instant) {
        if let Some(whole) = self.wholes.get_mut(&page) {
            whole.ended = Some(now);
        } else if !self.whole_of(page).is_some_and(|whole| whole.is_fenced) {
            self.places.remove(&page);
        }
        self.clean_up(now);
    }

    fn clean_up(&mut self, now: Instant) {
        let is_over = |whole: &Whole| {
            whole.ended.is_some_and(|ended| !whole.is_fenced || now - ended > FAREWELL)
        };
        if !self.wholes.values().any(is_over) {
            return;
        }
        self.wholes.retain(|_, whole| !is_over(whole));
        self.places.retain(|_, place| self.wholes.contains_key(&place.whole));
        let is_open = |tab: &WebViewId| self.wholes.values().any(|whole| whole.tab == *tab);
        self.acted.retain(|tab, _| is_open(tab));
        self.leaving.retain(|tab, _| is_open(tab));
    }

    fn fence(&mut self, page: PipelineId, now: Instant) {
        let Some(process) = self.places.get(&page).map(|place| place.process) else { return };
        if let Some(whole) = self.wholes.get_mut(&page) {
            whole.ran = Some(now);
        }
        for page in self.near(process) {
            let Some(whole) = self.wholes.get_mut(&page) else { continue };
            whole.is_fenced = true;
            // A click from before was not meant for what the script does.
            self.acted.remove(&whole.tab);
        }
    }

    /// The process in which an agent last ran a script in this tab.
    fn process_of(&self, tab: WebViewId) -> Option<u64> {
        let open =
            self.wholes.iter().filter(|(_, whole)| whole.tab == tab && whole.ended.is_none());
        let ran = open.filter_map(|(page, whole)| Some((whole.ran?, page)));
        let (_, page) = ran.max_by_key(|(when, _)| *when)?;
        self.places.get(page).map(|place| place.process)
    }

    fn act(&mut self, tab: WebViewId, now: Instant) {
        let is_held = |whole: &Whole| whole.is_fenced || whole.way.is_some();
        if self.wholes.values().any(|whole| whole.tab == tab && is_held(whole)) {
            self.acted.insert(tab, now);
        }
    }

    fn uses(&mut self, page: PipelineId, site: Host) {
        let whole = self.places.get(&page).and_then(|place| self.wholes.get_mut(&place.whole));
        if let Some(whole) = whole.filter(|whole| whole.used.len() < MOST_SITES) {
            whole.used.insert(site);
        }
    }

    /// The open pages that fill a tab in this process. The scripts of one can reach the others.
    fn near(&self, process: u64) -> Vec<PipelineId> {
        let is_open = |page: &PipelineId| {
            self.wholes.get(page).is_some_and(|whole| whole.ended.is_none())
                && self.places.get(page).is_some_and(|place| place.process == process)
        };
        self.wholes.keys().copied().filter(is_open).collect()
    }

    fn whole_of(&self, page: PipelineId) -> Option<&Whole> {
        self.wholes.get(&self.places.get(&page)?.whole)
    }

    fn may_leave(
        &mut self,
        page: PipelineId,
        address: &ServoUrl,
        is_written: bool,
        now: Instant,
    ) -> bool {
        let Some(whole) = self.whole_of(page) else { return true };
        let is_whole = self.wholes.contains_key(&page);
        // The script of the agent could go on in there, where no fence is.
        let is_written = is_written || matches!(address.scheme(), "blob" | "data");
        if is_whole && whole.is_fenced && is_written {
            return false;
        }
        let mut sites = match &whole.way {
            _ if whole.is_fenced => HashSet::new(),
            Some(way) => way.clone(),
            None => return true,
        };
        sites.extend(whole.used.iter().cloned());
        let tab = whole.tab;
        if self.acted.get(&tab).is_some_and(|since| now - *since <= CLICK) {
            self.leaving.remove(&tab);
            return true;
        }
        // An address without a website leads nowhere.
        let may_leave = site(&address.origin()).is_none_or(|site| sites.contains(&site));
        self.leaving.insert(tab, sites);
        may_leave
    }

    fn may_tell(&self, from: PipelineId, to: PipelineId) -> bool {
        let (Some(source), Some(target)) = (self.places.get(&from), self.places.get(&to)) else {
            return true;
        };
        let whole = self.whole_of(from);
        source.whole == target.whole
            || source.process == target.process
            || !whole.is_some_and(|whole| whole.is_fenced)
    }

    fn may_ask(&self, process: u64, page: Option<PipelineId>) -> bool {
        if let Some(place) = page.and_then(|page| self.places.get(&page)) {
            return place.process == process;
        }
        let is_fenced =
            |place: &Place| self.wholes.get(&place.whole).is_some_and(|whole| whole.is_fenced);
        !self.places.values().any(|place| place.process == process && is_fenced(place))
    }

    fn stops(&self, request: &Request) -> bool {
        let address = request.current_url();
        // Anything else never leaves this computer.
        if !matches!(address.scheme(), "http" | "https" | "ws" | "wss") {
            return false;
        }
        let Some(whole) = request.pipeline_id.and_then(|page| self.whole_of(page)) else {
            return false;
        };
        let allowed = match request.destination {
            Destination::Document => whole.way.as_ref(),
            _ => whole.is_fenced.then_some(&whole.used),
        };
        let site = site(&address.origin());
        allowed.is_some_and(|allowed| site.is_none_or(|site| !allowed.contains(&site)))
    }
}

fn lock() -> MutexGuard<'static, Fences> {
    FENCES.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use net_traits::blob_url_store::UrlWithBlobClaim;
    use net_traits::request::RequestBuilder;
    use servo_base::id::{BrowsingContextId, TEST_BROWSING_CONTEXT_INDEX};

    use super::*;
    use crate::test_requests::{allow_names, request, url};

    const SHOP: &str = "https://www.shop.example/cart";
    const PICTURES: &str = "https://pictures.example/shoe.webp";
    const THIEF: &str = "https://thief.example/?secret";

    struct World {
        fences: Fences,
        now: Instant,
    }

    impl World {
        fn new() -> Self {
            allow_names();
            Self { fences: Fences::default(), now: Instant::now() }
        }

        /// Opens a page that fills a tab, in the process with this number.
        fn open(&mut self, tab: WebViewId, address: &str, process: u64) -> PipelineId {
            let page = PipelineId::new();
            self.go_on(page, tab, address, process);
            page
        }

        /// Announces a page that a page asked for, or that moved to another process.
        fn go_on(&mut self, page: PipelineId, tab: WebViewId, address: &str, process: u64) {
            let address = &url(address);
            let start = Start { page, tab, around: None, opener: None, is_led: true, address };
            self.fences.begin(&start, process, self.now);
        }

        fn open_inside(&mut self, around: PipelineId, address: &str, process: u64) -> PipelineId {
            let page = PipelineId::new();
            let tab = self.fences.whole_of(around).unwrap().tab;
            let (around, address) = (Some(around), &url(address));
            let start = Start { page, tab, around, opener: None, is_led: true, address };
            self.fences.begin(&start, process, self.now);
            page
        }

        fn may_load(&self, page: PipelineId, address: &str) -> bool {
            !self.fences.stops(&ask(page, address, Destination::Image).build())
        }

        /// Whether the network may ask for this address of a page that fills the tab.
        fn may_arrive(&self, page: PipelineId, address: &str) -> bool {
            !self.fences.stops(&ask(page, address, Destination::Document).build())
        }

        fn may_leave(&mut self, page: PipelineId, address: &str) -> bool {
            self.fences.may_leave(page, &url(address), false, self.now)
        }

        fn uses(&mut self, page: PipelineId, address: &str) {
            self.fences.uses(page, site(&url(address).origin()).unwrap());
        }
    }

    fn ask(page: PipelineId, address: &str, kind: Destination) -> RequestBuilder {
        request(address, kind, SHOP).pipeline_id(Some(page))
    }

    fn tab() -> WebViewId {
        allow_names();
        let namespace_id = PipelineId::new().namespace_id;
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let mut namespace = namespace_id;
        namespace.0 += 1000 * (1 + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        WebViewId::mock_for_testing(BrowsingContextId {
            namespace_id: namespace,
            index: TEST_BROWSING_CONTEXT_INDEX,
        })
    }

    #[test]
    fn a_script_runs_only_in_a_page_of_its_website() {
        allow_names();
        let page = PipelineId::new();
        let shop = Url::parse(SHOP).unwrap();
        let script = format!("{}alert()", mark(Some(&shop)));
        for (address, runs) in [(SHOP, true), ("https://shop.example/", true), (THIEF, false)] {
            assert_eq!(may_run(&script, page, &url(address)), runs);
        }
        assert!(!may_run(&script, page, &url("about:blank")));
        assert!(may_run(&format!("{}1", mark(None)), page, &url("about:blank")));
        assert!(may_run("alert()", page, &url(THIEF)));
    }

    #[test]
    fn a_page_keeps_to_the_websites_it_used() {
        let mut world = World::new();
        let page = world.open(tab(), SHOP, 1);
        world.uses(page, PICTURES);
        assert!(world.may_load(page, THIEF));
        world.fences.fence(page, world.now);
        for address in [SHOP, "https://api.shop.example/", PICTURES, "wss://shop.example/"] {
            assert!(world.may_load(page, address), "{address}");
        }
        for address in [THIEF, "wss://thief.example/", "http://thief.example/"] {
            assert!(!world.may_load(page, address), "{address}");
        }
        assert!(world.may_load(page, "data:text/plain,hello"));
        assert!(world.may_leave(page, SHOP) && world.may_leave(page, PICTURES));
        assert!(!world.may_leave(page, THIEF));

        let other = world.open(tab(), SHOP, 2);
        assert!(world.may_load(other, THIEF) && world.may_leave(other, THIEF));
    }

    #[test]
    fn an_address_cannot_lead_on_to_a_new_website() {
        let mut world = World::new();
        let page = world.open(tab(), SHOP, 1);
        world.uses(page, PICTURES);
        world.fences.fence(page, world.now);
        let mut asked = ask(page, PICTURES, Destination::Image).build();
        assert!(!world.fences.stops(&asked));
        asked.url_list.push(UrlWithBlobClaim::new(url(THIEF), None));
        assert!(world.fences.stops(&asked));
    }

    #[test]
    fn everything_inside_the_page_has_the_same_fence() {
        let mut world = World::new();
        let page = world.open(tab(), SHOP, 1);
        let frame = world.open_inside(page, PICTURES, 2);
        world.uses(frame, PICTURES);
        world.fences.fence(page, world.now);
        let later = world.open_inside(frame, "about:blank", 1);
        for part in [frame, later] {
            assert!(world.may_load(part, PICTURES) && !world.may_load(part, THIEF));
            assert!(!world.may_leave(part, THIEF));
        }
        // Requests have to say which page they are for, and only a page of the same process counts.
        assert!(world.fences.may_ask(1, Some(page)) && world.fences.may_ask(2, Some(frame)));
        let stranger = world.open(tab(), THIEF, 3);
        for process in [1, 2] {
            for page in [None, Some(stranger), Some(PipelineId::new())] {
                assert!(!world.fences.may_ask(process, page));
            }
        }
        assert!(world.fences.may_ask(3, None) && world.fences.may_ask(3, Some(stranger)));
    }

    #[test]
    fn windows_that_can_reach_each_other_share_the_fence() {
        let mut world = World::new();
        let (first, second) = (tab(), tab());
        let page = world.open(first, SHOP, 1);
        let opener = world.open(second, SHOP, 1);
        world.uses(opener, PICTURES);
        world.fences.fence(page, world.now);
        assert!(!world.may_load(opener, THIEF));
        assert!(world.may_load(opener, PICTURES) && !world.may_load(page, PICTURES));
        // Another page in the same tab comes too late to be reached, unless a window is still there.
        let next = world.open(second, SHOP, 1);
        assert!(!world.may_load(next, THIEF));
        let foreign = world.open(tab(), THIEF, 2);
        assert!(!world.fences.may_tell(page, foreign) && world.fences.may_tell(page, opener));
        assert!(world.fences.may_tell(foreign, page));
    }

    #[test]
    fn a_click_leads_to_a_new_website() {
        let mut world = World::new();
        let tab = tab();
        let page = world.open(tab, SHOP, 1);
        world.fences.act(tab, world.now);
        assert_eq!(world.fences.process_of(tab), None);
        world.fences.fence(page, world.now);
        assert_eq!(world.fences.process_of(tab), Some(1));
        // That click was before the script.
        assert!(!world.may_leave(page, THIEF));
        world.fences.act(tab, world.now);
        assert!(world.may_leave(page, THIEF));
        // Its pictures still can't come from there.
        assert!(!world.may_load(page, THIEF));
        let next = world.open(tab, THIEF, 2);
        assert!(world.may_arrive(next, THIEF) && world.may_load(next, PICTURES));

        world.now += Duration::from_millis(1);
        world.fences.fence(next, world.now);
        assert_eq!(world.fences.process_of(tab), Some(2));
        world.fences.act(tab, world.now);
        world.now += Duration::from_secs(6);
        assert!(!world.may_leave(next, SHOP));
    }

    #[test]
    fn a_page_cannot_write_another_one_without_a_fence() {
        let mut world = World::new();
        let tab = tab();
        let page = world.open(tab, SHOP, 1);
        let frame = world.open_inside(page, SHOP, 1);
        assert!(world.fences.may_leave(page, &url(SHOP), true, world.now));
        world.fences.fence(page, world.now);
        world.fences.act(tab, world.now);
        assert!(world.may_leave(page, SHOP));
        assert!(!world.fences.may_leave(page, &url(SHOP), true, world.now));
        for address in ["data:text/html,hello", "blob:https://www.shop.example/1-2-3"] {
            assert!(!world.may_leave(page, address) && world.may_leave(frame, address));
        }
    }

    #[test]
    fn a_click_that_opens_a_tab_counts_there_too() {
        let mut world = World::new();
        let (first, second) = (tab(), tab());
        let page = world.open(first, SHOP, 1);
        world.fences.fence(page, world.now);
        world.fences.act(first, world.now);
        let empty = PipelineId::new();
        let start = Start {
            page: empty,
            tab: second,
            around: None,
            opener: Some(page),
            is_led: true,
            address: &url("about:blank"),
        };
        world.fences.begin(&start, 1, world.now);
        assert!(!world.may_load(empty, THIEF) && world.may_leave(empty, THIEF));
    }

    #[test]
    fn a_page_that_a_script_opened_comes_from_no_new_website() {
        let mut world = World::new();
        let tab = tab();
        let page = world.open(tab, SHOP, 1);
        world.fences.fence(page, world.now);
        assert!(world.may_leave(page, SHOP));
        let next = world.open(tab, SHOP, 1);
        assert!(world.may_arrive(next, SHOP) && !world.may_arrive(next, THIEF));
        // No script of an agent is in there, so it loads what it wants.
        assert!(world.may_load(next, THIEF));
        // It goes on in another process, and still can't come from there.
        world.go_on(next, tab, SHOP, 2);
        assert!(!world.may_arrive(next, THIEF));
        // Nor can it lead there by itself.
        assert!(!world.may_leave(next, THIEF));
        let after = world.open(tab, SHOP, 2);
        assert!(!world.may_leave(after, THIEF));
        world.fences.act(tab, world.now);
        assert!(world.may_leave(after, THIEF));

        // The person or the agent opens a page themselves.
        world.now += Duration::from_secs(6);
        assert!(!world.may_leave(next, "https://other.example/"));
        let page = PipelineId::new();
        let address = &url(THIEF);
        let start = Start { page, tab, around: None, opener: None, is_led: false, address };
        world.fences.begin(&start, 3, world.now);
        assert!(world.may_arrive(page, PICTURES) && world.may_leave(page, PICTURES));
    }

    #[test]
    fn a_page_that_is_gone_sends_nothing_more() {
        let mut world = World::new();
        let page = world.open(tab(), SHOP, 1);
        let frame = world.open_inside(page, SHOP, 1);
        world.fences.fence(page, world.now);
        world.fences.end(frame, world.now);
        world.fences.end(page, world.now);
        assert!(!world.may_load(page, THIEF) && !world.may_load(frame, THIEF));
        world.now += Duration::from_secs(90);
        world.fences.clean_up(world.now);
        assert!(world.fences.places.is_empty() && world.fences.wholes.is_empty());

        // Without a fence, nothing is left at once.
        let page = world.open(tab(), SHOP, 1);
        world.open_inside(page, SHOP, 1);
        world.fences.end(page, world.now);
        assert!(world.fences.places.is_empty() && world.fences.wholes.is_empty());
    }
}
