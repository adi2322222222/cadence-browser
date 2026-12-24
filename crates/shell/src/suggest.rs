//! What the browser suggests while someone types an address. All of it comes from their own bookmarks
//! and their own history, and nothing of what they type leaves the computer.

use hedgewren_core::Url;

use crate::history::History;
use crate::icon::Icon;
use crate::memory::Contents;

/// How many pages there are at most.
pub const MOST: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub title: String,
    pub address: Url,
    pub icon: Option<Icon>,
    pub is_bookmark: bool,
}

/// The pages that have all words of `typed` in their title or address. The best come first: where the
/// name of the website begins that way, then bookmarks, and then what someone visited last.
pub fn find(typed: &str, contents: &Contents, history: &History) -> Vec<Suggestion> {
    let typed = typed.trim().to_lowercase();
    let words: Vec<_> = typed.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let bookmarks = contents.bookmarks.iter().map(|bookmark| Suggestion {
        title: bookmark.name.clone(),
        address: bookmark.address.clone(),
        icon: bookmark.icon.clone(),
        is_bookmark: true,
    });
    let visits = history.visits().iter().rev();
    let visits = visits.filter(|visit| has(&visit.title, &visit.address, &words));
    let visits = visits.map(|visit| Suggestion {
        title: visit.title.clone(),
        address: visit.address.clone(),
        icon: None,
        is_bookmark: false,
    });
    let bookmarks = bookmarks.filter(|page| has(&page.title, &page.address, &words));
    let mut found: Vec<Suggestion> = Vec::new();
    for page in bookmarks.chain(visits) {
        if !found.iter().any(|other| other.address == page.address) {
            found.push(page);
        }
    }
    // The order stays the same among those that are equally good.
    found.sort_by_key(|page| !begins(&page.address, &typed));
    found.truncate(MOST);
    found
}

fn has(title: &str, address: &Url, words: &[&str]) -> bool {
    let text = format!("{title} {address}").to_lowercase();
    words.iter().all(|word| text.contains(word))
}

/// Whether someone could be typing this address from its beginning.
fn begins(address: &Url, typed: &str) -> bool {
    let whole = address.as_str();
    let bare = whole.split_once("://").map_or(whole, |(_, rest)| rest);
    let bare = bare.strip_prefix("www.").unwrap_or(bare);
    whole.starts_with(typed) || bare.starts_with(typed.strip_prefix("www.").unwrap_or(typed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Visit;
    use crate::memory::Bookmark;

    fn url(address: &str) -> Url {
        Url::parse(address).unwrap()
    }

    #[test]
    fn suggestions_come_from_bookmarks_and_the_history() {
        let mut history = History::default();
        for (address, title) in [
            ("https://fish.example/", "All about cod"),
            ("https://www.news.example/", "News"),
            ("https://news.example/today?fish", "Today"),
            ("https://kept.example/fish", "Seen again"),
        ] {
            history.add(Visit::new(url(address), title).unwrap());
        }
        let kept = Bookmark {
            name: "Kept fish".to_owned(),
            address: url("https://kept.example/fish"),
            space: 0,
            folder: String::new(),
            icon: None,
        };
        let mut contents = Contents::default();
        contents.bookmarks.push(kept);
        let find = |typed: &str| {
            let found = find(typed, &contents, &history);
            found.into_iter().map(|page| page.title).collect::<Vec<_>>()
        };
        // Where the address begins with it, then bookmarks, then the latest.
        assert_eq!(find("Fish"), ["All about cod", "Kept fish", "Today"]);
        assert_eq!(find("news"), ["Today", "News"]);
        assert_eq!(find("cod fish"), ["All about cod"]);
        assert_eq!(find("https://www.n"), ["News"]);
        assert_eq!(find("  "), Vec::<String>::new());
        assert_eq!(find("horse"), Vec::<String>::new());
    }
}
