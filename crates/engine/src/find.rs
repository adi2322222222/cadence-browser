//! Finds text in a page. Servo can't do that yet, so this uses scripts.
//!
//! The page process sends the text of the page, and the browser searches in it. So a page doesn't
//! learn what someone looks for until there is a match, which is then selected in the page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use servo::{JSValue, WebView};

/// Pages change, so their text has to be new enough.
const FRESH: Duration = Duration::from_secs(5);
/// How long a page may take to send its text before we ask again.
const PATIENCE: Duration = Duration::from_secs(5);
/// Between two pieces of text in the page.
const NEXT_PIECE: char = '\u{ffff}';
/// Between two paragraphs or lines. No match crosses this.
const NEXT_LINE: char = '\u{fffe}';

/// Lists every piece of text that can be seen, with `null` between two paragraphs or lines. Frames
/// of the same website count as part of the page. The browser can't look into others from here.
const LIST: &str = "
    const list = [], shown = new Map(), lines = new Map();
    const styleOf = element => element.ownerDocument.defaultView.getComputedStyle(element);
    const frameOf = element => element.ownerDocument.defaultView.frameElement;
    const isShown = element => {
        if (!shown.has(element)) shown.set(element, element.localName !== 'textarea'
            && element.getClientRects().length > 0
            && styleOf(element).visibility === 'visible');
        return shown.get(element);
    };
    const line = element => {
        if (!lines.has(element)) lines.set(element,
            element.parentElement && styleOf(element).display === 'inline'
                ? line(element.parentElement) : element);
        return lines.get(element);
    };
    // How far the frames around an element move it down in the window.
    const offset = element => {
        const frame = frameOf(element);
        return frame ? frame.getBoundingClientRect().top + frame.clientTop + offset(frame) : 0;
    };
    const look = page => {
        if (!page.body) return;
        const everything = page.createTreeWalker(page.body, 5);
        let last;
        for (let node; node = everything.nextNode();) {
            if (node.nodeType !== 3) {
                if (node.localName === 'br') list.push(null);
                if (node.localName === 'iframe' && node.contentDocument && isShown(node)) {
                    list.push(null);
                    look(node.contentDocument);
                    last = null;
                }
                continue;
            }
            const parent = node.parentElement;
            if (!isShown(parent)) continue;
            if (line(parent) !== last) list.push(null);
            last = line(parent);
            list.push(node);
        }
    };
    look(document);";

/// Sends the text, and the number of the first piece that isn't scrolled out of sight.
const SEND: &str = "
    let text = '', count = 0, first = null, looked = null;
    for (const node of list) {
        if (!node) {
            text += '\\ufffe';
            continue;
        }
        text += node.data + '\\uffff';
        if (first === null && node.parentElement !== looked) {
            looked = node.parentElement;
            if (looked.getBoundingClientRect().bottom + offset(looked) > 0) first = count;
        }
        count++;
    }
    return [first ?? 0, text];";

/// Selects a match and scrolls there. Returns whether the text is still where it was.
const SELECT: &str = "
    const nodes = list.filter(node => node).slice(first, last + 1);
    const text = nodes.map(node => node.data).join('');
    if (nodes.length !== last + 1 - first
        || expected.some((code, index) => text.charCodeAt(start + index) !== code)) return false;
    const node = nodes[0];
    const page = node.ownerDocument;
    // Another frame may still show the match before.
    for (const other of new Set(list.map(node => node?.ownerDocument)))
        if (other && other !== page) other.getSelection().removeAllRanges();
    page.getSelection().setBaseAndExtent(node, start, nodes[nodes.length - 1], end);
    // Servo knows where elements are but not where text is. So this measures the text between the
    // blocks around it, and takes every letter to need the same space.
    const isBlock = other => other.nodeType === 1 && line(other) === other && isShown(other);
    const length = other => other.textContent.length;
    let above = node.previousSibling, below = node.nextSibling;
    let before = start, after = node.length - start;
    for (; above && !isBlock(above); above = above.previousSibling) before += length(above);
    for (; below && !isBlock(below); below = below.nextSibling) after += length(below);
    const isScroller = element => element !== element.ownerDocument.body
        && element.scrollHeight > element.clientHeight
        && ['auto', 'scroll'].includes(styleOf(element).overflowY);
    const middle = () => {
        const parent = node.parentElement, around = parent.getBoundingClientRect();
        const highest = isScroller(parent) ? around.top - parent.scrollTop : around.top;
        const lowest = isScroller(parent) ? highest + parent.scrollHeight : around.bottom;
        const top = above ? above.getBoundingClientRect().bottom : highest;
        const bottom = below ? below.getBoundingClientRect().top : lowest;
        return offset(parent) + top + (bottom - top) * (before + 0.5) / (before + after);
    };
    const show = (scroller, top, bottom) => {
        const place = middle(), edge = Math.min(40, (bottom - top) / 4);
        if (place < top + edge || place > bottom - edge)
            scroller.scrollBy({ top: place - (top + bottom) / 2, behavior: 'instant' });
    };
    for (let outer = node.parentElement; outer;) {
        if (isScroller(outer)) {
            const { top, bottom } = outer.getBoundingClientRect(), down = offset(outer);
            show(outer, top + down, bottom + down);
        }
        if (outer !== outer.ownerDocument.body) {
            outer = outer.parentElement;
            continue;
        }
        const view = outer.ownerDocument.defaultView, down = offset(outer);
        show(view, down, down + view.innerHeight);
        outer = view.frameElement;
    }
    return true;";

/// How many matches there are and which one is selected, counted from 1. Zero means none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub current: usize,
    pub total: usize,
}

/// Looks for text in one page.
#[derive(Default)]
pub(crate) struct Finder {
    wanted: RefCell<String>,
    text: RefCell<Option<(Instant, PageText)>>,
    matches: RefCell<Vec<Match>>,
    current: Cell<usize>,
    /// When we asked the page for its text, until it answers.
    asked: Cell<Option<Instant>>,
    /// Whether the page couldn't answer. Early on, it may have no place for scripts yet.
    has_failed: Cell<bool>,
    /// How many matches to go on, or back, once the page has sent its text.
    steps: Cell<isize>,
    /// Whether the text turned out to be old when we wanted to show a match in it.
    is_old: Cell<bool>,
    answers: Rc<RefCell<Vec<Answer>>>,
}

enum Answer {
    Text(PageText),
    /// Whether the match was still there.
    Selected(bool),
    Nothing,
}

impl Finder {
    /// Looks for `text` from the current match on, or from the top of what the person sees.
    pub fn find(&self, view: &WebView, text: &str) {
        *self.wanted.borrow_mut() = text.to_owned();
        self.steps.set(0);
        self.search_fresh(view);
    }

    /// Goes to the next match, or to the one before.
    pub fn step(&self, view: &WebView, forward: bool) {
        if self.matches.borrow().is_empty() {
            // There may be one by now.
            self.text.take();
        }
        self.steps.set(self.steps.get() + if forward { 1 } else { -1 });
        self.search_fresh(view);
    }

    /// The page is complete. Someone may have searched before the text was there.
    pub fn complete(&self, view: &WebView) {
        let was_asked =
            self.asked.get().is_some() || self.text.borrow().is_some() || self.has_failed.take();
        if was_asked && self.matches.borrow().is_empty() && !self.wanted.borrow().is_empty() {
            self.asked.take();
            self.ask(view);
        }
    }

    /// Searches in the text that we have, or first asks for it again.
    fn search_fresh(&self, view: &WebView) {
        let is_fresh = matches!(&*self.text.borrow(), Some((when, _)) if when.elapsed() < FRESH);
        if is_fresh { self.search(view) } else { self.ask(view) }
    }

    /// Forgets the page, because another one takes its place.
    pub fn forget(&self) {
        self.text.take();
        self.matches.take();
        self.asked.take();
        self.has_failed.set(false);
        self.current.set(0);
        self.steps.set(0);
    }

    /// Nothing as long as the page hasn't sent its text for the first time.
    pub fn found(&self) -> Option<Found> {
        if self.asked.get().is_some() && self.text.borrow().is_none() {
            return None;
        }
        let total = self.matches.borrow().len();
        Some(Found { current: if total == 0 { 0 } else { self.current.get() + 1 }, total })
    }

    /// Handles what the page answered. Returns whether something changed.
    pub fn work(&self, view: &WebView) -> bool {
        let answers = self.answers.take();
        let changed = !answers.is_empty();
        for answer in answers {
            match answer {
                Answer::Text(text) => {
                    self.asked.take();
                    *self.text.borrow_mut() = Some((Instant::now(), text));
                    self.search(view);
                }
                // The page changed. If that happens twice in a row, it changes all the time.
                Answer::Selected(false) if !self.is_old.replace(true) => {
                    self.text.take();
                    self.ask(view);
                }
                Answer::Selected(true) => self.is_old.set(false),
                Answer::Selected(false) => {}
                Answer::Nothing => {
                    self.asked.take();
                    self.has_failed.set(true);
                }
            }
        }
        changed
    }

    fn ask(&self, view: &WebView) {
        if self.asked.get().is_some_and(|when| when.elapsed() < PATIENCE) {
            return;
        }
        self.asked.set(Some(Instant::now()));
        let answers = self.answers.clone();
        view.evaluate_javascript(format!("(() => {{ {LIST} {SEND} }})()"), move |result| {
            let answer = match result.as_ref() {
                Ok(JSValue::Array(parts)) => match &parts[..] {
                    [JSValue::Number(first), JSValue::String(text)] => {
                        Answer::Text(PageText::new(*first as usize, text))
                    }
                    _ => Answer::Nothing,
                },
                _ => Answer::Nothing,
            };
            answers.borrow_mut().push(answer);
        });
    }

    fn search(&self, view: &WebView) {
        let text = self.text.borrow();
        let Some((_, text)) = &*text else { return };
        let mut matches = self.matches.borrow_mut();
        let from = matches
            .get(self.current.get())
            .map_or((text.first_in_sight, 0), |current| current.start);
        *matches = text.find(&self.wanted.borrow());
        let current = matches.iter().position(|other| other.start >= from).unwrap_or(0);
        let (steps, total) = (self.steps.take(), matches.len());
        drop(matches);
        if total > 0 {
            let current = (current as isize + steps).rem_euclid(total as isize);
            self.current.set(current as usize);
            self.select(view);
        }
    }

    fn select(&self, view: &WebView) {
        let matches = self.matches.borrow();
        let Some(found) = matches.get(self.current.get()) else { return };
        let ((first, start), (last, end)) = (found.start, found.end);
        // Numbers, so that nothing in the page's text can be taken for a script.
        let expected = &found.text;
        let script = format!(
            "((first, start, last, end, expected) => {{ {LIST} {SELECT} }})\
             ({first}, {start}, {last}, {end}, {expected:?})"
        );
        let answers = self.answers.clone();
        view.evaluate_javascript(script, move |result| {
            let is_there = !matches!(result, Ok(JSValue::Boolean(false)));
            answers.borrow_mut().push(Answer::Selected(is_there));
        });
    }
}

/// The number of a piece of text in the page, and a place in it as JavaScript counts.
type Place = (usize, usize);

/// Where a match is, and what it looks like in the page.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Match {
    start: Place,
    end: Place,
    text: Vec<u16>,
}

/// The text of a page, in a form that is easy to search.
struct PageText {
    /// In small letters and with single spaces.
    plain: String,
    /// Which letter of the page each letter in `plain` comes from.
    sources: Vec<(Place, char)>,
    /// The first piece that isn't scrolled out of sight.
    first_in_sight: usize,
}

impl PageText {
    fn new(first_in_sight: usize, text: &str) -> Self {
        let mut new = Self { plain: String::new(), sources: Vec::new(), first_in_sight };
        let mut place = (0, 0);
        for letter in text.chars() {
            match letter {
                NEXT_PIECE => {
                    place = (place.0 + 1, 0);
                    continue;
                }
                NEXT_LINE => {
                    new.plain.push(NEXT_LINE);
                    new.sources.push((place, letter));
                    continue;
                }
                _ => {}
            }
            for simple in simplify(letter) {
                if simple != ' ' || !new.plain.ends_with([' ', NEXT_LINE]) {
                    new.plain.push(simple);
                    new.sources.push((place, letter));
                }
            }
            place.1 += letter.len_utf16();
        }
        new
    }

    fn find(&self, wanted: &str) -> Vec<Match> {
        let mut simple = String::new();
        for letter in wanted.chars().filter(|letter| *letter != NEXT_LINE).flat_map(simplify) {
            if letter != ' ' || !simple.ends_with(' ') {
                simple.push(letter);
            }
        }
        if simple.trim().is_empty() {
            return Vec::new();
        }
        let length = simple.chars().count();
        let mut letters = 0;
        let mut counted = 0;
        let matches = self.plain.match_indices(&simple);
        matches
            .map(|(index, _)| {
                letters += self.plain[counted..index].chars().count();
                counted = index;
                let sources = &self.sources[letters..letters + length];
                let (last, letter) = sources[length - 1];
                let end = (last.0, last.1 + letter.len_utf16());
                Match { start: sources[0].0, end, text: self.beginning(sources) }
            })
            .collect()
    }

    /// The first letters of a match as they are in the page, up to where a space or a letter
    /// without a width was left out.
    fn beginning(&self, sources: &[(Place, char)]) -> Vec<u16> {
        let mut text = Vec::new();
        let mut previous = None;
        for (place, letter) in sources {
            match previous {
                // One letter can turn into two.
                Some((before, _)) if before == *place => continue,
                Some(((piece, start), length))
                    if *place != (piece, start + length) && *place != (piece + 1, 0) =>
                {
                    break;
                }
                _ => {}
            }
            text.extend_from_slice(letter.encode_utf16(&mut [0; 2]));
            previous = Some((*place, letter.len_utf16()));
        }
        text
    }
}

/// The letter as people type it: small, with straight quotes and ordinary spaces.
fn simplify(letter: char) -> impl Iterator<Item = char> {
    let letter = match letter {
        '\u{ad}' | '\u{200b}' => None,
        '\u{2018}' | '\u{2019}' => Some('\''),
        '\u{201c}' | '\u{201d}' => Some('"'),
        letter if letter.is_whitespace() => Some(' '),
        letter => Some(letter),
    };
    letter.into_iter().flat_map(char::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The places of all matches in these pieces of text.
    fn find(pieces: &str, wanted: &str) -> Vec<(Place, Place)> {
        let text = PageText::new(0, &pieces.replace('|', "\u{ffff}").replace('/', "\u{fffe}"));
        text.find(wanted).into_iter().map(|found| (found.start, found.end)).collect()
    }

    #[test]
    fn small_and_capital_letters_are_the_same() {
        assert_eq!(find("One two ONE|", "one"), [((0, 0), (0, 3)), ((0, 8), (0, 11))]);
        assert_eq!(find("one|", "ONE"), [((0, 0), (0, 3))]);
        assert_eq!(find("It\u{2019}s|", "it's"), [((0, 0), (0, 4))]);
    }

    #[test]
    fn a_match_can_go_through_several_pieces_but_not_through_lines() {
        assert_eq!(find("Hello |wor|ld|", "hello world"), [((0, 0), (2, 2))]);
        assert_eq!(find("Hello |/world|", "hello world"), []);
        assert_eq!(find("one|/|two|", "two"), [((2, 0), (2, 3))]);
    }

    #[test]
    fn spaces_count_once() {
        assert_eq!(find("a \n  b|", "a b"), [((0, 0), (0, 6))]);
        assert_eq!(find("a| |b|", "a  b"), [((0, 0), (2, 1))]);
        assert_eq!(find("a b|", " "), []);
        assert_eq!(find("a b|", ""), []);
    }

    #[test]
    fn places_are_counted_the_way_scripts_do() {
        assert_eq!(find("\u{1f600} \u{130}x|", "x"), [((0, 4), (0, 5))]);
        assert_eq!(find("wo\u{ad}rd|", "word"), [((0, 0), (0, 5))]);
        let text = PageText::new(0, "a \u{1f600}  b\u{ffff}");
        let beginning: Vec<u16> = "a \u{1f600} ".encode_utf16().collect();
        assert_eq!(text.find("a \u{1f600} b")[0].text, beginning);
    }
}
