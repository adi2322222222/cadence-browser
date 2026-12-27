//! The websites that someone uses often. Their scripts may run faster without a question.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// On how many days someone has to use a website. A page can open others and load itself again as
/// often as it likes, but it can't make a person come back on another day and click.
pub const DAYS: usize = 3;
/// After how many days the browser forgets one. The history takes as long.
const LONGEST: u64 = 90;
/// How many websites there are at most.
const MOST: usize = 1000;

/// The latest days on which someone used a website, counted since 1970.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Familiar(BTreeMap<String, BTreeSet<u64>>);

impl Familiar {
    /// Reads what [`Familiar::write`] returned. Anything else is from another version.
    pub fn read(bytes: &[u8]) -> Self {
        serde_json::from_slice(bytes).unwrap_or_default()
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("names and numbers are text")
    }

    /// Counts today for this website. Returns whether that is new.
    pub fn add(&mut self, site: &str) -> bool {
        self.add_day(site, today())
    }

    fn add_day(&mut self, site: &str, day: u64) -> bool {
        if self.0.get(site).is_some_and(|days| days.contains(&day)) {
            return false;
        }
        self.0.entry(site.to_owned()).or_default().insert(day);
        self.clean(day);
        true
    }

    /// Adds the days of another list, which can be from the same time.
    pub fn merge(&mut self, other: Self) {
        for (site, days) in other.0 {
            self.0.entry(site).or_default().extend(days);
        }
        self.clean(today());
    }

    /// Whether someone used the website at all.
    pub fn knows(&self, site: &str) -> bool {
        self.0.contains_key(site)
    }

    pub fn forget(&mut self, site: &str) {
        self.0.remove(site);
    }

    /// The websites that someone used on enough days.
    pub fn sites(&self) -> Vec<String> {
        let often = self.0.iter().filter(|(_, days)| days.len() == DAYS);
        often.map(|(site, _)| site.clone()).collect()
    }

    fn clean(&mut self, today: u64) {
        self.0.retain(|_, days| {
            days.retain(|day| today.saturating_sub(*day) < LONGEST);
            while days.len() > DAYS {
                days.pop_first();
            }
            !days.is_empty()
        });
        while self.0.len() > MOST {
            let oldest = self.0.iter().min_by_key(|(_, days)| days.last().copied());
            let Some(site) = oldest.map(|(site, _)| site.clone()) else { return };
            self.0.remove(&site);
        }
    }
}

fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / (24 * 60 * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_website_needs_three_different_days() {
        let today = today();
        let mut familiar = Familiar::default();
        for _ in 0..10 {
            familiar.add("often.example");
            familiar.add("once.example");
        }
        assert!(!familiar.add("often.example"));
        familiar.add_day("often.example", today + 1);
        assert!(familiar.sites().is_empty());
        familiar.add_day("often.example", today + 2);
        assert_eq!(familiar.sites(), ["often.example"]);
        assert_eq!(Familiar::read(&familiar.write()), familiar);
        assert_eq!(Familiar::read(b"something else"), Familiar::default());

        // Two windows can have counted different days.
        let mut other = Familiar::default();
        other.add_day("once.example", today + 1);
        other.add_day("once.example", today + 2);
        familiar.merge(other);
        assert_eq!(familiar.sites(), ["often.example", "once.example"]);
        familiar.forget("often.example");
        assert_eq!(familiar.sites(), ["once.example"]);
        // Someone who doesn't come back for a long time has to begin again.
        familiar.add_day("once.example", today + 1 + LONGEST);
        assert!(familiar.sites().is_empty());
    }

    #[test]
    fn the_list_has_an_end() {
        let mut familiar = Familiar::default();
        for number in 0..MOST as u64 + 5 {
            familiar.add_day(&format!("{number}.example"), today() + number % 2);
        }
        assert_eq!(familiar.0.len(), MOST);
    }
}
