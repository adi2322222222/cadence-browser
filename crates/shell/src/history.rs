//! The pages that someone visited.

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hedgewren_core::Url;
use serde::{Deserialize, Serialize};

/// How long the browser remembers a page. Other browsers take about as long.
const LONGEST: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// How many pages it remembers at most.
const MOST: usize = 5000;
/// A page chooses its own title and address, so they could be endless.
const LONGEST_TITLE: usize = 200;
const LONGEST_ADDRESS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub address: Url,
    pub title: String,
    /// In seconds since 1970.
    pub time: u64,
}

impl Visit {
    /// Returns nothing for what isn't a page on the web.
    pub fn new(mut address: Url, title: &str) -> Option<Self> {
        if !matches!(address.scheme(), "http" | "https") || address.as_str().len() > LONGEST_ADDRESS
        {
            return None;
        }
        // An address can have a password in it.
        address.set_password(None).ok()?;
        address.set_username("").ok()?;
        let title = title.trim().chars().take(LONGEST_TITLE).collect();
        Some(Self { address, title, time: now() })
    }
}

/// Every page is in here once, with the time of the last visit. The latest one comes last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History(Vec<Visit>);

impl History {
    /// Reads what [`History::write`] returned. Nothing that is damaged gets this far, so anything
    /// else is from another version.
    pub fn read(bytes: &[u8]) -> Self {
        serde_json::from_slice(bytes).unwrap_or_default()
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("titles, addresses and numbers are text")
    }

    pub fn visits(&self) -> &[Visit] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn add(&mut self, visit: Visit) {
        self.forget(&visit.address);
        self.0.push(visit);
        self.clean(now());
    }

    /// Adds the visits of another history, which can be from the same time.
    pub fn merge(&mut self, other: Self) {
        self.0.extend(other.0);
        self.0.sort_by_key(|visit| visit.time);
        let mut known = HashSet::new();
        // Only the latest visit of each page stays.
        let mut visits: Vec<_> =
            self.0.drain(..).rev().filter(|visit| known.insert(visit.address.clone())).collect();
        visits.reverse();
        self.0 = visits;
        self.clean(now());
    }

    pub fn forget(&mut self, address: &Url) {
        self.0.retain(|visit| visit.address != *address);
    }

    fn clean(&mut self, now: u64) {
        self.0.retain(|visit| now.saturating_sub(visit.time) < LONGEST.as_secs());
        self.0.drain(..self.0.len().saturating_sub(MOST));
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(number: usize, title: &str, time: u64) -> Visit {
        let address = Url::parse(&format!("https://site{number}.example/")).unwrap();
        Visit { time, ..Visit::new(address, title).unwrap() }
    }

    fn titles(history: &History) -> Vec<&str> {
        history.visits().iter().map(|visit| visit.title.as_str()).collect()
    }

    #[test]
    fn a_page_is_there_once() {
        let mut history = History::default();
        for (number, title) in [(1, "one"), (2, "two"), (1, "one again")] {
            history.add(visit(number, title, now()));
        }
        assert_eq!(titles(&history), ["two", "one again"]);
        assert_eq!(History::read(&history.write()), history);
        assert_eq!(History::read(b"something else"), History::default());
        history.forget(&visit(2, "", 0).address);
        assert_eq!(titles(&history), ["one again"]);
    }

    #[test]
    fn two_histories_become_one() {
        let now = now();
        let mut first = History(vec![visit(1, "old", now - 9), visit(2, "two", now - 5)]);
        let second = History(vec![visit(3, "three", now - 7), visit(1, "new", now - 3)]);
        first.merge(second.clone());
        assert_eq!(titles(&first), ["three", "two", "new"]);
        let before = first.clone();
        first.merge(second);
        assert_eq!(first, before);
    }

    #[test]
    fn old_visits_go() {
        let (now, day) = (now(), 24 * 60 * 60);
        let mut history = History(vec![visit(0, "old", now - 91 * day)]);
        history.merge(History(vec![visit(1, "new", now - 89 * day)]));
        assert_eq!(titles(&history), ["new"]);
        history.merge(History((0..MOST + 5).map(|number| visit(number, "", now)).collect()));
        assert_eq!(history.visits().len(), MOST);
    }

    #[test]
    fn only_pages_on_the_web_count() {
        let new = |address: &str| Visit::new(Url::parse(address).unwrap(), " Title ");
        let visit = new("https://me:secret@example.com/a?b#c").unwrap();
        assert_eq!(visit.address.as_str(), "https://example.com/a?b#c");
        assert_eq!(visit.title, "Title");
        for address in ["about:blank", "data:text/html,hello", "file:///C:/secret.txt"] {
            assert_eq!(new(address), None);
        }
        assert_eq!(new(&format!("https://example.com/{}", "a".repeat(LONGEST_ADDRESS))), None);
    }
}
