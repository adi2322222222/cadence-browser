//! Reads the file of a page without opening the page: no scripts run, no pictures load, and nothing
//! is drawn. That is enough for most pages, and it takes a fraction of the time and memory.
//!
//! This runs in the browser process, so everything here has a limit, and a file that someone wrote to
//! do harm costs no more than two seconds.

mod lists;
mod next;
mod robots;
mod rows;
mod tables;
mod tree;
mod words;

use std::collections::HashSet;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use hedgewren_core::Url;

pub use lists::List;
pub use robots::Robots;
pub use rows::Rows;
pub use tables::Table;

use crate::tree::{Element, Id, PAGE, Step, Tree};
use crate::words::{Without, shows};

const MOST_LINKS: usize = 5_000;
const MOST_NAME: usize = 200;
/// A page with fewer letters than this probably needs its scripts to show the rest.
const FEW: usize = 250;

/// A page, as its file describes it.
pub struct Document {
    tree: Tree,
    address: Url,
    /// Where relative addresses start.
    base: Url,
    /// The part of the page that it is about, if one can tell.
    main: Option<Id>,
}

/// A place to go from a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub address: Url,
    /// Whether it is in the main part of the page, and not in a menu.
    pub is_main: bool,
}

impl Document {
    /// Reads the file that came from this address. `charset` is what the website says about its
    /// letters.
    pub fn read(file: &[u8], charset: Option<&str>, address: &Url) -> Self {
        let tree = Tree::read(&decode(file, charset));
        let base = tree.find(|element| element.name() == "base" && element.get("href").is_some());
        let base = base.and_then(|id| tree.element(id)?.get("href"));
        let base = base.and_then(|base| address.join(base.trim()).ok());
        let base = base.unwrap_or_else(|| address.clone());
        let main = main_part(&tree);
        Self { tree, address: address.clone(), base, main }
    }

    pub fn address(&self) -> &Url {
        &self.address
    }

    pub fn title(&self) -> String {
        let title = self.tree.find(|element| element.name() == "title");
        // The title of a picture is no title of the page, and stands after that.
        let title = title.and_then(|id| {
            let texts = self.tree.children(id).filter_map(|id| match self.tree.what(id) {
                tree::What::Text(text) => Some(text.as_str()),
                _ => None,
            });
            Some(words::shorten(&texts.collect::<String>(), MOST_NAME))
                .filter(|title| !title.is_empty())
        });
        title.or_else(|| self.meta("og:title")).unwrap_or_default()
    }

    /// The text of the main part, without menus and what else is around it.
    pub fn text(&self) -> String {
        match self.main {
            Some(main) => words::text(&self.tree, main, Without::Menus),
            None => {
                let text = words::text(&self.tree, PAGE, Without::Surroundings);
                if text.len() < FEW {
                    words::text(&self.tree, PAGE, Without::Nothing)
                } else {
                    text
                }
            }
        }
    }

    /// Every address that the page leads to, those of its main part first.
    pub fn links(&self) -> Vec<Link> {
        let mut known = HashSet::from([without_place(&self.address)]);
        let mut links = Vec::new();
        for is_main in [true, false] {
            let (root, around) = match self.main {
                Some(main) if is_main => (main, Without::Menus),
                _ if is_main => (PAGE, Without::Surroundings),
                _ => (PAGE, Without::Nothing),
            };
            let mut walk = self.tree.walk(root);
            while let Some(step) = walk.next() {
                let Step::In(id) = step else { continue };
                let Some(element) = self.tree.element(id) else { continue };
                // The list of everything that a menu opens is often hidden, but a menu is no secret.
                if element.name() != "a" && element.name() != "area" {
                    if is_main && words::leaves_out(&self.tree, id, element, around) {
                        walk.leave_out(id);
                    }
                    continue;
                }
                let Some(address) = element.get("href").and_then(|href| self.join(href)) else {
                    continue;
                };
                if links.len() == MOST_LINKS || !known.insert(without_place(&address)) {
                    continue;
                }
                links.push(Link { name: self.name_of(id, element), address, is_main });
            }
        }
        links
    }

    /// The tables in the main part of the page, or in all of it if there are none.
    pub fn tables(&self) -> Vec<Table> {
        let tables = self.main.map(|main| tables::tables(&self.tree, main)).unwrap_or_default();
        if tables.is_empty() { tables::tables(&self.tree, PAGE) } else { tables }
    }

    /// What repeats in the page, such as the products of a shop. What someone probably wants comes
    /// first.
    pub fn lists(&self) -> Vec<List> {
        lists::lists(self)
    }

    /// What comes next of a list from another page, or from this one before it loaded more.
    pub fn rest_of(&self, list: &List) -> Option<List> {
        lists::rest_of(self, list)
    }

    /// Whether the page seems to show most of what it has only with scripts, or only leads to another
    /// one.
    pub fn needs_engine(&self) -> bool {
        let moves_on = |element: &Element| {
            element.name() == "meta"
                && element.has("http-equiv", "refresh")
                && element.get("content").is_some_and(|content| content.contains('='))
        };
        if self.tree.find(moves_on).is_some() {
            return true;
        }
        if !self.has_scripts() {
            return false;
        }
        let text = self.text();
        // This stands where a script puts something later.
        let is_promise = |line: &str| {
            line.len() <= 30 && line.trim_start_matches("- ").to_lowercase().starts_with("loading")
        };
        if text.lines().any(is_promise) {
            return true;
        }
        // Links alone are often a menu that is there before everything else.
        let linked = self.links_in_main();
        text.len().saturating_sub(linked) < FEW
    }

    /// Whether the page could be different once it is open.
    pub fn has_scripts(&self) -> bool {
        self.tree.find(|element| element.name() == "script").is_some()
    }

    fn links_in_main(&self) -> usize {
        let root = self.main.unwrap_or(PAGE);
        let links = self.tree.walk(root).filter_map(|step| match step {
            Step::In(id) => self.tree.element(id).filter(|it| it.name() == "a").map(|_| id),
            Step::Out(_) => None,
        });
        links.map(|id| words::line(&self.tree, id, MOST_NAME).len()).sum()
    }

    fn meta(&self, property: &str) -> Option<String> {
        let is_it = |element: &Element| {
            element.name() == "meta"
                && (element.has("property", property) || element.has("name", property))
        };
        let content = self.tree.element(self.tree.find(is_it)?)?.get("content")?;
        Some(words::shorten(content, MOST_NAME))
    }

    fn name_of(&self, id: Id, element: &Element) -> String {
        let name = words::line(&self.tree, id, MOST_NAME);
        if !name.is_empty() {
            return name;
        }
        let picture = self.tree.walk(id).find_map(|step| match step {
            Step::In(id) => self.tree.element(id)?.get("alt").filter(|alt| !alt.trim().is_empty()),
            Step::Out(_) => None,
        });
        let name = element.get("aria-label").or(element.get("title")).or(picture);
        words::shorten(name.unwrap_or_default(), MOST_NAME)
    }

    /// An address in this page, if it leads to another page.
    fn join(&self, address: &str) -> Option<Url> {
        let address = self.base.join(address.trim()).ok()?;
        matches!(address.scheme(), "http" | "https").then_some(address)
    }
}

/// An address without the place in the page.
fn without_place(address: &Url) -> Url {
    let mut address = address.clone();
    address.set_fragment(None);
    address
}

/// The part of a page that it is about, if the page says which one that is and it has some text.
fn main_part(tree: &Tree) -> Option<Id> {
    let is_main = |element: &Element| {
        shows(element) && (element.name() == "main" || element.has("role", "main"))
    };
    let mut articles = tree.find_all(|element| element.name() == "article" && shows(element));
    let only_article = articles.next().filter(|_| articles.next().is_none());
    let found = tree.find_all(is_main).chain(only_article);
    found.into_iter().find(|id| words::text(tree, *id, Without::Menus).len() >= FEW)
}

/// The letters of a file. If nobody says how it is written, it is what its letters look like.
fn decode(file: &[u8], charset: Option<&str>) -> String {
    let named = |name: &str| Encoding::for_label(name.trim().as_bytes());
    let encoding = charset.and_then(named).or_else(|| named(&charset_in(file)?));
    let encoding = encoding.unwrap_or_else(|| {
        // The end may be cut off in the middle of a letter.
        let is_utf_8 = match std::str::from_utf8(file) {
            Ok(_) => true,
            Err(error) => error.error_len().is_none(),
        };
        if is_utf_8 { UTF_8 } else { WINDOWS_1252 }
    });
    // A mark at the start of the file counts more than all this.
    encoding.decode(file).0.into_owned()
}

/// What the page itself says about its letters, which has to be at its start.
fn charset_in(file: &[u8]) -> Option<String> {
    let start = String::from_utf8_lossy(&file[..file.len().min(1024)]).to_ascii_lowercase();
    let (_, name) = start.split_once("charset=")?;
    let name = name.trim_start_matches(['"', '\'', ' ']);
    let end = name.find(|letter: char| !letter.is_ascii_alphanumeric() && !"-_:.".contains(letter));
    // Whoever could read this so far didn't need another way to write letters.
    let name = &name[..end.unwrap_or(name.len())];
    Some(if name.starts_with("utf-16") { "utf-8".to_owned() } else { name.to_owned() })
}

/// The text of a file that is no page, such as a plain text or some data.
pub fn plain_text(file: &[u8], charset: Option<&str>) -> String {
    decode(file, charset)
}

#[cfg(test)]
mod tests;
