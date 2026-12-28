//! The websites that someone comes back to. Their scripts may run faster without a question.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How many visits it takes. A page can open others and load itself again as often as it likes, but it
/// can't make a person come back and click.
const VISITS: usize = 2;
/// How many minutes there are at least between two visits. Whoever clicks a few times on a page that
/// they landed on by accident doesn't come back.
const APART: u64 = 30;
/// After how many minutes the browser forgets a visit. The history takes as long.
const LONGEST: u64 = 90 * DAY;
const DAY: u64 = 24 * 60;
/// Until 0.0.8, the file had days instead of minutes. No minute since the year 1972 is this small.
const LAST_DAY: u64 = 1_000_000;
/// How many websites there are at most.
const MOST: usize = 1000;

/// When someone visited a website the last times, in minutes since 1970.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Familiar(BTreeMap<String, BTreeSet<u64>>);

impl Familiar {
    /// Reads what [`Familiar::write`] returned. Anything else is from another version.
    pub fn read(bytes: &[u8]) -> Self {
        let Self(mut sites) = serde_json::from_slice(bytes).unwrap_or_default();
        for visits in sites.values_mut() {
            let minute = |time| if time < LAST_DAY { time * DAY } else { time };
            *visits = visits.iter().copied().map(minute).collect();
        }
        Self(sites)
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("names and numbers are text")
    }

    /// Notes that someone uses this website now. Returns whether that is a new visit.
    pub fn add(&mut self, site: &str) -> bool {
        self.add_at(site, now())
    }

    fn add_at(&mut self, site: &str, minute: u64) -> bool {
        let last = self.0.get(site).and_then(BTreeSet::last);
        if last.is_some_and(|last| minute < last + APART) {
            return false;
        }
        self.0.entry(site.to_owned()).or_default().insert(minute);
        self.clean(minute);
        true
    }

    /// Adds the visits of another list, which can be the same ones.
    pub fn merge(&mut self, other: Self) {
        for (site, visits) in other.0 {
            self.0.entry(site).or_default().extend(visits);
        }
        self.clean(now());
    }

    /// Whether someone used the website at all.
    pub fn knows(&self, site: &str) -> bool {
        self.0.contains_key(site)
    }

    pub fn forget(&mut self, site: &str) {
        self.0.remove(site);
    }

    /// The websites that someone came back to.
    pub fn sites(&self) -> Vec<String> {
        let again = self.0.iter().filter(|(_, visits)| visits.len() == VISITS);
        again.map(|(site, _)| site.clone()).collect()
    }

    fn clean(&mut self, now: u64) {
        self.0.retain(|_, visits| {
            // Two windows can have noted the same visit.
            let mut next = 0;
            visits.retain(|&minute| {
                let counts = minute >= next && now.saturating_sub(minute) < LONGEST;
                if counts {
                    next = minute + APART;
                }
                counts
            });
            while visits.len() > VISITS {
                visits.pop_first();
            }
            !visits.is_empty()
        });
        while self.0.len() > MOST {
            let oldest = self.0.iter().min_by_key(|(_, visits)| visits.last().copied());
            let Some(site) = oldest.map(|(site, _)| site.clone()) else { return };
            self.0.remove(&site);
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_has_to_come_back_to_a_website() {
        let now = now();
        let mut familiar = Familiar::default();
        for _ in 0..10 {
            familiar.add("again.example");
            familiar.add("once.example");
        }
        assert!(!familiar.add_at("again.example", now + APART - 1));
        assert!(familiar.sites().is_empty());
        assert!(familiar.add_at("again.example", now + APART + 1));
        assert_eq!(familiar.sites(), ["again.example"]);
        assert_eq!(Familiar::read(&familiar.write()), familiar);
        assert_eq!(Familiar::read(b"something else"), Familiar::default());

        // Another window noted the same visit a little later, and then a new one.
        let mut other = Familiar::default();
        other.add_at("once.example", now + 2);
        familiar.merge(other.clone());
        assert_eq!(familiar.sites(), ["again.example"]);
        other.add_at("once.example", now + 2 * APART);
        familiar.merge(other);
        assert_eq!(familiar.sites(), ["again.example", "once.example"]);
        familiar.forget("again.example");
        assert_eq!(familiar.sites(), ["once.example"]);
        // Someone who doesn't come back for a long time has to begin again.
        familiar.add_at("once.example", now + 2 * APART + LONGEST);
        assert!(familiar.sites().is_empty());
    }

    #[test]
    fn a_file_with_days_still_counts() {
        let today = now() / DAY;
        let file =
            format!(r#"{{"often.example":[{},{today}],"once.example":[{today}]}}"#, today - 1);
        let mut familiar = Familiar::read(file.as_bytes());
        assert_eq!(familiar.sites(), ["often.example"]);
        familiar.add_at("once.example", (today + 1) * DAY);
        assert_eq!(familiar.sites(), ["often.example", "once.example"]);
    }

    #[test]
    fn the_list_has_an_end() {
        let mut familiar = Familiar::default();
        for number in 0..MOST as u64 + 5 {
            familiar.add_at(&format!("{number}.example"), now() + number % 2);
        }
        assert_eq!(familiar.0.len(), MOST);
    }
}
