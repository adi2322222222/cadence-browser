//! The websites that someone opened last. The sidebar shows only their icons.

use hedgewren_core::Url;
use serde::{Deserialize, Serialize};

use crate::history::Visit;
use crate::icon::Icon;

/// How many websites there are at most. The sidebar has room for two rows of three.
pub const MOST: usize = 6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Site {
    /// The page that someone saw there last.
    pub address: Url,
    pub title: String,
    #[serde(default)]
    pub icon: Option<Icon>,
    /// When that was, in seconds since 1970.
    time: u64,
}

/// A new website comes first. The others keep their order when someone opens them again, so that
/// nobody has to look for an icon that was somewhere else a moment ago.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recent(Vec<Site>);

impl Recent {
    /// Reads what [`Recent::write`] returned. Anything else is from another version.
    pub fn read(bytes: &[u8]) -> Self {
        serde_json::from_slice(bytes).unwrap_or_default()
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("titles, addresses, icons and numbers are text")
    }

    pub fn sites(&self) -> &[Site] {
        &self.0
    }

    pub fn add(&mut self, Visit { address, title, time }: Visit) {
        self.put(Site { address, title, icon: None, time });
    }

    /// Gives a website the icon that one of its pages has. Returns whether that is new.
    pub fn add_icon(&mut self, address: &Url, icon: &Icon) -> bool {
        let Some(site) = self.0.iter_mut().find(|site| is_same(&site.address, address)) else {
            return false;
        };
        let is_new = site.icon.as_ref() != Some(icon);
        site.icon = Some(icon.clone());
        is_new
    }

    /// Forgets the website if someone saw this page there last. Returns whether they did.
    pub fn forget(&mut self, address: &Url) -> bool {
        let before = self.0.len();
        self.0.retain(|site| site.address != *address);
        self.0.len() < before
    }

    /// Adds the websites of another list, which can be from the same time.
    pub fn merge(&mut self, other: Self) {
        other.0.into_iter().rev().for_each(|site| self.put(site));
    }

    fn put(&mut self, mut new: Site) {
        match self.0.iter_mut().find(|site| is_same(&site.address, &new.address)) {
            Some(site) if site.time > new.time => {
                site.icon = site.icon.take().or(new.icon);
            }
            Some(site) => {
                new.icon = new.icon.or(site.icon.take());
                *site = new;
            }
            None => {
                self.0.insert(0, new);
                if self.0.len() > MOST {
                    // Of two that are equally old, the one further back goes.
                    let oldest = (0..self.0.len()).rev().min_by_key(|&index| self.0[index].time);
                    oldest.map(|index| self.0.remove(index));
                }
            }
        }
    }
}

/// Whether two pages are of the same website. `mail.example.com` and `maps.example.com` are two,
/// because they have an icon each.
pub fn is_same(one: &Url, other: &Url) -> bool {
    one.origin() == other.origin()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(address: &str, time: u64) -> Visit {
        let visit = Visit::new(Url::parse(address).unwrap(), address).unwrap();
        Visit { time, ..visit }
    }

    fn recent(names: &str) -> Recent {
        let mut recent = Recent::default();
        for (time, name) in names.chars().enumerate() {
            recent.add(visit(&format!("https://{name}.example/"), time as u64));
        }
        recent
    }

    /// The first letters of the websites, in order.
    fn names(recent: &Recent) -> String {
        recent.sites().iter().filter_map(|site| site.address.host_str()?.chars().next()).collect()
    }

    #[test]
    fn only_new_websites_move_the_others() {
        let mut recent = recent("abcdef");
        assert_eq!(names(&recent), "fedcba");
        recent.add(visit("https://a.example/page", 10));
        assert_eq!(names(&recent), "fedcba");
        assert_eq!(recent.sites()[5].address.path(), "/page");
        // The one that nobody opened for the longest time makes room.
        recent.add(visit("https://g.example/", 11));
        assert_eq!(names(&recent), "gfedca");
        assert_eq!(Recent::read(&recent.write()), recent);
        assert_eq!(Recent::read(b"something else"), Recent::default());
    }

    #[test]
    fn a_website_keeps_its_icon_until_it_has_another() {
        let mut recent = recent("ab");
        let page = |path: &str| Url::parse(&format!("https://a.example/{path}")).unwrap();
        assert!(recent.add_icon(&page("one"), &Icon::filled(1)));
        assert!(!recent.add_icon(&page("two"), &Icon::filled(1)));
        assert!(!recent.add_icon(&Url::parse("https://c.example/").unwrap(), &Icon::filled(1)));
        recent.add(visit("https://a.example/two", 10));
        assert_eq!(recent.sites()[1].icon, Some(Icon::filled(1)));
        assert!(recent.add_icon(&page("two"), &Icon::filled(2)));
        assert_eq!(recent.sites()[1].icon, Some(Icon::filled(2)));
    }

    #[test]
    fn two_lists_become_one() {
        let mut first = recent("abc");
        let mut second = first.clone();
        second.add(visit("https://d.example/", 7));
        second.add(visit("https://a.example/new", 8));
        first.add(visit("https://e.example/", 9));
        first.merge(second.clone());
        assert_eq!(names(&first), "decba");
        assert_eq!(first.sites()[4].address.path(), "/new");
        let before = first.clone();
        first.merge(second);
        assert_eq!(first, before);
    }

    #[test]
    fn someone_can_take_a_website_off() {
        let mut recent = recent("abc");
        assert!(!recent.forget(&Url::parse("https://b.example/other").unwrap()));
        assert!(recent.forget(&Url::parse("https://b.example/").unwrap()));
        assert_eq!(names(&recent), "ca");
    }
}
