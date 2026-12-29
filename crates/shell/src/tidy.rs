//! When the browser gives memory back that closed tabs needed, and when it forgets the files of the
//! websites that they showed.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use hedgewren_engine::SiteName;

/// How long after a tab closed. Someone who closes ten in a row causes this only once.
const PAUSE: Duration = Duration::from_secs(3);
/// How long it may take at most, if one tab after the other closes.
const LONGEST_PAUSE: Duration = Duration::from_secs(10);
/// How long the page in front has to draw itself again, before what it no longer needs can go.
const DRAWING: Duration = Duration::from_millis(500);
/// How long after a page has loaded. The browser is done with the files that the page consists of,
/// and with what it needed to read them.
const LOADED: Duration = Duration::from_secs(5);
/// How long the files of a website stay after its last tab. A tab that someone opens again in this
/// time is as fast as before.
const FILES_STAY: Duration = Duration::from_secs(10 * 60);

/// What to do now.
#[derive(Debug, Default, PartialEq)]
pub struct Due {
    /// The files of all websites except these go.
    pub files: Option<HashSet<SiteName>>,
    /// The engine gives its picture sheets back.
    pub sheets: bool,
    /// The system gets back what is free.
    pub memory: bool,
}

#[derive(Default)]
pub struct Tidy {
    /// When the first and the last tab closed that nobody tidied up after.
    closed: Option<(Instant, Instant)>,
    /// When the system can get back what is free.
    free: Option<Instant>,
    /// The websites that are in a tab, and since when no tab shows the others.
    sites: HashMap<SiteName, Option<Instant>>,
}

impl Tidy {
    /// Notes that a page is gone.
    pub fn page_ended(&mut self, now: Instant) {
        let first = self.closed.map_or(now, |(first, _)| first);
        self.closed = Some((first, now));
    }

    /// Notes that a page has loaded.
    pub fn page_loaded(&mut self, now: Instant) {
        self.free.get_or_insert(now + LOADED);
    }

    /// Notes which websites are in a tab now.
    pub fn look_at(&mut self, open: impl IntoIterator<Item = SiteName>, now: Instant) {
        let open: HashSet<_> = open.into_iter().collect();
        for (site, left) in &mut self.sites {
            if !open.contains(site) {
                left.get_or_insert(now);
            }
        }
        self.sites.extend(open.into_iter().map(|site| (site, None)));
    }

    /// When there is something to do the next time.
    pub fn next(&self) -> Option<Instant> {
        let sheets = self.closed.map(|(first, last)| (last + PAUSE).min(first + LONGEST_PAUSE));
        let files = self.sites.values().flatten().min().map(|left| *left + FILES_STAY);
        sheets.into_iter().chain(self.free).chain(files).min()
    }

    /// Returns what is due.
    pub fn begin(&mut self, now: Instant) -> Due {
        let before = self.sites.len();
        self.sites.retain(|_, left| left.is_none_or(|left| now < left + FILES_STAY));
        let files = (self.sites.len() < before).then(|| self.sites.keys().cloned().collect());

        let is_due =
            |(first, last): (Instant, Instant)| now >= (last + PAUSE).min(first + LONGEST_PAUSE);
        let sheets = self.closed.take_if(|closed| is_due(*closed)).is_some();
        let memory = self.free.take_if(|free| now >= *free).is_some();
        if sheets {
            self.free = Some(now + DRAWING);
        } else if files.is_some() && !memory {
            self.free.get_or_insert(now);
        }
        Due { files, sheets, memory }
    }
}

#[cfg(test)]
mod tests {
    use hedgewren_core::Url;
    use hedgewren_engine::site_name;

    use super::*;

    fn sites(names: &[&str]) -> HashSet<SiteName> {
        let url = |name| Url::parse(&format!("https://www.{name}/page")).unwrap();
        names.iter().map(|name| site_name(&url(name)).unwrap()).collect()
    }

    #[test]
    fn many_closed_tabs_are_tidied_up_once() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut tidy = Tidy::default();
        assert_eq!(tidy.next(), None);
        tidy.page_ended(start);
        assert_eq!(tidy.next(), Some(after(3)));
        tidy.page_ended(after(2));
        assert_eq!(tidy.next(), Some(after(5)));
        // Someone who never stops closing tabs still gets the memory back.
        for second in 3..10 {
            tidy.page_ended(after(second));
        }
        assert_eq!(tidy.next(), Some(after(10)));
        assert_eq!(tidy.begin(after(10)), Due { sheets: true, ..Due::default() });
        // First the page in front draws itself again.
        assert_eq!(tidy.next(), Some(after(10) + DRAWING));
        assert_eq!(tidy.begin(after(11)), Due { memory: true, ..Due::default() });
        assert_eq!(tidy.next(), None);
    }

    #[test]
    fn many_loaded_pages_are_tidied_up_once() {
        let start = Instant::now();
        let mut tidy = Tidy::default();
        tidy.page_loaded(start);
        tidy.page_loaded(start + Duration::from_secs(4));
        assert_eq!(tidy.next(), Some(start + LOADED));
        assert_eq!(tidy.begin(start + LOADED), Due { memory: true, ..Due::default() });
        assert_eq!(tidy.next(), None);
    }

    #[test]
    fn files_go_ten_minutes_after_the_last_tab() {
        let start = Instant::now();
        let after = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let mut tidy = Tidy::default();
        tidy.look_at(sites(&["one.example", "two.example"]), start);
        assert_eq!(tidy.next(), None);
        tidy.look_at(sites(&["two.example"]), after(1));
        // Another look doesn't start the time again.
        tidy.look_at(sites(&["two.example"]), after(5));
        assert_eq!(tidy.next(), Some(after(11)));
        // Tidying up after a tab leaves the files where they are.
        tidy.page_ended(after(5));
        assert_eq!(tidy.begin(after(6)), Due { sheets: true, ..Due::default() });
        assert_eq!(tidy.begin(after(7)), Due { memory: true, ..Due::default() });
        assert_eq!(tidy.next(), Some(after(11)));
        let files = Some(sites(&["two.example"]));
        assert_eq!(tidy.begin(after(11)), Due { files, ..Due::default() });
        // Their memory is free right away.
        assert_eq!(tidy.next(), Some(after(11)));
        assert_eq!(tidy.begin(after(11)), Due { memory: true, ..Due::default() });
        assert_eq!(tidy.next(), None);
    }

    #[test]
    fn files_stay_if_the_website_comes_back() {
        let start = Instant::now();
        let after = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let mut tidy = Tidy::default();
        tidy.look_at(sites(&["one.example"]), start);
        tidy.look_at([], after(1));
        tidy.look_at(sites(&["one.example"]), after(9));
        assert_eq!(tidy.next(), None);
        tidy.look_at([], after(20));
        assert_eq!(tidy.next(), Some(after(30)));
        assert_eq!(tidy.begin(after(30)).files, Some(HashSet::new()));
    }
}
