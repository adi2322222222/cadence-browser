//! What the browser remembers about one tab.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use hedgewren_agent::TabId;
use hedgewren_core::{Position, Unwanted, Url, site};
use hedgewren_engine::{Control, Download, Failure, Page};

use crate::companies::company;
use crate::guest::Held;
use crate::history::Visit;
use crate::icon::Icon;
use crate::left::LeftTab;
use crate::tally::Tally;

/// How many of the latest requests the row of ticks can show.
const REMEMBERED: usize = 2000;
/// How many addresses of one page the browser remembers. Some pages ask for a new one every
/// second for as long as they are open. After this many, a repeated request counts again.
const MOST_ADDRESSES: usize = 5000;
/// For how many pages in a tab that someone can go back to the browser remembers the requests.
const MOST_EARLIER: usize = 20;
/// How many files a tab may offer at the same time. Without a limit, a page could fill the
/// window with questions and the disk with files.
const MOST_OFFERS: usize = 5;
/// How long a page may still change its title in the history. Some use theirs as a clock.
const TITLE_TIME: Duration = Duration::from_secs(10);

/// Every address that was asked for, in order.
#[derive(Default)]
pub struct RequestLog {
    /// Whether each of the latest requests was blocked.
    latest: Vec<bool>,
    pub total: usize,
    pub blocked: usize,
    /// How many were blocked for each reason, in the order of [`Unwanted::ALL`].
    reasons: [usize; Unwanted::ALL.len()],
}

impl RequestLog {
    pub fn add(&mut self, blocked: Option<Unwanted>) {
        if self.latest.len() == REMEMBERED {
            self.latest.remove(0);
        }
        self.latest.push(blocked.is_some());
        self.total += 1;
        if let Some(why) = blocked {
            self.count(why);
        }
    }

    pub fn count(&mut self, why: Unwanted) {
        self.blocked += 1;
        self.reasons[why as usize] += 1;
    }

    /// Why something was blocked, and how often. Reasons that didn't come up are left out.
    pub fn reasons(&self) -> impl Iterator<Item = (Unwanted, usize)> {
        Unwanted::ALL.into_iter().zip(self.reasons).filter(|(_, count)| *count > 0)
    }

    /// Counts the request after which there were `total` as blocked after all.
    fn block(&mut self, total: usize, why: Unwanted) {
        self.count(why);
        let place = (self.latest.len() + total).checked_sub(self.total + 1);
        if let Some(place) = place {
            self.latest[place] = true;
        }
    }

    pub fn latest(&self) -> &[bool] {
        &self.latest
    }
}

/// What a request means for the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    New,
    /// It counted as sent, but then the browser looked up the name and found that it leads home.
    BlockedLater,
    Again,
}

/// The requests of one page.
#[derive(Default)]
struct PageLog {
    log: RequestLog,
    /// How many requests there were after the first one for an address, and whether it was blocked.
    seen: HashMap<Url, (usize, bool)>,
    /// The addresses that were asked for as the page itself and not as a part of it. There are
    /// several if one led to the next.
    pages: Vec<Url>,
    /// The well-known companies that something was blocked of.
    kept_out: Vec<&'static str>,
}

impl PageLog {
    /// Whether this company isn't on the list yet, and the page isn't its own.
    fn keeps_out(&self, name: &str) -> bool {
        !self.kept_out.contains(&name)
            && self.pages.last().and_then(company).is_none_or(|own| own != name)
    }

    /// The other websites that heard about this page, in the order of the alphabet.
    fn others(&self) -> Vec<&str> {
        let own = self.pages.last().and_then(site);
        let sent = self.seen.iter().filter(|(url, (_, blocked))| {
            !blocked
                && matches!(url.scheme(), "http" | "https" | "ws" | "wss")
                && !self.pages.contains(url)
        });
        let sites: BTreeSet<_> =
            sent.filter_map(|(url, _)| site(url)).filter(|site| Some(*site) != own).collect();
        sites.into_iter().collect()
    }

    fn is_for(&self, address: Option<&Url>) -> bool {
        // The part behind the `#` never goes to a site.
        let sent = |url: &Url| url[..Position::AfterQuery].to_owned();
        address.map(sent).is_some_and(|address| self.pages.iter().any(|url| sent(url) == address))
    }
}

/// The requests of the page in a tab, and of the pages someone can go back to.
#[derive(Default)]
struct PageLogs {
    current: PageLog,
    /// The address of the page that `current` belongs to.
    address: Option<Url>,
    /// Whether the page is still on its way, so its address is not known yet.
    is_new: bool,
    /// The page that was left last comes last.
    earlier: Vec<(Url, PageLog)>,
}

impl PageLogs {
    /// Counts a request, unless the page asked for the same address before. Servo looks for
    /// addresses while a page is still arriving and often asks again later. What was blocked also
    /// goes into `tally`.
    fn add(
        &mut self,
        url: Url,
        blocked: Option<Unwanted>,
        is_page: bool,
        tally: &mut Tally,
    ) -> Counted {
        if is_page {
            self.current.pages.push(url.clone());
        }
        let company = blocked.and_then(|_| company(&url));
        let PageLog { log, seen, .. } = &mut self.current;
        let has_room = seen.len() < MOST_ADDRESSES;
        let counted = match seen.entry(url) {
            Entry::Vacant(entry) => {
                log.add(blocked);
                if has_room {
                    entry.insert((log.total, blocked.is_some()));
                }
                Counted::New
            }
            Entry::Occupied(mut entry) => {
                let (total, was_blocked) = entry.get_mut();
                let Some(why) = blocked.filter(|_| !*was_blocked) else {
                    return Counted::Again;
                };
                *was_blocked = true;
                log.block(*total, why);
                Counted::BlockedLater
            }
        };
        if let Some(why) = blocked {
            tally.count(why);
            if self.current.log.blocked == 1 {
                tally.count_page();
            }
            if let Some(company) = company.filter(|company| self.current.keeps_out(company)) {
                self.current.kept_out.push(company);
                tally.count_company(company);
            }
        }
        counted
    }

    fn keep(&mut self, address: Url, log: PageLog) {
        self.take(&address);
        if self.earlier.len() == MOST_EARLIER {
            self.earlier.remove(0);
        }
        self.earlier.push((address, log));
    }

    /// The requests of an earlier page, which is not an earlier one any more.
    fn take(&mut self, address: &Url) -> Option<PageLog> {
        let index = self.earlier.iter().position(|(other, _)| other == address)?;
        Some(self.earlier.remove(index).1)
    }

    /// A new page is on its way.
    fn leave(&mut self) {
        let left = std::mem::take(&mut self.current);
        if let Some(address) = self.address.clone().filter(|_| !self.is_new) {
            self.keep(address, left);
        }
        self.is_new = true;
    }

    /// The new page turned out to be a file, so the one before stays.
    fn stay(&mut self) {
        let before = self.address.clone().and_then(|address| self.take(&address));
        if self.is_new
            && let Some(before) = before
        {
            self.current = before;
            self.is_new = false;
        }
    }

    /// The address of the page changed. Going back or forward brings the old page back without
    /// asking for it again, so its requests have to come back too.
    fn move_to(&mut self, address: Option<Url>) {
        if self.address == address {
            return;
        }
        let before = std::mem::replace(&mut self.address, address);
        // An address without a log means that the same page only changed its own address.
        let earlier = self.address.clone().and_then(|address| self.take(&address));
        if std::mem::take(&mut self.is_new) {
            // Someone can also go back while another page is on its way. Then nobody asked for the
            // address that the tab shows now, and the other page never came.
            if let Some(earlier) = earlier
                && !self.current.is_for(self.address.as_ref())
            {
                self.current = earlier;
            }
        } else if let (Some(earlier), Some(before)) = (earlier, before) {
            let left = std::mem::replace(&mut self.current, earlier);
            self.keep(before, left);
        }
    }
}

/// A tab without a page shows the start page.
#[derive(Default)]
pub struct Tab {
    pub page: Option<Page>,
    /// The page that comes once someone goes to the tab. Until then, it takes no memory.
    asleep: Option<Box<LeftTab>>,
    logs: PageLogs,
    pub crashed: bool,
    /// The icon that the page in the tab has now.
    pub icon: Option<Icon>,
    /// The bookmark that this tab belongs to, because it opened the tab or someone made it from
    /// the page there. The tab leaves it when the person types another address.
    pub opened_by: Option<Url>,
    /// The addresses in this tab that couldn't be loaded the last time.
    failures: HashMap<Url, Failure>,
    /// Files that websites sent and that the person hasn't decided about yet.
    pub offers: Vec<Download>,
    /// Menus and messages that the page is showing. The last one is on top.
    pub controls: Vec<Control>,
    /// Pages that the page opened and that have no tab yet.
    pub opened: Vec<Page>,
    /// Whether the page closed itself.
    pub closes: bool,
    /// What an agent has to know about this tab, if it uses it.
    pub agent: Option<Held>,
    /// Whether the page goes on although another tab is in front.
    pub goes_on_behind: bool,
    /// The address someone just asked for, and the one the page was at when they did.
    asked_for: Option<(Url, Option<Url>)>,
    /// The page that the history knows about, its title, and since when it is there.
    visited: Option<(Url, String, Instant)>,
    /// Since when nobody looks at the tab, or since when it had something to do.
    unseen: Option<Instant>,
    /// Whether the page slept, so that it comes back without being a new visit.
    slept: bool,
}

impl Tab {
    pub fn with_page(page: Page) -> Self {
        Self { page: Some(page), ..Self::default() }
    }

    /// A tab that loads its page only when someone goes there.
    pub fn asleep(tab: LeftTab) -> Self {
        Self { opened_by: tab.opened_by.clone(), asleep: Some(Box::new(tab)), ..Self::default() }
    }

    /// Returns the page to open now that someone sees the tab, if it isn't open yet.
    pub fn wake(&mut self) -> Option<LeftTab> {
        self.asleep.take().map(|tab| *tab)
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep.is_some() || self.page.as_ref().is_some_and(Page::sleeps)
    }

    /// Lets the page sleep if nobody has looked at it for a while. Returns when to look again.
    pub fn rest(&mut self, is_front: bool, after: Duration, now: Instant) -> Option<Instant> {
        let is_busy = self.agent.is_some()
            || !self.shows_page()
            || !self.controls.is_empty()
            || !self.offers.is_empty();
        let page = self.page.as_ref().filter(|page| !is_front && !page.sleeps());
        let Some(page) = page else {
            self.unseen = None;
            return None;
        };
        let since = self.unseen.get_or_insert(now);
        if now >= *since + after {
            // If something in the page is against it, this is the next time to try.
            *since = now;
            if !is_busy {
                page.fall_asleep();
            }
        }
        Some(*since + after)
    }

    /// Whether the tab is muted, if it has a sign for its sound. It has one while it sounds, and for
    /// as long as it is muted.
    pub fn sound(&self) -> Option<bool> {
        let page = self.page.as_ref()?;
        let is_muted = page.is_muted();
        (is_muted || page.is_sounding()).then_some(is_muted)
    }

    pub fn fell_asleep(&mut self) {
        self.slept = true;
    }

    /// Whether there is nothing in the tab, so that it shows the start page.
    pub fn is_start(&self) -> bool {
        self.page.is_none() && self.asleep.is_none()
    }

    /// The name that the agent in this tab has for it, if there is one.
    pub fn held_as(&self) -> Option<TabId> {
        self.agent.as_ref().map(|held| held.id)
    }

    /// Whether the page draws in a place of its own, so that it can go on behind the one in front.
    pub fn draws_alone(&self) -> bool {
        self.page.as_ref().is_some_and(Page::has_own_surface)
    }

    /// Takes the tab away from the agent. From then on, it is one like all others.
    pub fn take_back(&mut self) {
        if self.agent.take().is_some()
            && let Some(page) = &self.page
        {
            page.close_home(false);
            page.keep_logs(false);
            if page.is_running_script() {
                page.stop_script();
            }
        }
    }

    /// Remembers what someone asked for, because the page only changes its address once the
    /// site answers.
    pub fn ask_for(&mut self, url: Url) {
        self.asked_for = Some((url, self.page_address()));
        self.opened_by = None;
        self.crashed = false;
    }

    /// Whether the tab shows a page of one of these sites, or is on its way there. Pages without
    /// a site, such as an empty one that a website opened, may belong to any of them.
    pub fn may_be_of(&self, sites: &[String]) -> bool {
        let is_of = |address: Option<Url>| {
            let site = address.as_ref().and_then(site);
            site.is_none_or(|site| sites.iter().any(|other| other == site))
        };
        self.page.is_some()
            && !sites.is_empty()
            && (is_of(self.address()) || is_of(self.page_address()))
    }

    /// Loads the page again, or starts again if it is still on its way.
    pub fn load_again(&mut self) {
        self.crashed = false;
        // A page that sleeps loads again anyway.
        let Some(page) = self.page.as_ref().filter(|page| !page.sleeps()) else { return };
        match &self.asked_for {
            Some((url, _)) => page.load(url.clone()),
            None => page.reload(),
        }
    }

    pub fn arrived(&mut self) {
        self.asked_for = None;
        self.logs.is_new = false;
        // Loading a page again is another visit, but not if it only slept.
        if !std::mem::take(&mut self.slept) {
            self.visited = None;
        }
    }

    /// Returns the page in the tab, if there is something about it that the history doesn't know.
    pub fn new_visit(&mut self) -> Option<Visit> {
        if !self.shows_page() {
            return None;
        }
        let address = self.page_address()?;
        // Until the new page is there, the title is still the one of the page before.
        let is_loading = self.is_loading();
        let title = self.page.as_ref().filter(|_| !is_loading).and_then(Page::title);
        let title = title.unwrap_or_default();
        let since = match &self.visited {
            Some((known, old_title, since)) if *known == address => {
                if is_loading || *old_title == title || since.elapsed() > TITLE_TIME {
                    return None;
                }
                *since
            }
            _ => Instant::now(),
        };
        self.visited = Some((address.clone(), title.clone(), since));
        Visit::new(address, &title)
    }

    pub fn leave(&mut self, address: &Url) {
        self.logs.leave();
        self.failures.remove(address);
    }

    /// A file came in place of the page that the tab was on its way to.
    pub fn stay(&mut self) {
        self.logs.stay();
        self.asked_for = None;
    }

    pub fn failed(&mut self, address: Url, why: Failure) {
        self.failures.insert(address, why);
    }

    /// Why there is nothing to see at the address of this tab.
    pub fn failure(&self) -> Option<Failure> {
        self.failures.get(&self.page_address()?).copied()
    }

    /// Whether the page is in the tab for everyone to see and use.
    pub fn shows_page(&self) -> bool {
        self.page.is_some() && !self.crashed && self.failure().is_none()
    }

    /// The icon, unless the browser shows a message in place of the page.
    pub fn icon(&self) -> Option<&Icon> {
        if let Some(tab) = &self.asleep {
            return tab.icon.as_ref();
        }
        self.icon.as_ref().filter(|_| self.shows_page())
    }

    /// Keeps a file that the website sent until the person decides about it.
    pub fn offer(&mut self, download: Download) {
        // Someone who clicks twice wants the file once.
        self.offers.retain(|offer| offer.address != download.address);
        if self.offers.len() < MOST_OFFERS {
            self.offers.push(download);
        }
    }

    /// Whether the tab is still waiting for its first page.
    pub fn is_empty(&self) -> bool {
        self.page_address().is_none()
    }

    pub fn page_changed(&mut self) {
        self.logs.move_to(self.page_address());
    }

    /// Counts a request, unless this page asked for the same address before.
    pub fn add_request(
        &mut self,
        url: Url,
        blocked: Option<Unwanted>,
        is_page: bool,
        tally: &mut Tally,
    ) -> Counted {
        self.logs.add(url, blocked, is_page, tally)
    }

    /// The well-known companies that something was blocked of on the page that is open now.
    pub fn kept_out(&self) -> &[&'static str] {
        &self.logs.current.kept_out
    }

    /// The other websites that heard about the page that is open now.
    pub fn others(&self) -> Vec<&str> {
        self.logs.current.others()
    }

    /// The requests of the page that is open now.
    pub fn requests(&self) -> &RequestLog {
        &self.logs.current.log
    }

    pub fn address(&self) -> Option<Url> {
        if let Some(tab) = &self.asleep {
            return Some(tab.address.clone());
        }
        let current = self.page_address();
        match &self.asked_for {
            // Once the page moves, its own address counts, or it could pretend to be another.
            Some((url, before)) if *before == current => Some(url.clone()),
            _ => current,
        }
    }

    /// Where the page is that the tab shows now, even if it is on its way to another.
    pub fn page_address(&self) -> Option<Url> {
        self.page.as_ref()?.address().filter(|url| url.as_str() != "about:blank")
    }

    pub fn label(&self) -> String {
        if let Some(tab) = &self.asleep {
            return tab.title.clone();
        }
        if self.page.is_none() {
            return "Start page".to_owned();
        }
        // Servo's own error page has a title too.
        if self.failure().is_none()
            && let Some(title) = self.page.as_ref().and_then(Page::title)
        {
            return title;
        }
        let address = self.address();
        let site = address.as_ref().and_then(|url| site(url));
        site.map_or_else(|| "Untitled".to_owned(), str::to_owned)
    }

    pub fn is_loading(&self) -> bool {
        !self.crashed && self.page.as_ref().is_some_and(Page::is_loading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AD: Option<Unwanted> = Some(Unwanted::Ad);

    fn visit(logs: &mut PageLogs, address: &str, requests: usize) {
        logs.leave();
        logs.add(Url::parse(address).unwrap(), None, true, &mut Tally::default());
        for number in 0..requests {
            let url = Url::parse(&format!("https://ads.example/{number}")).unwrap();
            assert_eq!(logs.add(url.clone(), AD, false, &mut Tally::default()), Counted::New);
            assert_eq!(logs.add(url, AD, false, &mut Tally::default()), Counted::Again);
        }
        move_to(logs, address);
    }

    fn move_to(logs: &mut PageLogs, address: &str) {
        logs.move_to(Some(Url::parse(address).unwrap()));
    }

    #[test]
    fn a_request_can_be_blocked_after_it_counted_as_sent() {
        let mut logs = PageLogs::default();
        let mut add = |number: usize, blocked| {
            let url = Url::parse(&format!("https://nas.example/{number}")).unwrap();
            (logs.add(url, blocked, false, &mut Tally::default()), logs.current.log.blocked)
        };
        for number in 0..=REMEMBERED {
            assert_eq!(add(number, None), (Counted::New, 0));
        }
        // The first one has no tick any more.
        assert_eq!(add(0, AD), (Counted::BlockedLater, 1));
        assert_eq!(add(1, AD), (Counted::BlockedLater, 2));
        assert_eq!(add(REMEMBERED, Some(Unwanted::AtHome)), (Counted::BlockedLater, 3));
        assert_eq!(add(1, AD), (Counted::Again, 3));
        assert_eq!(add(1, None), (Counted::Again, 3));
        let latest = logs.current.log.latest();
        assert!(latest[0] && latest[REMEMBERED - 1]);
        assert_eq!(latest.iter().filter(|&&blocked| blocked).count(), 2);
        let reasons: Vec<_> = logs.current.log.reasons().collect();
        assert_eq!(reasons, [(Unwanted::Ad, 2), (Unwanted::AtHome, 1)]);
    }

    #[test]
    fn going_back_brings_back_the_requests_of_that_page() {
        let mut logs = PageLogs::default();
        visit(&mut logs, "https://a.example/", 3);
        visit(&mut logs, "https://b.example/", 1);
        assert_eq!(logs.current.log.blocked, 1);
        move_to(&mut logs, "https://a.example/");
        assert_eq!(logs.current.log.blocked, 3);
        move_to(&mut logs, "https://b.example/");
        assert_eq!(logs.current.log.blocked, 1);
    }

    #[test]
    fn going_back_from_a_page_that_never_came_brings_back_the_requests() {
        let mut logs = PageLogs::default();
        visit(&mut logs, "https://a.example/", 3);
        visit(&mut logs, "https://b.example/", 1);
        logs.leave();
        logs.add(Url::parse("https://slow.example/").unwrap(), AD, true, &mut Tally::default());
        // It can also show the page before in a frame.
        logs.add(Url::parse("https://a.example/").unwrap(), None, false, &mut Tally::default());
        move_to(&mut logs, "https://a.example/");
        assert_eq!(logs.current.log.blocked, 3);
        move_to(&mut logs, "https://b.example/");
        assert_eq!(logs.current.log.blocked, 1);
    }

    #[test]
    fn a_page_that_changes_its_own_address_keeps_its_requests() {
        let mut logs = PageLogs::default();
        visit(&mut logs, "https://a.example/", 3);
        move_to(&mut logs, "https://a.example/#part");
        assert_eq!(logs.current.log.blocked, 3);
        move_to(&mut logs, "https://a.example/");
        assert_eq!(logs.current.log.blocked, 3);
    }

    #[test]
    fn a_file_leaves_the_requests_of_the_page_alone() {
        let mut logs = PageLogs::default();
        visit(&mut logs, "https://a.example/", 3);
        logs.leave();
        logs.stay();
        assert_eq!(logs.current.log.blocked, 3);
        visit(&mut logs, "https://b.example/", 1);
        move_to(&mut logs, "https://a.example/");
        assert_eq!(logs.current.log.blocked, 3);
        // In a new tab there is no page to stay on.
        let mut logs = PageLogs::default();
        logs.leave();
        logs.stay();
        visit(&mut logs, "https://a.example/", 2);
        assert_eq!(logs.current.log.blocked, 2);
    }

    #[test]
    fn a_tab_that_stays_open_for_days_does_not_fill_the_memory() {
        let mut logs = PageLogs::default();
        for page in 0..MOST_EARLIER + 5 {
            visit(&mut logs, &format!("https://a.example/{page}"), 1);
        }
        assert_eq!(logs.earlier.len(), MOST_EARLIER);
        visit(&mut logs, "https://chat.example/", MOST_ADDRESSES - 1);
        let url = Url::parse("https://chat.example/one-more").unwrap();
        assert_eq!(logs.add(url, AD, false, &mut Tally::default()), Counted::New);
        assert_eq!(logs.current.log.total, MOST_ADDRESSES + 1);
        assert_eq!(logs.current.seen.len(), MOST_ADDRESSES);
    }

    #[test]
    fn visiting_a_page_again_starts_a_new_count() {
        let mut logs = PageLogs::default();
        visit(&mut logs, "https://a.example/", 3);
        visit(&mut logs, "https://b.example/", 1);
        visit(&mut logs, "https://a.example/", 2);
        assert_eq!(logs.current.log.blocked, 2);
    }
}
