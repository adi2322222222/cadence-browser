//! What a person would read in a part of a page, line by line. It looks like what `reader.js` in the
//! engine makes of an open page.

use crate::tree::{Element, Id, Step, Tree, What};

/// No text is longer than this.
const MOST_LETTERS: usize = 600_000;
/// A cell with more than this is a part of the layout and not of a table.
const MOST_IN_CELL: usize = 500;

/// Elements that never show any text, or only what is for someone who fills in a form.
const SILENT: [&str; 21] = [
    "audio", "canvas", "datalist", "embed", "head", "iframe", "input", "map", "math", "meter",
    "noscript", "object", "progress", "script", "select", "style", "svg", "template", "textarea",
    "title", "video",
];
/// Elements that stand in a line with what is around them.
const INLINE: [&str; 39] = [
    "a", "abbr", "acronym", "b", "bdi", "bdo", "big", "button", "cite", "code", "data", "del",
    "dfn", "em", "font", "i", "img", "ins", "kbd", "label", "mark", "nobr", "output", "picture",
    "q", "rp", "rt", "ruby", "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u",
    "var", "wbr",
];
/// What websites call text that is only for screen readers.
const FOR_SCREEN_READERS: [&str; 8] = [
    "a11y-hidden",
    "screen-reader-only",
    "screen-reader-text",
    "sr-only",
    "u-visually-hidden",
    "visually-hidden",
    "visuallyhidden",
    "vh",
];
/// These lead around the website, and say nothing about the subject of the page.
const MENUS: [&str; 5] = ["banner", "contentinfo", "menu", "navigation", "search"];

/// What to leave out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Without {
    Nothing,
    /// Menus inside the main part of a page.
    Menus,
    /// Everything around the main part of a page.
    Surroundings,
}

/// The text of a part of the page.
pub fn text(tree: &Tree, id: Id, without: Without) -> String {
    let mut writer = Writer::default();
    let mut walk = tree.walk(id);
    while let Some(step) = walk.next() {
        if writer.letters > MOST_LETTERS {
            break;
        }
        match step {
            Step::In(id) => match tree.what(id) {
                What::Text(text) => writer.say(text),
                What::Element(element) => {
                    if !shows(element) || leaves_out(tree, id, element, without) {
                        walk.leave_out(id);
                    } else {
                        writer.begin(tree, id, element);
                    }
                }
                What::Other => {}
            },
            Step::Out(id) => {
                if let Some(element) = tree.element(id) {
                    writer.finish(element);
                }
            }
        }
    }
    writer.end();
    writer.text
}

/// The text of a small part in one line, such as the name of a link or a cell of a table.
pub fn line(tree: &Tree, id: Id, most: usize) -> String {
    let mut text = String::new();
    let mut walk = tree.walk(id);
    while let Some(step) = walk.next() {
        // Spaces count too, and there may be many.
        if text.len() > 4 * most {
            break;
        }
        match step {
            Step::In(id) => match tree.what(id) {
                What::Text(words) => text.extend(words.chars().take(4 * most)),
                What::Element(element) if !shows(element) => walk.leave_out(id),
                What::Element(element) if !is_inline(element) || is_edit(element) => {
                    text.push(' ');
                }
                _ => {}
            },
            Step::Out(id) => {
                if tree.element(id).is_some_and(|it| !is_inline(it) || is_edit(it)) {
                    text.push(' ');
                }
            }
        }
    }
    shorten(&text, most)
}

/// A text in one line, and not longer than `most` letters.
pub fn shorten(text: &str, most: usize) -> String {
    let mut short = String::new();
    for word in text.split_whitespace() {
        if !short.is_empty() {
            short.push(' ');
        }
        short.push_str(word);
    }
    if let Some((end, _)) = short.char_indices().nth(most) {
        short.truncate(end);
        short.push_str("...");
    }
    short
}

/// Whether an element is there for a person to see, as far as the file says.
pub fn shows(element: &Element) -> bool {
    if SILENT.contains(&element.name()) || element.get("hidden").is_some() {
        return false;
    }
    if FOR_SCREEN_READERS.iter().any(|name| element.has("class", name)) {
        return false;
    }
    if element.name() == "dialog" && element.get("open").is_none() {
        return false;
    }
    let Some(style) = element.get("style") else { return true };
    !style.split(';').any(|rule| {
        let Some((name, value)) = rule.split_once(':') else { return false };
        let value = value.trim().trim_end_matches("!important").trim_end().to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "display" => value == "none",
            "visibility" => matches!(value.as_str(), "hidden" | "collapse"),
            "opacity" | "font-size" => {
                value.trim_end_matches(|letter: char| !letter.is_ascii_digit()).parse() == Ok(0.0)
            }
            _ => false,
        }
    })
}

/// Whether an element leads around the website.
pub fn is_menu(element: &Element) -> bool {
    element.name() == "nav" || MENUS.iter().any(|role| element.has("role", role))
}

/// Whether a part of the page is one of those that someone does without.
pub fn leaves_out(tree: &Tree, id: Id, element: &Element, without: Without) -> bool {
    // A button does something, which nobody can do in a file. But some are titles that open.
    if element.name() == "button" {
        let parent = tree.parent(id).and_then(|parent| tree.element(parent));
        return parent.is_none_or(|parent| level(parent).is_none());
    }
    match without {
        Without::Nothing => false,
        Without::Menus => is_menu(element),
        Without::Surroundings => {
            is_menu(element)
                || element.name() == "aside"
                || matches!(element.name(), "header" | "footer") && !is_in_article(tree, id)
        }
    }
}

/// The title of an article is often in a header of its own.
fn is_in_article(tree: &Tree, id: Id) -> bool {
    const MOST_AROUND: usize = 50;
    let around = std::iter::successors(tree.parent(id), |id| tree.parent(*id));
    let names = around.take(MOST_AROUND).filter_map(|id| tree.element(id));
    names.into_iter().any(|element| matches!(element.name(), "article" | "main" | "section"))
}

/// Whether this is what someone took out or put in, such as an old price before the new one.
fn is_edit(element: &Element) -> bool {
    matches!(element.name(), "del" | "ins" | "s")
}

fn is_inline(element: &Element) -> bool {
    // A website can have elements of its own, which stand in a line unless it says otherwise.
    (INLINE.contains(&element.name()) || element.name().contains('-'))
        && !element.get("style").is_some_and(|style| style.contains("display:block"))
}

/// The level of a title, from 1 to 6.
pub fn level(element: &Element) -> Option<usize> {
    let level = element.name().strip_prefix('h')?.parse().ok()?;
    (1..=6).contains(&level).then_some(level)
}

/// Whether what is in a cell fits into one line with the other cells.
fn is_small(tree: &Tree, id: Id) -> bool {
    const MOST_STEPS: usize = 400;
    let mut letters = 0;
    for (count, step) in tree.walk(id).enumerate() {
        let Step::In(id) = step else { continue };
        letters += match tree.what(id) {
            What::Text(text) => text.trim().len(),
            What::Element(element) => {
                let is_big = matches!(
                    element.name(),
                    "table" | "ul" | "ol" | "form" | "pre" | "h1" | "h2" | "h3"
                );
                if is_big {
                    return false;
                }
                0
            }
            What::Other => 0,
        };
        if letters > MOST_IN_CELL || count > MOST_STEPS {
            return false;
        }
    }
    true
}

#[derive(Default)]
struct Writer {
    text: String,
    letters: usize,
    line: String,
    /// What the next line begins with, such as the sign for a title.
    start: String,
    /// How many elements around this keep their line breaks.
    plain: usize,
    /// How many small cells are around this.
    cells: usize,
}

impl Writer {
    fn say(&mut self, text: &str) {
        if self.plain > 0 && self.cells == 0 {
            for (index, line) in text.split('\n').enumerate() {
                if index > 0 {
                    self.end();
                }
                self.line.push_str(line);
            }
            return;
        }
        for (index, word) in text.split(|letter: char| letter.is_whitespace()).enumerate() {
            if index > 0 && !self.line.is_empty() && !self.line.ends_with(' ') {
                self.line.push(' ');
            }
            self.line.push_str(word);
        }
    }

    fn begin(&mut self, tree: &Tree, id: Id, element: &Element) {
        let name = element.name();
        if name == "br" {
            return self.end();
        }
        if matches!(name, "td" | "th") {
            self.cells += usize::from(self.cells > 0 || is_small(tree, id));
            return;
        }
        if !is_inline(element) {
            self.end();
        } else if is_edit(element) {
            self.say(" ");
        }
        if let Some(level) = level(element) {
            self.start = format!("{} ", "#".repeat(level));
        } else if name == "li" && self.start.is_empty() {
            self.start = "- ".to_owned();
        } else if matches!(name, "pre" | "listing") {
            self.plain += 1;
        }
    }

    fn finish(&mut self, element: &Element) {
        match element.name() {
            "td" | "th" => {
                if self.cells > 0 {
                    self.cells -= 1;
                }
                if self.cells == 0 {
                    self.say(" | ");
                }
                return;
            }
            "pre" | "listing" => {
                self.end();
                self.plain = self.plain.saturating_sub(1);
            }
            _ => {}
        }
        if is_edit(element) {
            self.say(" ");
        }
        if !is_inline(element) {
            self.end();
            if self.cells == 0 {
                self.start.clear();
            }
        }
    }

    /// Goes on in the next line.
    fn end(&mut self) {
        if self.cells > 0 {
            if !self.line.is_empty() && !self.line.ends_with(' ') {
                self.line.push(' ');
            }
            return;
        }
        let line = self.line.trim_end().trim_end_matches(" |");
        if line.chars().any(|letter| !letter.is_whitespace() && letter != '|') {
            self.text.push_str(&self.start);
            self.text.push_str(line);
            self.text.push('\n');
            self.letters += self.start.len() + line.len() + 1;
            self.start.clear();
        }
        self.line.clear();
    }
}
