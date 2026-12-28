//! The text of a page, in portions that an agent can afford.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, VecDeque};
use std::hash::BuildHasher;

use crate::tools::Reference;

/// How many letters of a page an agent gets at once. That is about 3000 tokens.
const PORTION: usize = 12_000;
/// How many letters of news an agent gets after a click.
const NEWS: usize = 6_000;
/// No line is longer than this.
const LINE: usize = 1_000;
const MOST_MATCHES: usize = 20;
/// How many headings of the rest of a page an agent gets, how long one can be, and how many letters
/// there have to be room for before they take some of it.
const MOST_HEADINGS: usize = 40;
const HEADING: usize = 100;
const ROOM: usize = 8_000;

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

    /// As many lines from a line on, counted from 1, as fit into `most` letters, and the number of
    /// the last one.
    pub fn part(&self, from: usize, most: usize) -> (String, usize) {
        let first = from.saturating_sub(1).min(self.0.len());
        let (text, count) = join(&self.0[first..], most);
        (text, first + count)
    }

    /// The beginning of the page, and the number of its last line here. If the page goes on, the
    /// headings of the rest take the place of some text. So an agent can go where it wants to, and
    /// doesn't have to read all of it.
    pub fn start(&self, most: usize) -> (String, usize) {
        let whole = self.part(1, most);
        if whole.1 == self.0.len() || most < ROOM {
            return whole;
        }
        let (text, end) = self.part(1, most / 2);
        let headings = self.headings(end);
        if headings.is_empty() {
            return whole;
        }
        (format!("{text}\n\nHeadings further on, with their lines:\n{headings}"), end)
    }

    /// The headings after so many lines. If there are too many, only the more important ones.
    fn headings(&self, after: usize) -> String {
        let level = |line: &str| {
            let level = line.bytes().take_while(|sign| *sign == b'#').count();
            ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
        };
        let lines = self.0.iter().enumerate().skip(after);
        let all: Vec<_> =
            lines.filter_map(|(index, line)| Some((level(line)?, index + 1, line))).collect();
        let up_to = |most: usize| all.iter().filter(move |(level, ..)| *level <= most);
        let fits = |level: &usize| (1..=MOST_HEADINGS).contains(&up_to(*level).count());
        let level = (1..=6).rev().find(fits);
        let level = level.or_else(|| all.iter().map(|(level, ..)| *level).min()).unwrap_or(0);
        let some = up_to(level).take(MOST_HEADINGS).map(|(_, number, line)| {
            format!("{number}: {}", line.chars().take(HEADING).collect::<String>())
        });
        let mut some: Vec<_> = some.collect();
        let left = up_to(level).count() - some.len();
        if left > 0 {
            some.push(format!("and {left} more"));
        }
        some.join("\n")
    }

    /// How many lines there are.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// How many letters there are.
    pub fn letters(&self) -> usize {
        self.0.iter().map(|line| line.chars().count() + 1).sum()
    }

    /// The page from a line on, counted from 1, and a note if that isn't all of it.
    pub fn portion(&self, from: usize) -> (String, Option<String>) {
        let first = from.saturating_sub(1).min(self.0.len());
        let (text, end) = if first == 0 { self.start(PORTION) } else { self.part(from, PORTION) };
        let total = self.0.len();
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

    /// The lines that are new compared to `before`, and a note if there are more. If lines changed
    /// places, these are all the lines between the first and the last change.
    pub fn news(&self, before: &Self) -> (String, Option<String>) {
        let start = same(self.0.iter().zip(&before.0));
        let (now, old) = (&self.0[start..], &before.0[start..]);
        let end = same(now.iter().rev().zip(old.iter().rev()));
        let (now, old) = (&now[..now.len() - end], &old[..old.len() - end]);

        // Where each line was before.
        let mut known: HashMap<&str, VecDeque<usize>> = HashMap::new();
        for (index, line) in old.iter().enumerate().filter(|(_, line)| !line.is_empty()) {
            known.entry(line).or_default().push_back(index);
        }
        let (mut new, mut places) = (Vec::new(), Vec::new());
        for line in now.iter().filter(|line| !line.is_empty()) {
            match known.get_mut(line.as_str()).and_then(VecDeque::pop_front) {
                Some(place) => places.push(place),
                None => new.push(line.clone()),
            }
        }
        let gone: usize = known.values().map(VecDeque::len).sum();
        let mut notes = Vec::new();
        if !places.is_sorted() {
            let (text, count) = join(now, NEWS);
            let (first, last) = (start + 1, start + count);
            notes.push(format!("Lines changed places. This is all from line {first} to {last}."));
            if count < now.len() {
                notes.push(format!("Go on with read_page and from_line {}.", last + 1));
            }
            return (text, Some(notes.join(" ")));
        }
        let (text, count) = join(&new, NEWS);
        if count < new.len() {
            notes.push(format!("{} more new lines. Use read_page.", new.len() - count));
        }
        if gone > 0 {
            notes.push(format!("Lines that are gone or different: {gone}."));
        }
        (text, (!notes.is_empty()).then(|| notes.join(" ")))
    }

    /// The lines with `wanted` and those around them, with their numbers, and a note about how many
    /// there are. It starts at the line `from`, counted from 1.
    pub fn find(&self, wanted: &str, from: usize) -> (String, String) {
        let (found, total, next) = self.matches(wanted, from, PORTION);
        let mut note = match total {
            0 => "No line has this text.".to_owned(),
            1 => "1 line has this text.".to_owned(),
            total => format!("{total} lines have this text."),
        };
        if from > 1 {
            note.push_str(&format!(" Lines before {from} don't count here."));
        }
        if let Some((count, next)) = next {
            note.push_str(&format!(
                " Only the first {count} are here. Go on with find_in_page and from_line {next}."
            ));
        }
        (found, note)
    }

    /// The same with at most `most` letters. Returns the lines, how many have the text, and if there
    /// are more, how many of them are here and the line to go on with.
    pub fn matches(
        &self,
        wanted: &str,
        from: usize,
        most: usize,
    ) -> (String, usize, Option<(usize, usize)>) {
        let lines = self.lines_with(wanted).filter(|index| index + 1 >= from);
        let lines: Vec<usize> = lines.collect();
        let (mut found, mut letters, mut shown, mut next) = (String::new(), 0, 0, None);
        for (count, &index) in lines.iter().enumerate() {
            let first = index.saturating_sub(1).max(shown);
            let last = (index + 2).min(self.0.len());
            let mut part = String::new();
            if first > shown && shown > 0 {
                part.push_str("...\n");
            }
            for number in first..last {
                if !self.0[number].is_empty() {
                    part.push_str(&format!("{}: {}\n", number + 1, self.0[number]));
                }
            }
            letters += part.chars().count();
            if count == MOST_MATCHES || count > 0 && letters > most {
                next = Some((count, index + 1));
                break;
            }
            found.push_str(&part);
            shown = shown.max(last);
        }
        (found.trim_end().to_owned(), lines.len(), next)
    }

    pub fn contains(&self, wanted: &str) -> bool {
        self.lines_with(wanted).next().is_some()
    }

    /// What the page calls an element. The person reads this while an agent uses it.
    pub fn name_of(&self, Reference(number): Reference) -> Option<&str> {
        let start = format!("[e{number} ");
        let thing = self.0.iter().find_map(|line| Some(line.split_once(&start)?.1))?;
        let name = thing.split(']').next()?.split_once(": ")?.1;
        // What is in a field is nobody's name.
        let end = [" = \"", "; options: ", ", disabled", ", invisible"].map(|end| name.find(end));
        let name = &name[..end.into_iter().flatten().min().unwrap_or(name.len())];
        Some(name.trim()).filter(|name| !name.is_empty())
    }

    fn lines_with(&self, wanted: &str) -> impl Iterator<Item = usize> {
        let wanted = wanted.trim().to_lowercase();
        let lines = self.0.iter().enumerate();
        lines.filter(move |(_, line)| line.to_lowercase().contains(&wanted)).map(|(index, _)| index)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How many pairs at the start are the same.
fn same<'a>(pairs: impl Iterator<Item = (&'a String, &'a String)>) -> usize {
    pairs.take_while(|(one, other)| one == other).count()
}

/// Leaves out letters that a person doesn't see, because a website could hide words for the agent in
/// some of them. The two joiners stay: several languages and many emoji need them.
fn is_visible(letter: char) -> bool {
    let is_hidden = matches!(letter,
        '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}');
    !is_hidden && (!letter.is_control() || letter == '\t')
}

/// A text without letters that a person doesn't see, but with all its lines as they are.
pub fn visible(text: &str) -> String {
    text.chars().filter(|letter| *letter == '\n' || is_visible(*letter)).collect()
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
    fn a_long_page_shows_where_its_parts_are() {
        let rule = "Everyone who has a card may lend something. ".repeat(20);
        let parts = |count: usize, inner: &str| {
            let part = |part| format!("## Part {part}\n{inner}{rule}\n");
            Outline::new(&format!("# Rules\n{}", (1..=count).map(part).collect::<String>()))
        };
        let (text, note) = parts(30, "").portion(1);
        let (start, headings) =
            text.split_once("\n\nHeadings further on, with their lines:\n").unwrap();
        let end = start.lines().count();
        assert!(start.len() <= PORTION / 2 && start.len() > PORTION / 2 - 1_000);
        assert_eq!(headings.lines().count(), 30 - end / 2, "{headings}");
        assert!(headings.ends_with("\n60: ## Part 30"), "{headings}");
        assert!(note.unwrap().contains(&format!("from_line {},", end + 1)));

        // The smaller ones only come if there is room for all of them.
        let (text, _) = parts(30, "### Prices\nNone\n### Times\nAlways\n").portion(1);
        assert!(text.contains(": ## Part 30") && !text.contains(": ### "), "{text}");
        let (text, _) = parts(500, "").portion(1);
        assert!(text.contains("\nand 4") && text.len() < PORTION, "{text}");
        // Later on, and in small rooms, there is only text.
        assert!(!parts(30, "").portion(3).0.contains("further on"));
        assert!(!parts(30, "").start(ROOM - 1).0.contains("further on"));
        assert_eq!(parts(2, "").portion(1).1, None);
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
        let (text, note) = page.find(" needle ", 1);
        assert_eq!(note, "3 lines have this text.");
        assert_eq!(text, "2: b\n3: Needle one\n4: needle two\n5: c\n...\n7: e\n8: needle three");
        assert_eq!(page.find("needle", 5).0, "7: e\n8: needle three");
        assert_eq!(page.find("hay", 1), (String::new(), "No line has this text.".to_owned()));
        assert!(page.contains("two") && !page.contains("hay"));
    }

    /// An agent that misses some of the matches has to know it.
    #[test]
    fn many_matches_come_in_portions_without_gaps() {
        let long = format!("{}\n", "needle ".repeat(100));
        for page in [numbers(0..70), Outline::new(&long.repeat(70))] {
            let wanted = if page.contains("needle") { "needle" } else { "line" };
            let (mut all, mut from) = (Vec::new(), 1);
            loop {
                let (text, note) = page.find(wanted, from);
                all.extend(text.lines().map(|line| line.split(':').next().unwrap().to_owned()));
                let Some((_, next)) = note.split_once("from_line ") else { break };
                from = next.trim_end_matches('.').parse().unwrap();
            }
            all.dedup();
            for number in 1..=70 {
                assert!(all.contains(&number.to_string()), "line {number} is missing");
            }
        }
    }

    #[test]
    fn lines_that_change_places_are_news() {
        let before = Outline::new("Title\nZoe 1\nAda 2\nBob 3\nend");
        let after = Outline::new("Title\nAda 2\nBob 3\nZoe 1\nend");
        let (text, note) = after.news(&before);
        assert_eq!(text, "Ada 2\nBob 3\nZoe 1");
        assert!(note.unwrap().contains("from line 2 to 4"));
        let backwards = Outline(numbers(0..5000).0.into_iter().rev().collect());
        let (text, note) = backwards.news(&numbers(0..5000));
        assert!(text.starts_with("line 4999\n") && note.unwrap().contains("Go on with read_page"));
        // The same line twice doesn't look like a change of places.
        let (text, _) = Outline::new("x\nA\nx\nB\nx").news(&Outline::new("A\nx\nB\nx"));
        assert_eq!(text, "x");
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

    #[test]
    fn elements_have_names() {
        let page = Outline::new(
            "Name [e1 text field: First name = \"Ada\"] [e2 menu: Drink = \"Tea\"; options: Tea / Coffee]\n\
             [e12 button: Save, disabled] [e3 checkbox] [e4 link: A: B]",
        );
        let names = [1, 2, 12, 3, 4, 5].map(|number| page.name_of(Reference(number)));
        let wanted = [Some("First name"), Some("Drink"), Some("Save"), None, Some("A: B"), None];
        assert_eq!(names, wanted);
    }
}
