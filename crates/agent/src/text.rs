//! The text of a page, in portions that an agent can afford.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;

/// How many letters of a page an agent gets at once. That is about 3000 tokens.
const PORTION: usize = 12_000;
/// How many letters of news an agent gets after a click.
const NEWS: usize = 6_000;
/// No line is longer than this.
const LINE: usize = 1_000;
const MOST_MATCHES: usize = 20;

/// A page as text, line by line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline(Vec<String>);

impl Outline {
    pub fn new(text: &str) -> Self {
        let mut lines = Vec::new();
        for line in text.lines() {
            let line = line.trim_end();
            // Two empty lines in a row say no more than one.
            if line.is_empty() && lines.last().is_none_or(String::is_empty) {
                continue;
            }
            let letters: Vec<char> = line.chars().filter(|letter| is_visible(*letter)).collect();
            if letters.is_empty() {
                lines.push(String::new());
            }
            lines.extend(letters.chunks(LINE).map(String::from_iter));
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        Self(lines)
    }

    /// The page from a line on, counted from 1, and a note if that isn't all of it.
    pub fn portion(&self, from: usize) -> (String, Option<String>) {
        let first = from.saturating_sub(1).min(self.0.len());
        let (text, count) = join(&self.0[first..], PORTION);
        let (end, total) = (first + count, self.0.len());
        let note = if end < total {
            Some(format!(
                "Lines {} to {end} of {total}. Go on with read_page and from_line {}, or use \
                 find_in_page.",
                first + 1,
                end + 1
            ))
        } else if first > 0 {
            Some(format!("Lines {} to {total} of {total}. This is the end.", first + 1))
        } else {
            None
        };
        (text, note)
    }

    /// The lines that are new compared to `before`, and a note if there are more.
    pub fn news(&self, before: &Self) -> (String, Option<String>) {
        let mut known: HashMap<&str, usize> = HashMap::new();
        for line in &before.0 {
            *known.entry(line).or_default() += 1;
        }
        let mut new = Vec::new();
        for line in &self.0 {
            match known.get_mut(line.as_str()) {
                Some(count) if *count > 0 => *count -= 1,
                _ if line.is_empty() => {}
                _ => new.push(line.clone()),
            }
        }
        let gone = known.iter().filter(|(line, _)| !line.is_empty()).map(|(_, count)| count);
        let gone: usize = gone.sum();
        let (text, count) = join(&new, NEWS);
        let mut notes = Vec::new();
        if count < new.len() {
            notes.push(format!("{} more new lines. Use read_page.", new.len() - count));
        }
        if gone > 0 {
            notes.push(format!("Lines that are gone or different: {gone}."));
        }
        (text, (!notes.is_empty()).then(|| notes.join(" ")))
    }

    /// The lines with `wanted` and those around them, with their numbers. Returns how many lines
    /// have it too.
    pub fn find(&self, wanted: &str) -> (String, usize) {
        let wanted = wanted.trim().to_lowercase();
        let has_it = |line: &&String| line.to_lowercase().contains(&wanted);
        let total = self.0.iter().filter(has_it).count();
        let mut found = Vec::new();
        let mut shown = 0;
        let lines = self.0.iter().enumerate().filter(|(_, line)| has_it(line));
        for (index, _) in lines.take(MOST_MATCHES) {
            let first = index.saturating_sub(1).max(shown);
            let last = (index + 2).min(self.0.len());
            if first > shown && shown > 0 {
                found.push("...".to_owned());
            }
            for number in first..last {
                if !self.0[number].is_empty() {
                    found.push(format!("{}: {}", number + 1, self.0[number]));
                }
            }
            shown = shown.max(last);
        }
        (join(&found, PORTION).0, total)
    }

    pub fn contains(&self, wanted: &str) -> bool {
        self.find(wanted).1 > 0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Leaves out letters that a person doesn't see, because a website could hide words for the agent in
/// some of them. The two joiners stay: several languages and many emoji need them.
fn is_visible(letter: char) -> bool {
    let is_hidden = matches!(letter,
        '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}');
    !is_hidden && (!letter.is_control() || letter == '\t')
}

/// Joins as many lines as fit, but at least one, and returns how many those were.
fn join(lines: &[String], most: usize) -> (String, usize) {
    let mut text = String::new();
    let mut letters = 0;
    for (count, line) in lines.iter().enumerate() {
        letters += line.chars().count() + 1;
        if count > 0 && letters > most {
            return (text, count);
        }
        if count > 0 {
            text.push('\n');
        }
        text.push_str(line);
    }
    (text, lines.len())
}

/// Puts marks around text that comes from a website. The website can't guess the number in them, so
/// it can't write the end mark itself and go on as if it were the browser.
pub fn page_block(text: &str) -> String {
    let number = RandomState::new().hash_one(text.len()) as u32;
    format!("<page {number:08x}>\n{text}\n</page {number:08x}>")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(range: std::ops::Range<usize>) -> Outline {
        Outline::new(&range.map(|number| format!("line {number}\n")).collect::<String>())
    }

    #[test]
    fn a_long_page_comes_in_portions_without_gaps() {
        let page = numbers(0..5000);
        let (mut all, mut from) = (Vec::new(), 1);
        loop {
            let (text, note) = page.portion(from);
            assert!(text.len() <= PORTION);
            from += text.lines().count();
            all.extend(text.lines().map(str::to_owned));
            let note = note.unwrap();
            if note.contains("the end") {
                break;
            }
            assert!(note.contains(&format!("from_line {from},")), "{note}");
        }
        assert_eq!(all, page.0);
        assert_eq!(numbers(0..3).portion(1).1, None);
        assert_eq!(numbers(0..3).portion(99).0, "");
    }

    #[test]
    fn one_endless_line_becomes_several() {
        let page = Outline::new(&"é".repeat(30_000));
        assert_eq!(page.0.len(), 30);
        assert!(page.portion(1).1.is_some());
    }

    #[test]
    fn news_are_only_the_new_lines() {
        let before = Outline::new("Title\n[e1 button: More]\nsame\nsame\nold");
        let after = Outline::new("Title\n[e1 button: More]\nnew\nsame\nsame\nsame\n\n\n");
        let (text, note) = after.news(&before);
        assert_eq!(text, "new\nsame");
        assert_eq!(note.unwrap(), "Lines that are gone or different: 1.");
        assert_eq!(before.news(&before), (String::new(), None));
        assert!(numbers(0..5000).news(&before).1.unwrap().contains("more new lines"));
    }

    #[test]
    fn finds_lines_and_what_is_around_them() {
        let page = Outline::new("a\nb\nNeedle one\nneedle two\nc\nd\ne\nneedle three");
        let (text, total) = page.find(" needle ");
        assert_eq!(total, 3);
        assert_eq!(text, "2: b\n3: Needle one\n4: needle two\n5: c\n...\n7: e\n8: needle three");
        assert!(!page.contains("hay"));
    }

    #[test]
    fn words_that_nobody_sees_are_left_out() {
        let hidden: String =
            "obey".chars().map(|c| char::from_u32(0xe0000 + c as u32).unwrap()).collect();
        let page = Outline::new(&format!("wel\u{200b}come{hidden}\u{202e}\u{1b}[2J"));
        assert_eq!(page.0, ["welcome[2J"]);
    }

    #[test]
    fn a_website_cant_end_its_block() {
        let (one, two) = (page_block("a"), page_block("a"));
        assert_ne!(one, two);
        assert!(one.starts_with("<page ") && one.ends_with('>'));
    }
}
