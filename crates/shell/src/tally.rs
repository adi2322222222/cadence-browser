//! What Thornwall blocked in all this time.
//!
//! It stays on this computer, in the encrypted file. It never has the name of a website that someone
//! visited, so it says nothing about them even if someone else reads it: only what kind of requests
//! there were, and which well-known companies sent for something.

use std::collections::BTreeMap;

use hedgewren_core::Unwanted;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    /// The day of the first one, such as `2026-12-27`.
    since: String,
    /// How many requests were blocked for each reason. An older Hedgewren keeps the ones that it
    /// doesn't know.
    reasons: BTreeMap<String, u64>,
    /// On how many pages something was blocked.
    pub pages: u64,
    /// On how many pages each company wanted something.
    companies: BTreeMap<String, u64>,
}

impl Tally {
    pub fn is_empty(&self) -> bool {
        self.reasons.is_empty()
    }

    pub fn count(&mut self, why: Unwanted) {
        if self.since.is_empty() {
            self.since = ZonedDateTime::now().date().to_string();
        }
        add(&mut self.reasons, name(why), 1);
    }

    /// Counts a page, the first time that something is blocked there.
    pub fn count_page(&mut self) {
        self.pages += 1;
    }

    /// Counts a company, the first time that something of it is blocked on a page.
    pub fn count_company(&mut self, company: &str) {
        add(&mut self.companies, company.to_owned(), 1);
    }

    pub fn total(&self) -> u64 {
        self.reasons.values().sum()
    }

    /// Why something was blocked, and how often. Reasons that never came up are left out.
    pub fn reasons(&self) -> Vec<(Unwanted, u64)> {
        let count = |why| self.reasons.get(&name(why)).map(|count| (why, *count));
        largest_first(Unwanted::ALL.into_iter().filter_map(count).collect())
    }

    /// The companies, and on how many pages something of them was blocked.
    pub fn companies(&self) -> Vec<(&str, u64)> {
        let companies = self.companies.iter();
        largest_first(companies.map(|(name, count)| (name.as_str(), *count)).collect())
    }

    /// The day of the first one.
    pub fn since(&self) -> Option<Date> {
        self.since.parse().ok()
    }

    /// Adds what another one counted.
    pub fn add(&mut self, other: &Self) {
        // Days written this way are in the order of the calendar.
        if self.since.is_empty() || !other.since.is_empty() && other.since < self.since {
            self.since.clone_from(&other.since);
        }
        self.pages += other.pages;
        for (all, new) in
            [(&mut self.reasons, &other.reasons), (&mut self.companies, &other.companies)]
        {
            for (name, count) in new {
                add(all, name.clone(), *count);
            }
        }
    }
}

fn name(why: Unwanted) -> String {
    format!("{why:?}")
}

fn add(counts: &mut BTreeMap<String, u64>, name: String, count: u64) {
    *counts.entry(name).or_default() += count;
}

fn largest_first<T>(mut counts: Vec<(T, u64)>) -> Vec<(T, u64)> {
    counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_of_them_can_become_one() {
        let mut before = Tally { since: "2026-12-01".to_owned(), ..Tally::default() };
        add(&mut before.reasons, "Ad".to_owned(), 3);
        add(&mut before.reasons, "SomethingNew".to_owned(), 5);
        add(&mut before.companies, "Google".to_owned(), 2);
        before.pages = 2;

        let mut now = Tally::default();
        assert!(now.is_empty() && now.since().is_none());
        for _ in 0..4 {
            now.count(Unwanted::Tracker);
        }
        now.count(Unwanted::Ad);
        now.count_page();
        now.count_company("Google");
        now.count_company("Meta");

        for (mut all, other) in [(before.clone(), &now), (now.clone(), &before)] {
            all.add(other);
            // The file keeps it as it is.
            let file = serde_json::to_string(&all).unwrap();
            let all: Tally = serde_json::from_str(&file).unwrap();
            assert_eq!(all.since(), Some(jiff::civil::date(2026, 12, 1)));
            assert_eq!((all.pages, all.total()), (3, 13));
            assert_eq!(all.companies(), [("Google", 3), ("Meta", 1)]);
            let mut reasons = all.reasons();
            reasons.sort_unstable();
            assert_eq!(reasons, [(Unwanted::Ad, 4), (Unwanted::Tracker, 4)]);
        }
    }
}
