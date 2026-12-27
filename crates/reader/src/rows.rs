//! Makes a table of the records of a list: which parts of them belong together, and what they are
//! called.
//!
//! One record can have what another one lacks. So every part is known by its way through the record,
//! such as `div/h3.title`, and only a look at all records tells what is a column, what is a label, and
//! what is the same everywhere.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::Document;
use crate::lists::{class, hash};
use crate::tables::Cell;
use crate::tree::{Element, Id, Step, Tree, What};
use crate::words::{self, shows};

const MOST_STEPS: usize = 1_500;
const MOST_SLOTS: usize = 80;
/// Deeper than this, a part has the same way as what is around it.
const DEEPEST: usize = 40;
const MOST_IN_VALUE: usize = 1_000;
/// Nobody needs more columns.
const MOST_COLUMNS: usize = 20;
const MOST_ALWAYS: usize = 5;
/// How long the name of a thing can be.
const MOST_NAME: usize = 100;
/// How long a label can be, such as "Number of pages".
const MOST_IN_LABEL: usize = 30;

/// A list as a table. Every row has a cell for each column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// What every row says, such as "Add to cart". It is in no column.
    pub always: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Record(Vec<Slot>);

/// A part of a record.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Slot {
    /// The way through the record.
    way: String,
    kind: Kind,
    value: String,
    /// The number of the slot that has this text and what is around it, plus one.
    whole: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Text,
    /// Text of an element that has text in elements of its own too.
    Whole,
    /// Text right in such an element.
    Loose,
    Link,
    Picture,
}

impl Record {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let is_text = |slot: &&Slot| matches!(slot.kind, Kind::Text | Kind::Whole);
        self.0.iter().filter(is_text).map(|slot| slot.value.as_str())
    }

    pub fn hash(&self) -> u64 {
        let own: Vec<_> = self.0.iter().map(|slot| (&slot.way, &slot.value)).collect();
        hash(&own)
    }

    fn add(&mut self, way: &str, kind: Kind, value: String, whole: usize) {
        if !value.is_empty() && self.0.len() < MOST_SLOTS {
            self.0.push(Slot { way: way.to_owned(), kind, value, whole });
        }
    }
}

/// Whether an element does something, and says nothing about the record.
pub fn is_button(tree: &Tree, id: Id, element: &Element) -> bool {
    const FEW_STEPS: usize = 60;
    let does_something = element.name() == "button"
        || element.has("role", "button") && element.get("href").is_none();
    if !does_something {
        return false;
    }
    // On some websites, the whole record is one.
    let (mut texts, mut has_more) = (0, false);
    for (count, step) in tree.walk(id).enumerate().skip(1) {
        let Step::In(id) = step else { continue };
        match tree.what(id) {
            What::Text(text) => texts += usize::from(!text.trim().is_empty()),
            What::Element(element) => {
                has_more |= element.name() == "a" || words::level(element).is_some();
            }
            What::Other => {}
        }
        if count > FEW_STEPS || texts > 2 || has_more {
            return false;
        }
    }
    true
}

/// Reads the parts of one record.
pub fn read(document: &Document, parts: &[Id]) -> Record {
    let mut record = Record::default();
    for id in parts {
        let Some(element) = document.tree.element(*id) else { continue };
        // The box of a record is the same everywhere, so it has no name. Several boxes have one.
        let start = if parts.len() == 1 { String::new() } else { step(element) };
        read_part(document, *id, start, &mut record);
    }
    record
}

/// Reads the row of a table that says what its columns are.
pub fn read_cells(document: &Document, head: &[String], cells: &[Cell]) -> Record {
    let mut record = Record::default();
    for (index, cell) in cells.iter().enumerate() {
        let name = head.get(index).filter(|name| !name.is_empty());
        let way = format!("{index}={}", name.map_or("", String::as_str));
        record.add(&way, Kind::Text, cell.text.clone(), 0);
        let Some(id) = cell.id else { continue };
        let first = |name: &str| {
            document.tree.walk(id).find_map(|step| match step {
                Step::In(id) => document.tree.element(id).filter(|element| element.name() == name),
                Step::Out(_) => None,
            })
        };
        if let Some(address) = first("a").and_then(|link| document.join(link.get("href")?)) {
            record.add(&format!("{way} link"), Kind::Link, address.into(), 0);
        }
        if let Some(address) = first("img").and_then(|picture| picture_of(document, picture)) {
            record.add(&format!("{way} picture"), Kind::Picture, address, 0);
        }
    }
    record
}

fn read_part(document: &Document, root: Id, start: String, record: &mut Record) {
    let tree = &document.tree;
    let mut way = vec![start];
    // The slot of the whole text around the current place, and how many elements ago it began.
    let mut whole: Option<(usize, usize)> = None;
    let mut label: Option<String> = None;
    let mut walk = tree.walk(root);
    let mut steps = 0;
    while let Some(next) = walk.next() {
        steps += 1;
        if steps > MOST_STEPS {
            break;
        }
        let depth = way.len();
        let here = way[depth - 1].clone();
        match next {
            Step::Out(id) if tree.element(id).is_some() => {
                if whole.is_some_and(|(_, since)| since == depth) {
                    whole = None;
                }
                way.pop();
                if way.is_empty() {
                    break;
                }
            }
            Step::Out(_) => {}
            Step::In(id) => match tree.what(id) {
                What::Text(text) => {
                    let text = words::shorten(text, MOST_IN_VALUE);
                    // Text in another element inside of the whole is a part of its own.
                    let is_loose = whole.is_some_and(|(_, since)| since == depth);
                    let kind = if is_loose { Kind::Loose } else { Kind::Text };
                    record.add(&here, kind, text, whole.map_or(0, |(slot, _)| slot + 1));
                }
                What::Other => {}
                What::Element(element) => {
                    if !shows(element) || is_button(tree, id, element) {
                        walk.leave_out(id);
                        continue;
                    }
                    let mut own = here;
                    if id != root && depth < DEEPEST {
                        own = format!("{own}/{}", step(element));
                    }
                    if element.name() == "dt" && id != root {
                        // This says what the next one is.
                        label = Some(words::line(tree, id, MOST_IN_LABEL));
                        walk.leave_out(id);
                        continue;
                    }
                    if element.name() == "dd"
                        && let Some(label) = &label
                    {
                        own = format!("{own}={}", trimmed(label));
                    }
                    if read_attributes(document, id, element, &own, record) {
                        walk.leave_out(id);
                        continue;
                    }
                    let (has_text, has_inner) = shape(document, id);
                    if whole.is_none() && has_text && has_inner {
                        let text = words::line(tree, id, MOST_IN_VALUE);
                        whole = Some((record.0.len(), depth + 1));
                        record.add(&own, Kind::Whole, text, 0);
                    } else if whole.is_none() && has_text {
                        record.add(&own, Kind::Text, words::line(tree, id, MOST_IN_VALUE), 0);
                        walk.leave_out(id);
                        continue;
                    }
                    way.push(own);
                }
            },
        }
        if id_of(next) == Some(root) && matches!(next, Step::Out(_)) {
            break;
        }
    }
}

fn id_of(step: Step) -> Option<Id> {
    match step {
        Step::In(id) | Step::Out(id) => Some(id),
    }
}

/// Whether an element has text of its own, and whether it has text or pictures in other elements.
fn shape(document: &Document, id: Id) -> (bool, bool) {
    let tree = &document.tree;
    let (mut has_text, mut has_inner) = (false, false);
    for child in tree.children(id) {
        match tree.what(child) {
            What::Text(text) => has_text |= !text.trim().is_empty(),
            What::Element(element) => has_inner |= element.name() != "br" && shows(element),
            What::Other => {}
        }
    }
    (has_text, has_inner)
}

/// What an element has besides its text. Returns whether that says all of it.
fn read_attributes(
    document: &Document,
    id: Id,
    element: &Element,
    way: &str,
    record: &mut Record,
) -> bool {
    let tree = &document.tree;
    if element.name() == "a"
        && let Some(address) = element.get("href").and_then(|address| document.join(address))
    {
        record.add(way, Kind::Link, address.into(), 0);
    }
    if element.name() == "img" {
        if let Some(address) = picture_of(document, element) {
            record.add(way, Kind::Picture, address, 0);
        }
        let name = element.get("alt").unwrap_or_default();
        record.add(&format!("{way}/alt"), Kind::Text, words::shorten(name, MOST_IN_VALUE), 0);
        return false;
    }
    // A row of stars, for example, has no words. Its name says how many there are.
    let mut has_signs = false;
    for step in tree.walk(id).take(MOST_STEPS) {
        if let Step::In(id) = step
            && let What::Text(text) = tree.what(id)
        {
            if text.contains(char::is_alphanumeric) {
                return false;
            }
            has_signs |= !text.trim().is_empty();
        }
    }
    if let Some(name) = element.get("aria-label").or(element.get("title")) {
        record.add(&format!("{way}/label"), Kind::Text, words::shorten(name, MOST_IN_VALUE), 0);
        return has_signs;
    }
    if !has_signs
        && let Some(all) = element.get("class")
        && let Some(name) = class(element)
        && ["rating", "stars"].iter().any(|word| name.to_ascii_lowercase().contains(word))
    {
        let others: Vec<_> = all.split_ascii_whitespace().filter(|other| *other != name).collect();
        record.add(way, Kind::Text, others.join(" "), 0);
    }
    false
}

/// Where a picture is. Some websites load it only once it is in sight, and say it somewhere else until
/// then.
fn picture_of(document: &Document, picture: &Element) -> Option<String> {
    let names = ["data-src", "data-lazy-src", "data-original", "src"];
    let mut found = names.iter().filter_map(|name| document.join(picture.get(name)?));
    let first = || {
        let all = picture.get("srcset").or(picture.get("data-srcset"))?;
        document.join(all.split_ascii_whitespace().next()?.trim_end_matches(','))
    };
    found.next().or_else(first).map(Into::into)
}

/// What an element is, in the way through a record.
fn step(element: &Element) -> String {
    // Some signs have a meaning in a way.
    let mut step = element.name().replace(['/', '=', '#', '.', '~', '[', ']'], "_");
    if let Some(class) = class(element) {
        // Some websites describe the look with many small classes, which name nothing.
        let count = element.get("class").unwrap_or_default().split_ascii_whitespace().count();
        let class = class.replace(['/', '=', '#', '.', '~', '[', ']'], "_");
        step = format!("{step}{}{class}", if count > 3 { '~' } else { '.' });
    }
    if let Some(meaning) = element.get("itemprop").and_then(|all| all.split_whitespace().next()) {
        step = format!("{step}[{}]", meaning.replace(['/', '=', '#', '.', '~', '[', ']'], "_"));
    }
    step
}

/// A label without the sign at its end.
fn trimmed(label: &str) -> &str {
    label.trim().trim_end_matches([':', '：', '.', '-', '–']).trim_end()
}

/// A column while it is made.
struct Column {
    way: String,
    kind: Kind,
    /// The cells, by the number of the row.
    cells: BTreeMap<usize, String>,
    /// Where it is in a record, on average.
    place: f64,
    label: Option<String>,
}

impl Column {
    /// Whether it says the same in all rows that have it, and what.
    fn same(&self) -> Option<&str> {
        let first = self.cells.values().next()?;
        self.cells.values().all(|cell| cell == first).then_some(first)
    }

    /// How many letters a cell has on average.
    fn length(&self) -> usize {
        self.cells.values().map(String::len).sum::<usize>() / self.cells.len().max(1)
    }

    fn differ(&self) -> usize {
        self.cells.values().collect::<HashSet<_>>().len()
    }
}

pub fn rows(records: &[Record]) -> Rows {
    let count = records.len();
    let mut slots: Vec<Vec<Slot>> = records.iter().map(|record| record.0.clone()).collect();
    choose_wholes(&mut slots);
    split_labels(&mut slots);
    number(&mut slots);
    let mut columns = columns(&slots);
    let always = take_labels(&mut columns, count);
    leave_out(&mut columns, count);
    let names = names(&columns);
    let mut rows = vec![vec![String::new(); columns.len()]; count];
    for (place, column) in columns.into_iter().enumerate() {
        for (row, cell) in column.cells {
            rows[row][place] = cell;
        }
    }
    Rows { columns: names, rows, always }
}

/// "by Ann on 2 May" is two things if every record says "by" and "on". Otherwise it is a sentence.
fn choose_wholes(records: &mut [Vec<Slot>]) {
    let mut words: HashMap<&str, HashMap<String, usize>> = HashMap::new();
    let mut loose = Vec::new();
    for record in records.iter() {
        for (index, slot) in record.iter().enumerate().filter(|(_, slot)| slot.kind == Kind::Whole)
        {
            let own =
                record.iter().filter(|part| part.whole == index + 1 && part.kind == Kind::Loose);
            let own: Vec<_> = own.map(|part| part.value.as_str()).collect();
            loose.push((slot.way.as_str(), own.join("\n")));
        }
    }
    for (way, own) in loose {
        *words.entry(way).or_default().entry(own).or_default() += 1;
    }
    let is_label = |text: &str| !text.contains(|letter: char| letter.is_ascii_digit());
    let is_split = |(way, texts): (&str, HashMap<String, usize>)| {
        let all: usize = texts.values().sum();
        let (most, times) = texts.into_iter().max_by_key(|(_, times)| *times)?;
        (all > 1 && 5 * times >= 4 * all && is_label(&most)).then(|| way.to_owned())
    };
    let split: HashSet<String> = words.into_iter().filter_map(is_split).collect();
    for record in records {
        let is_whole: Vec<bool> = record
            .iter()
            .map(|slot| slot.kind == Kind::Whole && !split.contains(&slot.way))
            .collect();
        let mut index = 0;
        record.retain_mut(|slot| {
            let own = is_whole[index];
            index += 1;
            if slot.kind == Kind::Whole {
                slot.kind = Kind::Text;
                return own;
            }
            let is_inside = slot.whole > 0 && is_whole[slot.whole - 1];
            if slot.kind == Kind::Loose {
                slot.kind = Kind::Text;
            }
            !is_inside || slot.kind == Kind::Link
        });
    }
}

/// "Weight: 10 g" is a weight, if several records say so.
fn split_labels(records: &mut [Vec<Slot>]) {
    let label = |slot: &Slot| -> Option<(String, String)> {
        let (label, rest) = slot.value.split_once(':').or_else(|| slot.value.split_once('：'))?;
        let is_label = slot.kind == Kind::Text
            && (2..=MOST_IN_LABEL).contains(&label.chars().count())
            && label.chars().all(|letter| letter.is_alphabetic() || " -".contains(letter))
            && !rest.trim().is_empty()
            && !rest.starts_with('/');
        is_label.then(|| (label.trim().to_owned(), rest.trim().to_owned()))
    };
    let mut times: HashMap<(String, String), usize> = HashMap::new();
    let mut all: HashMap<String, (usize, HashSet<String>)> = HashMap::new();
    for slot in records.iter().flatten() {
        let Some((label, _)) = label(slot) else { continue };
        let known = all.entry(slot.way.clone()).or_default();
        known.0 += 1;
        known.1.insert(label.clone());
        *times.entry((slot.way.clone(), label)).or_default() += 1;
    }
    for slot in records.iter_mut().flatten() {
        let Some((label, rest)) = label(slot) else { continue };
        let (count, labels) = &all[&slot.way];
        // A title can have such a sign too, but every title has other words before it.
        if *count >= 2 * labels.len() && times[&(slot.way.clone(), label.clone())] > 1 {
            slot.way = format!("{}={label}", slot.way);
            slot.value = rest;
        }
    }
}

/// Tells parts apart that have the same way. If all records have as many of them, each one is a
/// column. Otherwise they are all of the same kind, such as the tags of a text.
fn number(records: &mut [Vec<Slot>]) {
    let mut counts: HashMap<(String, Kind), HashMap<usize, usize>> = HashMap::new();
    for record in records.iter() {
        let mut own: HashMap<(&str, Kind), usize> = HashMap::new();
        for slot in record {
            *own.entry((&slot.way, slot.kind)).or_default() += 1;
        }
        for ((way, kind), count) in own {
            *counts.entry((way.to_owned(), kind)).or_default().entry(count).or_default() += 1;
        }
    }
    let is_numbered = |counts: &HashMap<usize, usize>| {
        let all: usize = counts.values().sum();
        let usual = counts.iter().max_by_key(|(count, times)| (**times, **count));
        usual.is_some_and(|(count, times)| (2..=12).contains(count) && 5 * times >= 4 * all)
    };
    let numbered: HashSet<_> =
        counts.iter().filter(|(_, counts)| is_numbered(counts)).map(|(way, _)| way).collect();
    for record in records {
        let mut own: HashMap<(String, Kind), usize> = HashMap::new();
        for slot in record {
            let way = (slot.way.clone(), slot.kind);
            let is_numbered = numbered.contains(&way);
            let number = own.entry(way).or_default();
            *number += 1;
            if is_numbered && *number > 1 {
                slot.way = format!("{}#{number}", slot.way);
            }
        }
    }
}

fn columns(records: &[Vec<Slot>]) -> Vec<Column> {
    let mut known: HashMap<(String, Kind), usize> = HashMap::new();
    let mut columns: Vec<Column> = Vec::new();
    let mut places: Vec<(f64, usize)> = Vec::new();
    for (row, record) in records.iter().enumerate() {
        for (place, slot) in record.iter().enumerate() {
            let index = *known.entry((slot.way.clone(), slot.kind)).or_insert_with(|| {
                let (way, kind) = (slot.way.clone(), slot.kind);
                columns.push(Column { way, kind, cells: BTreeMap::new(), place: 0.0, label: None });
                places.push((0.0, 0));
                columns.len() - 1
            });
            places[index].0 += place as f64 / record.len() as f64;
            places[index].1 += 1;
            let cells = &mut columns[index].cells;
            match cells.get_mut(&row) {
                None => drop(cells.insert(row, slot.value.clone())),
                // One address is enough.
                Some(_) if slot.kind != Kind::Text => {}
                Some(cell) => {
                    let is_there = cell.split(", ").any(|known| known == slot.value);
                    if !is_there && cell.len() + slot.value.len() < MOST_IN_VALUE {
                        cell.push_str(", ");
                        cell.push_str(&slot.value);
                    }
                }
            }
        }
    }
    for (column, (sum, count)) in columns.iter_mut().zip(places) {
        column.place = sum / count as f64;
    }
    columns
}

/// Takes the columns out that say the same everywhere. Some of them are the name of the next one.
fn take_labels(columns: &mut Vec<Column>, count: usize) -> Vec<String> {
    let mut always = Vec::new();
    if count < 3 {
        return always;
    }
    let is_same = |column: &Column| {
        column.kind == Kind::Text
            && !column.way.contains('=')
            && 5 * column.cells.len() >= 4 * count
            // A number says something, even if it is the same everywhere.
            && column.same().is_some_and(|text| !text.contains(|it: char| it.is_ascii_digit()))
    };
    // If there are several boxes of the same kind, what is in them has the number of the box.
    let place = |column: &Column| -> (String, String) {
        let (way, number) = column.way.split_once('#').unwrap_or((&column.way, ""));
        (way.to_owned(), number.to_owned())
    };
    let places: Vec<_> = columns.iter().map(place).collect();
    let is_text = |column: &Column| column.kind == Kind::Text;
    for index in 0..columns.len() {
        if !is_same(&columns[index]) {
            continue;
        }
        let text = columns[index].same().unwrap_or_default().to_owned();
        let last = columns[index].way.rsplit('/').next().unwrap_or_default();
        let tag = last.split(['.', '~', '[', '#']).next().unwrap_or_default();
        let is_word = text.chars().count() <= MOST_IN_LABEL && text.contains(char::is_alphabetic);
        let has_name = |other: usize| is_same(&columns[other]) || columns[other].way.contains('=');
        let next = columns[index + 1..].iter().position(is_text);
        let next = next.map(|next| index + 1 + next).filter(|next| !has_name(*next));
        let is_before =
            text.ends_with([':', '：']) || matches!(tag, "th" | "label" | "strong" | "b");
        // Of two texts in a box, one that is always the same says what the other one is, wherever it
        // stands.
        let beside = || {
            let (way, number) = &places[index];
            let boxes =
                std::iter::successors(way.rsplit_once('/'), |(around, _)| around.rsplit_once('/'));
            for (around, _) in boxes.take(2).filter(|(around, _)| !around.is_empty()) {
                let is_inside = |other: &usize| {
                    let (way, its_number) = &places[*other];
                    let way = way.strip_prefix(around).is_some_and(|rest| rest.starts_with('/'));
                    way && its_number == number && is_text(&columns[*other]) && *other != index
                };
                let mut others = (0..columns.len()).filter(is_inside);
                if let Some(one) = others.next() {
                    let is_short = columns[one].length() <= MOST_IN_LABEL;
                    let is_only = others.next().is_none() && !has_name(one) && is_short;
                    return is_only.then_some(one);
                }
            }
            None
        };
        let named = next.filter(|_| is_before).or_else(beside).filter(|_| is_word);
        if let Some(named) = named {
            columns[named].label = Some(trimmed(&text).to_owned());
        } else if text.contains(char::is_alphanumeric) && text.len() <= 60 {
            always.push(text);
        }
    }
    columns.retain(|column| !is_same(column));
    always.dedup();
    always.truncate(MOST_ALWAYS);
    always
}

/// Leaves out what says nothing new, and what is too much.
fn leave_out(columns: &mut Vec<Column>, count: usize) {
    columns.retain(|column| {
        let is_rare = count >= 20 && column.cells.len() < 2;
        let has_words = column.cells.values().any(|cell| cell.contains(char::is_alphanumeric));
        let has_stars = column.differ() > 1 && column.cells.values().all(|cell| cell.contains('★'));
        !is_rare && (has_words || has_stars)
    });
    // The same address for "Buy" and "Look at it" counts once, and so does a title that is also the
    // name of the picture.
    let mut kept: Vec<Column> = Vec::new();
    let mut later: Vec<Column> = Vec::new();
    for column in columns.drain(..) {
        // What stands on the page counts more than what is written for a picture.
        if column.way.ends_with("/alt") { later.push(column) } else { kept.push(column) }
    }
    kept.append(&mut later);
    let mut some: Vec<Column> = Vec::new();
    for column in kept {
        let is_known = |known: &Column| {
            let is_same = |(row, cell): &(&usize, &String)| {
                known.cells.get(row).is_some_and(|other| other.eq_ignore_ascii_case(cell))
            };
            let same = column.cells.iter().filter(is_same).count();
            known.kind == column.kind && 20 * same >= 19 * column.cells.len()
        };
        // Pictures can be the same everywhere, such as a sign. Links too.
        let is_sign = column.kind != Kind::Text && count > 2 && column.differ() == 1;
        if !is_sign && !some.iter().any(is_known) {
            some.push(column);
        }
    }
    let mut links = 0;
    let mut pictures = 0;
    // Words come first, and addresses at the end.
    let order = |column: &Column| match column.kind {
        Kind::Link => 1,
        Kind::Picture => 2,
        _ => 0,
    };
    some.sort_by(|one, other| {
        order(one).cmp(&order(other)).then(one.place.total_cmp(&other.place))
    });
    let has_text = |way: &str, all: &[Column]| {
        all.iter().any(|column| column.kind == Kind::Text && column.way.starts_with(way))
    };
    let texts: Vec<bool> = some.iter().map(|column| has_text(&column.way, &some)).collect();
    let is_main = |column: &Column, has_text: bool| {
        2 * column.cells.len() >= count
            && 10 * column.differ() >= 8 * column.cells.len()
            && has_text
    };
    let main = some
        .iter()
        .zip(&texts)
        .position(|(column, text)| column.kind == Kind::Link && is_main(column, *text));
    let main = main.or_else(|| some.iter().position(|column| column.kind == Kind::Link));
    let mut index = 0;
    some.retain(|column| {
        let (is_first, text) = (Some(index) == main, texts[index]);
        index += 1;
        match column.kind {
            Kind::Link => {
                links += usize::from(!is_first);
                is_first || column.way.contains('=') || links <= 2 && text
            }
            Kind::Picture => {
                pictures += 1;
                pictures == 1 || column.way.contains('=')
            }
            _ => true,
        }
    });
    if let Some(main) = some.iter().position(|column| column.kind == Kind::Link) {
        some[main].label.get_or_insert_with(|| "link".to_owned());
    }
    while some.len() > MOST_COLUMNS {
        let least = some.iter().enumerate().min_by_key(|(_, column)| column.cells.len());
        let Some((least, _)) = least else { break };
        some.remove(least);
    }
    *columns = some;
}

/// Names for the columns, each of them once.
fn names(columns: &[Column]) -> Vec<String> {
    let mut names: Vec<Option<String>> = columns.iter().map(named).collect();
    let is_free =
        |name: &str, names: &[Option<String>]| !names.iter().flatten().any(|known| known == name);
    // The text of the main link is usually the title.
    let main = columns.iter().find(|column| column.kind == Kind::Link);
    if let Some(main) = main
        && is_free("title", &names)
    {
        let title = columns.iter().position(|column| {
            column.kind == Kind::Text
                && !column.way.contains('=')
                && column.way.starts_with(&main.way)
        });
        if let Some(title) = title.filter(|title| names[*title].is_none()) {
            names[title] = Some("title".to_owned());
        }
    }
    for (column, name) in columns.iter().zip(&mut names) {
        name.get_or_insert_with(|| by_value(column).to_owned());
    }
    // Otherwise it is the first text that differs from row to row.
    if is_free("title", &names) {
        let is_title = |(column, name): (&Column, &Option<String>)| {
            name.as_deref() == Some("text")
                && 10 * column.differ() >= 9 * column.cells.len()
                && column.length() <= MOST_NAME
        };
        if let Some(title) = columns.iter().zip(&names).position(is_title) {
            names[title] = Some("title".to_owned());
        }
    }
    let mut known: HashMap<String, usize> = HashMap::new();
    let names = names.into_iter().flatten().map(|name| {
        let count = known.entry(name.to_lowercase()).or_default();
        *count += 1;
        if *count > 1 { format!("{name} {count}") } else { name }
    });
    names.collect()
}

/// What the page itself calls a column.
fn named(column: &Column) -> Option<String> {
    if let Some(label) = &column.label {
        return Some(label.clone());
    }
    let way = column.way.split('#').next().unwrap_or_default();
    if let Some((_, label)) = way.split_once('=') {
        return (!label.is_empty()).then(|| words::shorten(label, MOST_IN_LABEL));
    }
    if column.kind == Kind::Picture {
        return Some("picture".to_owned());
    }
    // The first one is the box of the record, or one of its boxes.
    let boxes = way.matches('/').count().clamp(1, 3);
    let steps: Vec<&str> = way.rsplit('/').take(boxes).filter(|step| !step.is_empty()).collect();
    let mut name = steps.iter().find_map(|step| {
        let meaning = step.split_once('[').map(|(_, meaning)| meaning.trim_end_matches(']'));
        meaning.map(spaced)
    });
    if name.is_none() {
        // The inner element says it better than the one around it.
        name = steps.iter().find_map(|step| {
            let (tag, class) = step.split_once('.').unwrap_or((step.split('~').next()?, ""));
            let by_tag = || match tag {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some("title".to_owned()),
                "time" => Some("date".to_owned()),
                "del" | "s" => Some("old price".to_owned()),
                _ => None,
            };
            by_class(class).or_else(by_tag)
        });
    }
    let mut name = name?;
    if ["old", "was", "original", "regular"].contains(&name.as_str())
        && column.cells.values().all(|cell| is_money(cell))
    {
        name = "old price".to_owned();
    }
    Some(if column.kind == Kind::Link { format!("{name} link") } else { name })
}

/// Reads a name out of a class such as `product-card__title` or `ProductCard_price__x7Kq2`.
fn by_class(class: &str) -> Option<String> {
    const KNOWN: &str = "\
        address amount author availability badge brand category city code color colour \
        comments company count country currency date description discount downloads \
        email id language license location name number phone points price rank rating \
        reviews salary score size sku status stock summary tags time title version \
        weight";
    // They say how something looks or what it is a part of.
    const PLAIN: &str = "\
        a auto block body bold border box btn button card cell center col column \
        container content css dark details div element entry field flex font footer \
        foreground full grid group grow header heading hidden icon image info inherit \
        inline inner item js label leading left light line link list main max medium \
        meta metadata min monochrome muted none outer p primary product relative right root rounded row sc \
        secondary section select semibold shrink small span strong sub text thin top \
        svelte tracking truncate underline value wrap wrapper";
    // What a tool puts behind the name so that it is there only once.
    let class = match class.rsplit_once("__") {
        Some((start, end)) if start.contains('_') && end.len() <= 8 && !is_word(end) => start,
        _ => class,
    };
    let words = spaced(class);
    let words: Vec<_> = words.split(' ').collect();
    if let Some(known) =
        words.iter().rev().find(|word| KNOWN.split(' ').any(|known| known == **word))
    {
        let has_old =
            words.iter().any(|word| matches!(*word, "old" | "was" | "original" | "regular"));
        return Some(if has_old { format!("old {known}") } else { (*known).to_owned() });
    }
    let left = words
        .iter()
        .rev()
        .find(|word| is_word(word) && PLAIN.split(' ').all(|plain| plain != **word));
    left.map(|word| (*word).to_owned())
}

/// Whether someone could have thought of this name, and not a program.
fn is_word(text: &str) -> bool {
    let is_vowel = |letter: char| "aeiouy".contains(letter);
    let mut gap = 0;
    text.len() > 2
        && text.chars().all(|letter| letter.is_ascii_lowercase())
        && text.chars().any(is_vowel)
        && text.chars().all(|letter| {
            gap = if is_vowel(letter) { 0 } else { gap + 1 };
            gap < 5
        })
}

/// The words of a name in small letters, such as `list price` for `listPrice`.
fn spaced(name: &str) -> String {
    let mut words = String::new();
    let mut was_small = false;
    for letter in name.chars() {
        if !letter.is_alphanumeric() {
            words.push(' ');
        } else {
            if letter.is_uppercase() && was_small {
                words.push(' ');
            }
            words.extend(letter.to_lowercase());
        }
        was_small = letter.is_lowercase();
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a column without a name probably is.
fn by_value(column: &Column) -> &'static str {
    if column.kind == Kind::Link {
        return "link";
    }
    let share = |is_it: fn(&str) -> bool| {
        5 * column.cells.values().filter(|cell| is_it(cell)).count() >= 4 * column.cells.len()
    };
    if share(is_money) {
        "price"
    } else if share(is_date) {
        "date"
    } else if share(is_number) {
        "number"
    } else {
        "text"
    }
}

fn is_money(text: &str) -> bool {
    const CODES: [&str; 14] = [
        "USD", "EUR", "GBP", "RON", "lei", "CHF", "JPY", "PLN", "SEK", "NOK", "DKK", "CZK", "HUF",
        "Kč",
    ];
    let has_sign = text.contains(['$', '€', '£', '¥', '₹', '₽', '₩', '₺', '₴', '₫', '฿']);
    text.chars().count() <= 30
        && text.contains(|letter: char| letter.is_ascii_digit())
        && (has_sign || CODES.iter().any(|code| text.contains(code)))
}

/// Such as 2026-12-26, with or without a time.
fn is_date(text: &str) -> bool {
    let day = text.get(..10).unwrap_or_default().split('-').map(str::len);
    day.eq([4, 2, 2]) && text.starts_with(|letter: char| letter.is_ascii_digit())
}

fn is_number(text: &str) -> bool {
    text.contains(|letter: char| letter.is_ascii_digit())
        && text.chars().all(|letter| letter.is_ascii_digit() || " .,-+%'".contains(letter))
}
