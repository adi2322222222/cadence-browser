//! When the browser gives memory back that closed tabs needed, and when it forgets the files of the
//! websites that they showed.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use hedgewren_engine::SiteName;

/// How long after a tab closed. Someone who closes ten in a row causes this only once.
const PAUSE: Duration = Duration::from_secs(3);
/// How long it may take at most, if one tab after the other closes.
const LONGEST_PAUSE: Duration = Duration::from_secs(10);
/// How long the files of a website stay after its last tab. A tab that someone opens again in this
/// time is as fast as before.
const FILES_STAY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct Tidy {
    /// When the first and the last tab closed that nobody tidied up after.
    closed: Option<(Instant, Instant)>,
    /// The websites that are in a tab, and since when no tab shows the others.
    sites: HashMap<SiteName, Option<Instant>>,
}

impl Tidy {
    /// Notes that a page is gone.
    pub fn page_ended(&mut self, now: Instant) {
        let first = self.closed.map_or(now, |(first, _)| first);
        self.closed = Some((first, now));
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
        let memory = self.closed.map(|(first, last)| (last + PAUSE).min(first + LONGEST_PAUSE));
        let files = self.sites.values().flatten().min().map(|left| *left + FILES_STAY);
        memory.into_iter().chain(files).min()
    }

    /// Call this once [`Tidy::next`] has come, and then give the memory back. If it is time to
    /// forget files, this returns the websites whose files stay.
    pub fn begin(&mut self, now: Instant) -> Option<HashSet<SiteName>> {
        self.closed = None;
        let before = self.sites.len();
        self.sites.retain(|_, left| left.is_none_or(|left| now < left + FILES_STAY));
        (self.sites.len() < before).then(|| self.sites.keys().cloned().collect())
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
        assert_eq!(tidy.begin(after(10)), None);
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
        assert_eq!(tidy.begin(after(6)), None);
        assert_eq!(tidy.next(), Some(after(11)));
        assert_eq!(tidy.begin(after(11)), Some(sites(&["two.example"])));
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
        assert_eq!(tidy.begin(after(30)), Some(HashSet::new()));
    }
}
