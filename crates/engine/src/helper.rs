//! What Hedgewren adds to every page, because Servo 0.9.0 leaves it out: links that save a file or
//! open with the middle button, and the ways to copy that the buttons of websites use. The script in
//! the page is `helper.js`.
//!
//! A page can't speak in the name of that script, because it doesn't know the secret of it. But a
//! hacked page can. So nothing here may do more than any page can do anyway.

use std::rc::Rc;
use std::sync::LazyLock;

use hedgewren_core::Url;
use hedgewren_gate::{Errand, leads_home};
use servo::{JSValue, Servo, UserContentManager, UserScript};
use uuid::Uuid;

use crate::Page;
use crate::reader::{Later, NoAnswer};

const HELPER: &str = include_str!("helper.js");
/// Stands in the script where [`MARK`] belongs.
const PLACE: &str = "hedgewren-file:";
/// What the script puts in front of a file that the page offers. It is another one at each start, so
/// a page inside another one can't offer files in the name of the page around it.
static MARK: LazyLock<String> = LazyLock::new(|| format!("{}:", Uuid::new_v4().simple()));

/// The page as it looks now, as a file that works without its scripts. The answer is empty if this
/// is no page, but a picture, for example.
const CONTENTS: &str = "(() => {
    if (document.contentType !== 'text/html' || !document.documentElement) return '';
    const page = document.documentElement.cloneNode(true);
    page.querySelectorAll('script, noscript').forEach(part => part.remove());
    const head = page.querySelector('head') ?? page.insertBefore(
        document.createElement('head'), page.firstChild);
    head.querySelectorAll('base, meta[charset]').forEach(part => part.remove());
    const base = document.createElement('base');
    base.href = document.baseURI;
    const letters = document.createElement('meta');
    letters.setAttribute('charset', 'utf-8');
    head.prepend(letters, base);
    return '<!DOCTYPE html>\\n' + page.outerHTML;
})()";

/// Returns what goes into every page.
pub(crate) fn additions(servo: &Servo) -> Rc<UserContentManager> {
    let additions = UserContentManager::new(servo);
    additions.add_script(Rc::new(UserScript::new(HELPER.replace(PLACE, &MARK), None)));
    Rc::new(additions)
}

/// The file that a page offers with a message, if it is one of ours. `shown` is the page in the tab.
pub(crate) fn file_in(message: &str, shown: Option<&Url>) -> Option<Errand> {
    let (_, file) = message.split_once(MARK.as_str())?;
    let file: serde_json::Value = serde_json::from_str(file).ok()?;
    let text = |name: &str| file[name].as_str();
    let (address, page) = (Url::parse(text("address")?).ok()?, Url::parse(text("page")?).ok()?);
    let is_own = match address.scheme() {
        "data" => true,
        "http" | "https" | "blob" => address.origin() == page.origin(),
        _ => false,
    };
    // A page inside another one can say that it is from the person's home, but not prove it.
    let is_shown = shown.is_some_and(|shown| shown.origin() == page.origin());
    if !is_own || (!is_shown && leads_home(&page)) {
        return None;
    }
    let name = text("name").filter(|name| !name.trim().is_empty()).map(str::to_owned);
    Some(Errand { address, page: Some(page), is_picture: false, name })
}

impl Page {
    /// The page as a file. The text is empty if the tab shows something else than a page.
    pub fn contents(&self) -> Later<String> {
        let (later, answer) = Later::new();
        self.view().evaluate_javascript(CONTENTS, move |result| {
            answer(match result {
                Ok(JSValue::String(text)) => Ok(text),
                _ => Err(NoAnswer),
            });
        });
        later
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_offers_only_its_own_files() {
        let shown = Url::parse("https://news.example/today").unwrap();
        let file = |address: &str, page: &str| {
            let file = serde_json::json!({ "address": address, "name": " ", "page": page });
            file_in(&format!("group {}{file}", *MARK), Some(&shown))
        };
        let page = "https://news.example/a";
        let errand = file("https://news.example/list.csv", page).unwrap();
        assert_eq!((errand.name, errand.page.unwrap().as_str()), (None, page));
        assert!(file("blob:https://news.example/0a1b", page).is_some());
        assert!(file("data:text/plain,hi", page).is_some());
        for address in [
            "https://other.example/list.csv",
            "blob:https://other.example/0a1b",
            "file:///etc/passwd",
            "about:memory",
            "nonsense",
        ] {
            assert!(file(address, page).is_none(), "{address}");
        }
        // A frame from elsewhere may offer files too, but nobody believes that it is from home.
        assert!(file("https://frame.example/a", "https://frame.example/").is_some());
        assert!(file("http://192.168.0.1/restart", "http://192.168.0.1/").is_none());
        assert!(file_in("something else", Some(&shown)).is_none());

        // The script is the only one that knows how to say it.
        assert_eq!(HELPER.matches(PLACE).count(), 1);
        let guess = format!(r#"{PLACE}{{ "address": "{page}", "page": "{page}" }}"#);
        assert!(file_in(&guess, Some(&shown)).is_none());
    }
}
