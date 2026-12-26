//! Finds what repeats in a page, such as the products of a shop.
//!
//! Nobody tells what a list is, and hardly any page says it. So this compares the parts that stand
//! next to each other: what has the same shape again and again is a list, and `rows.rs` makes a table
//! of it.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::rows::{self, Record};
use crate::tables;
use crate::tree::{Element, Id, PAGE, Step, Tree, What};
use crate::words::{self, shows};
use crate::{Document, Table};

/// How many steps to take in the whole page. A website can write a file in which comparing takes for
/// ever.
const MOST_STEPS: usize = 4_000_000;
/// How much of a record says what its shape is.
const MOST_IN_RECORD: usize = 300;
const MOST_RECORDS: usize = 5_000;
/// How many lists of a page there are at most, the best ones first.
const MOST_LISTS: usize = 8;
/// A record with more letters than this counts no more than others.
const ENOUGH: usize = 300;
/// How many boxes around a list to look at for more of it.
const MOST_AROUND: usize = 4;
const MOST_NAME: usize = 80;

/// Something in a page that repeats.
#[derive(Clone, Debug)]
pub struct List {
    /// What the page calls it. This can be empty.
    pub name: String,
    /// What most of the records have, to find the same list in the next page.
    shape: HashSet<u64>,
    pub(crate) records: Vec<Record>,
    /// Where its records stand in the page, and how one of them begins.
    place: Place,
    /// How often each record is there.
    known: HashMap<u64, usize>,
    /// Whether it is probably a menu.
    pub is_menu: bool,
}

/// Where the records of a list stand, in a way that is the same in the next page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Place {
    /// What is around a record.
    around: u64,
    /// The name of the box of a record.
    tag: u64,
    /// If the records have no boxes of their own, the kind of what they begin with, and what kinds
    /// come after that.
    start: Option<u64>,
    kinds: HashSet<u64>,
}

impl List {
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Whether one of the records has this text. Capital letters don't matter.
    pub fn has(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let mut values = self.records.iter().flat_map(Record::texts);
        values.any(|value| value.to_lowercase().contains(&text))
    }

    /// Takes the records of another page, apart from those that are here already. Returns how many
    /// were new.
    pub fn add(&mut self, other: Self) -> usize {
        let before = self.records.len();
        let mut seen: HashMap<u64, usize> = HashMap::new();
        for record in other.records {
            let hash = record.hash();
            // Two things can really be the same, such as two rows of a table without links.
            let (seen, known) =
                (seen.entry(hash).or_default(), self.known.entry(hash).or_default());
            *seen += 1;
            if *seen > *known {
                *known += 1;
                self.records.push(record);
            }
        }
        self.records.len() - before
    }

    /// The records as a table.
    pub fn rows(&self) -> rows::Rows {
        rows::rows(&self.records)
    }
}

/// How much two shapes have in common, from 0 to 1.
fn likeness(one: &HashSet<u64>, other: &HashSet<u64>) -> f32 {
    let both = one.intersection(other).count();
    let all = one.len() + other.len() - both;
    if all == 0 { 0.0 } else { both as f32 / all as f32 }
}

/// How much less than the best list others can weigh.
const LEAST: f64 = 0.02;
/// Two parts with less in common than this are different things.
const ALIKE: f32 = 0.35;
/// The same for things in different places.
const VERY_ALIKE: f32 = 0.5;

pub fn lists(document: &Document) -> Vec<List> {
    let tree = &document.tree;
    let mut finder = Finder { tree, steps: 0, found: Vec::new(), titles: Vec::new() };
    finder.look();
    finder.join();
    let best = finder.best();
    best.iter()
        .map(|found| {
            let name = finder.name(found, &best);
            let mut list = match &found.table {
                Some(table) => from_table(document, table, name),
                None => read(document, name, found.shape.clone(), &found.records),
            };
            list.place = finder.place(found);
            list.is_menu =
                found.table.is_none() && (finder.is_beside(found) || found.shape.len() < 2);
            list
        })
        .filter(|list| !list.rows().columns.is_empty())
        .collect()
}

/// Finds what comes next of a list in another page, or in the same one after it loaded more.
pub fn rest_of(document: &Document, list: &List) -> Option<List> {
    let mut all = lists(document);
    let how_alike = |other: &List| {
        let likeness = likeness(&list.shape, &other.shape);
        let is_there = other.place.around == list.place.around;
        let least = if is_there { ALIKE } else { VERY_ALIKE };
        (likeness >= least).then_some((is_there, other.name == list.name, likeness))
    };
    let order = |one: &(bool, bool, f32), other: &(bool, bool, f32)| {
        (one.0, one.1).cmp(&(other.0, other.1)).then(one.2.total_cmp(&other.2))
    };
    let alike = all.iter().enumerate();
    let alike = alike.filter_map(|(index, other)| Some((index, how_alike(other)?)));
    let best = alike.max_by(|(_, one), (_, other)| order(one, other));
    if best.is_none_or(|(_, (is_there, ..))| !is_there) {
        // The last page often has only one or two records, which are no list on their own.
        let tree = &document.tree;
        let mut finder = Finder { tree, steps: 0, found: Vec::new(), titles: Vec::new() };
        let records = finder.few(list);
        if !records.is_empty() {
            let few = read(document, list.name.clone(), list.shape.clone(), &records);
            return Some(List { place: list.place.clone(), ..few });
        }
    }
    best.map(|(index, _)| all.swap_remove(index))
}

fn read(document: &Document, name: String, shape: HashSet<u64>, records: &[Vec<Id>]) -> List {
    let records = records.iter().take(MOST_RECORDS);
    List::new(name, shape, records.map(|parts| rows::read(document, parts)).collect())
}

impl List {
    fn new(name: String, shape: HashSet<u64>, records: Vec<Record>) -> Self {
        let records: Vec<_> = records.into_iter().filter(|record| !record.is_empty()).collect();
        let mut known = HashMap::new();
        records.iter().for_each(|record| *known.entry(record.hash()).or_default() += 1);
        Self { name, shape, records, place: Place::default(), known, is_menu: false }
    }
}

/// A table says itself what its columns are.
fn from_table(document: &Document, table: &tables::Grid, name: String) -> List {
    let head: Vec<String> = table.rows[0].iter().map(|cell| cell.text.clone()).collect();
    let shape = head.iter().map(|name| hash(&("column", name))).collect();
    let rows = table.rows[1..].iter();
    let records = rows.map(|row| rows::read_cells(document, &head, row)).collect();
    List::new(name, shape, records)
}

/// Something that repeats, before anyone read it.
#[derive(Clone, Default)]
struct Found {
    /// The box around it.
    around: Id,
    /// The parts of each record. Usually that is one box, but some pages put a title and a text next
    /// to each other for each of them.
    records: Vec<Vec<Id>>,
    shape: HashSet<u64>,
    /// How many letters it has, without the end of very long records.
    letters: usize,
    table: Option<tables::Grid>,
    /// Whether it is a part of another one.
    is_part: bool,
    /// Whether these are not records, but what each record of another list has: its title, its
    /// price, and so on.
    has_sections: bool,
    /// Only if the records have no boxes of their own.
    start: Option<u64>,
    kinds: HashSet<u64>,
}

struct Finder<'a> {
    tree: &'a Tree,
    steps: usize,
    found: Vec<Found>,
    titles: Vec<Id>,
}

/// A box in the page, as the finder sees it.
struct Part {
    id: Id,
    tag: u64,
    kind: u64,
    shape: HashSet<u64>,
    letters: usize,
}

impl Finder<'_> {
    /// Looks at every box in the page, and at what is in it.
    fn look(&mut self) {
        let tree = self.tree;
        let mut walk = tree.walk(PAGE);
        while let Some(step) = walk.next() {
            let Step::In(id) = step else { continue };
            let Some(element) = tree.element(id) else { continue };
            if !shows(element) {
                walk.leave_out(id);
                continue;
            }
            if words::level(element).is_some() {
                self.titles.push(id);
            }
            if element.name() == "table"
                && let Some(table) = tables::grid(tree, id).filter(tables::Grid::has_head)
            {
                self.add_table(id, table);
                walk.leave_out(id);
                continue;
            }
            if self.steps < MOST_STEPS {
                self.look_in(id);
            }
        }
    }

    fn add_table(&mut self, id: Id, table: tables::Grid) {
        let letters = table.rows[1..]
            .iter()
            .map(|row| row.iter().map(|cell| cell.text.len()).sum::<usize>().min(ENOUGH));
        let letters = letters.sum();
        let records = vec![vec![id]; table.rows.len() - 1];
        // Two of them with other columns have nothing in common.
        let shape = table.rows[0].iter().map(|cell| hash(&cell.text)).collect();
        let table = Some(table);
        self.found.push(Found { around: id, records, shape, letters, table, ..Found::default() });
    }

    /// Looks for something that repeats right in this box.
    fn look_in(&mut self, id: Id) {
        let elements =
            || self.tree.children(id).filter(|child| self.tree.element(*child).is_some());
        if elements().nth(1).is_none() {
            return;
        }
        let children: Vec<Id> = elements().take(MOST_RECORDS * 4).collect();
        let parts: Vec<_> = children.into_iter().filter_map(|child| self.part(child)).collect();
        if let Some(found) = sequence(id, &parts) {
            self.found.push(found);
            return;
        }
        let mut tags: Vec<u64> = Vec::new();
        for part in &parts {
            if !tags.contains(&part.tag) && tags.len() < 10 {
                tags.push(part.tag);
            }
        }
        for tag in tags {
            let same: Vec<_> = parts.iter().filter(|part| part.tag == tag).collect();
            let shape = typical(&same);
            let alike = same.into_iter().filter(|part| likeness(&part.shape, &shape) >= ALIKE);
            let alike: Vec<_> = alike.collect();
            if alike.len() < 2 {
                continue;
            }
            self.found.push(Found {
                around: id,
                letters: alike.iter().map(|part| part.letters.min(ENOUGH)).sum(),
                records: alike.iter().map(|part| vec![part.id]).collect(),
                shape,
                ..Found::default()
            });
        }
    }

    /// Describes a box, unless there is nothing to see in it.
    fn part(&mut self, id: Id) -> Option<Part> {
        let element = self.tree.element(id)?;
        if !shows(element) || rows::is_button(self.tree, id, element) {
            return None;
        }
        let (mut shape, mut letters) = (HashSet::new(), 0);
        // What is around the current place, beginning at this box, whose own name doesn't count.
        let mut path = vec![0_u64];
        let mut walk = self.tree.walk(id);
        walk.next();
        let mut steps = 0;
        while let Some(step) = walk.next() {
            steps += 1;
            if steps > MOST_IN_RECORD {
                break;
            }
            let here = *path.last().unwrap_or(&0);
            match step {
                Step::Out(out) if self.tree.element(out).is_some() => drop(path.pop()),
                Step::Out(_) => {}
                Step::In(inside) => match self.tree.what(inside) {
                    What::Text(text) => {
                        let count = text.trim().len();
                        if count > 0 {
                            shape.insert(here);
                            letters += count;
                        }
                    }
                    What::Element(element)
                        if !shows(element) || rows::is_button(self.tree, inside, element) =>
                    {
                        walk.leave_out(inside);
                    }
                    What::Element(element) => {
                        let next = hash(&(here, kind(element)));
                        if element.name() == "img" {
                            shape.insert(next);
                        }
                        path.push(next);
                    }
                    What::Other => {}
                },
            }
        }
        self.steps += steps;
        let tag = hash(&element.name());
        (!shape.is_empty()).then(|| Part { id, tag, kind: kind(element), shape, letters })
    }

    /// Puts together what belongs together, but is in several boxes, such as the rows of a grid.
    fn join(&mut self) {
        for _ in 0..MOST_AROUND {
            let mut places: HashMap<(Id, u64), Vec<usize>> = HashMap::new();
            for (index, found) in self.found.iter().enumerate() {
                if found.is_part || found.table.is_some() {
                    continue;
                }
                let (mut at, mut way) = (found.around, 0_u64);
                for _ in 0..MOST_AROUND {
                    let Some(parent) = self.tree.parent(at) else { break };
                    let Some(element) = self.tree.element(at) else { break };
                    way = hash(&(way, element.name()));
                    at = parent;
                    places.entry((at, way)).or_default().push(index);
                }
            }
            let mut places: Vec<_> = places.into_iter().filter(|(_, all)| all.len() > 1).collect();
            // The smallest box comes first.
            places.sort_by_key(|((around, _), all)| (std::cmp::Reverse(*around), all[0]));
            let mut has_joined = false;
            for ((around, _), all) in places {
                let all = all.into_iter().filter(|index| !self.found[*index].is_part);
                let all: Vec<_> = all.collect();
                let Some(first) = all.first() else { continue };
                let shape = self.found[*first].shape.clone();
                let alike = all.into_iter();
                let alike =
                    alike.filter(|index| likeness(&self.found[*index].shape, &shape) >= 0.5);
                let alike: Vec<_> = alike.collect();
                if alike.len() < 2 {
                    continue;
                }
                let mut whole = Found { around, shape, ..Found::default() };
                for index in &alike {
                    let part = &mut self.found[*index];
                    part.is_part = true;
                    whole.letters += part.letters;
                    whole.records.extend(part.records.iter().cloned());
                }
                whole.has_sections = self.has_sections(&alike);
                self.add_single_ones(&mut whole, &alike);
                self.found.push(whole);
                has_joined = true;
            }
            if !has_joined {
                break;
            }
        }
    }

    /// Whether the first ones of several boxes have more in common than those of the same box.
    fn has_sections(&mut self, groups: &[usize]) -> bool {
        const ENOUGH_TO_KNOW: usize = 10;
        let groups: Vec<Vec<Id>> = groups
            .iter()
            .map(|index| &self.found[*index].records)
            .map(|records| records.iter().flatten().copied().collect())
            .collect();
        let length = groups[0].len();
        let same = groups.iter().filter(|group| group.len() == length).count();
        if length > 12 || 5 * same < 4 * groups.len() {
            return false;
        }
        let groups = groups.iter().filter(|group| group.len() == length).take(ENOUGH_TO_KNOW);
        let shapes: Vec<Vec<Part>> = groups
            .map(|group| group.iter().filter_map(|id| self.part(*id)).collect::<Vec<_>>())
            .filter(|parts| parts.len() == length)
            .collect();
        // Two texts look alike whatever they say.
        if shapes.iter().flatten().all(|part| part.shape.len() < 2) {
            return true;
        }
        let average = |pairs: Vec<f32>| pairs.iter().sum::<f32>() / pairs.len().max(1) as f32;
        let in_box = shapes.iter().flat_map(|parts| parts.windows(2));
        let in_box = in_box.map(|pair| likeness(&pair[0].shape, &pair[1].shape)).collect();
        let across = shapes.windows(2).flat_map(|pair| pair[0].iter().zip(&pair[1]));
        let across = across.map(|(one, other)| likeness(&one.shape, &other.shape)).collect();
        average(across) - average(in_box) > 0.2
    }

    /// The last row of a grid often has only one record, which nobody could compare with others there.
    fn add_single_ones(&mut self, whole: &mut Found, parts: &[usize]) {
        let around: HashSet<Id> = parts.iter().map(|index| self.found[*index].around).collect();
        let Some(one) = around.iter().next().copied() else { return };
        // Only if the boxes stand side by side.
        if self.tree.parent(one) != Some(whole.around) {
            return;
        }
        let name = self.tree.element(one).map(Element::name);
        let others: Vec<Id> = self.tree.children(whole.around).collect();
        for other in others {
            if around.contains(&other) || self.tree.element(other).map(Element::name) != name {
                continue;
            }
            let children: Vec<Id> = self.tree.children(other).collect();
            for child in children {
                let Some(part) = self.part(child) else { continue };
                if likeness(&part.shape, &whole.shape) >= 0.5 {
                    whole.letters += part.letters.min(ENOUGH);
                    whole.records.push(vec![part.id]);
                }
            }
        }
        whole.records.sort();
    }

    fn place(&self, found: &Found) -> Place {
        let first = found.records.first().and_then(|parts| parts.first()).copied();
        let first = first.unwrap_or(PAGE);
        Place {
            around: self.around(first),
            tag: self.tree.element(first).map_or(0, |element| hash(&element.name())),
            start: found.start,
            kinds: found.kinds.clone(),
        }
    }

    /// What is around a box, a few levels up. The body often has classes that are different in every
    /// page.
    fn around(&self, id: Id) -> u64 {
        const LEVELS: usize = 5;
        let around = self.above(id).skip(1).filter_map(|id| self.tree.element(id));
        let around = around.take_while(|element| element.name() != "body").take(LEVELS);
        hash(&around.map(kind).collect::<Vec<_>>())
    }

    /// Records that look like those of a list from another page, however few there are.
    fn few(&mut self, list: &List) -> Vec<Vec<Id>> {
        let tree = self.tree;
        let place = &list.place;
        let mut records: Vec<Vec<Id>> = Vec::new();
        let mut goes_on = false;
        let mut walk = tree.walk(PAGE);
        while let Some(step) = walk.next() {
            let Step::In(id) = step else { continue };
            let Some(element) = tree.element(id) else { continue };
            if !shows(element) || self.steps >= MOST_STEPS {
                walk.leave_out(id);
                continue;
            }
            let kind = kind(element);
            let can_be = match place.start {
                Some(start) => kind == start || place.kinds.contains(&kind),
                None => hash(&element.name()) == place.tag,
            };
            if !can_be || self.around(id) != place.around {
                // Something else at the same place ends the record.
                goes_on &=
                    records.last().is_some_and(|last| tree.parent(last[0]) != tree.parent(id));
                continue;
            }
            match place.start {
                Some(start) if kind == start => {
                    records.push(vec![id]);
                    goes_on = true;
                }
                Some(_) => {
                    if let Some(last) = records.last_mut().filter(|_| goes_on) {
                        last.push(id);
                    }
                }
                None => {
                    let part = self.part(id);
                    if part.is_some_and(|part| likeness(&part.shape, &list.shape) >= VERY_ALIKE) {
                        records.push(vec![id]);
                    }
                }
            }
            walk.leave_out(id);
        }
        records
    }

    /// The lists that someone probably wants, the best one first.
    fn best(&self) -> Vec<Found> {
        let mut all: Vec<_> = self
            .found
            .iter()
            .filter(|found| !found.is_part)
            .filter(|found| found.records.len() >= if found.table.is_some() { 1 } else { 3 })
            .map(|found| (self.weight(found), found))
            .collect();
        all.sort_by(|(one, _), (other, _)| other.total_cmp(one));
        // Next to a real list, nobody wants to hear about the menus.
        let least = all.first().map_or(0.0, |(weight, _)| weight * LEAST);
        all.retain(|(weight, _)| *weight >= least);
        let mut best: Vec<Found> = Vec::new();
        // What each better list has, to leave out what is inside it or around it.
        let (mut inside, mut around) = (HashSet::new(), HashSet::new());
        for (_, found) in all {
            let is_known = found.records.iter().flatten().any(|part| {
                around.contains(part) || self.above(*part).any(|above| inside.contains(&above))
            });
            if is_known {
                continue;
            }
            for part in found.records.iter().flatten() {
                inside.insert(*part);
                around.extend(self.above(*part));
            }
            best.push(found.clone());
            if best.len() == MOST_LISTS {
                break;
            }
        }
        best
    }

    /// This box and all around it.
    fn above(&self, id: Id) -> impl Iterator<Item = Id> {
        const MOST: usize = 100;
        std::iter::successors(Some(id), |id| self.tree.parent(*id)).take(MOST)
    }

    /// Whether it is somewhere around the subject of the page.
    fn is_beside(&self, found: &Found) -> bool {
        let mut around = self.above(found.around).filter_map(|id| self.tree.element(id));
        around.any(|element| {
            words::is_menu(element) || matches!(element.name(), "header" | "footer" | "aside")
        })
    }

    /// How likely it is that someone wants this list.
    fn weight(&self, found: &Found) -> f64 {
        let count = found.records.len() as f64;
        let mut weight = found.letters as f64 * count.powf(0.25);
        // Links alone are often a menu, and cells are only a part of a row.
        if found.shape.len() < 2 {
            weight *= 0.3;
        }
        match found.letters / found.records.len() {
            // These are the numbers of pages.
            0..5 => weight *= 0.05,
            5..12 => weight *= 0.5,
            _ => {}
        }
        if found.has_sections {
            weight *= 0.1;
        }
        for id in self.above(found.around) {
            let Some(element) = self.tree.element(id) else { continue };
            if words::is_menu(element) {
                return weight * 0.03;
            }
            match element.name() {
                "header" | "footer" => return weight * 0.05,
                "aside" => return weight * 0.2,
                "main" | "article" => return weight * 2.0,
                _ => {}
            }
        }
        weight
    }

    /// The title above a list. The titles inside of other lists belong to their records.
    fn name(&self, found: &Found, all: &[Found]) -> String {
        if let Some(name) = found.table.as_ref().map(|table| &table.name)
            && !name.is_empty()
        {
            return words::shorten(name, MOST_NAME);
        }
        let first = found.records.first().and_then(|parts| parts.first()).copied().unwrap_or(PAGE);
        let named = self.tree.element(found.around).and_then(|around| around.get("aria-label"));
        if let Some(name) = named.filter(|name| !name.trim().is_empty()) {
            return words::shorten(name, MOST_NAME);
        }
        let inside: HashSet<Id> =
            all.iter().flat_map(|one| &one.records).flatten().copied().collect();
        let title = self.titles.iter().rev().filter(|title| **title < first);
        let title =
            title.into_iter().find(|title| !self.above(**title).any(|id| inside.contains(&id)));
        title.map(|title| words::line(self.tree, *title, MOST_NAME)).unwrap_or_default()
    }
}

/// Finds records that have no box of their own, such as a title and a text for each of them.
fn sequence(around: Id, parts: &[Part]) -> Option<Found> {
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for part in parts {
        *counts.entry(part.kind).or_default() += 1;
    }
    let first = parts.iter().find(|part| counts[&part.kind] >= 3)?;
    let count = counts[&first.kind];
    // Something else has to come about as often as this, or a few times as often.
    let is_next = |part: &&Part| {
        let times = counts[&part.kind];
        part.kind != first.kind && 2 * times >= count.max(5) && times <= 8 * count
    };
    let next = parts.iter().find(is_next)?;
    if next.tag == first.tag && likeness(&next.shape, &first.shape) >= ALIKE {
        // Only the colour of every other row is different.
        return None;
    }
    let starts: Vec<_> =
        parts.iter().enumerate().filter(|(_, part)| part.kind == first.kind).collect();
    let mut records = Vec::new();
    let mut known = HashSet::new();
    let mut most = 0;
    let mut letters = 0;
    for (index, (start, _)) in starts.iter().enumerate() {
        let end = starts.get(index + 1).map(|(end, _)| *end);
        let mut record = &parts[*start..end.unwrap_or(parts.len())];
        if end.is_none() {
            // What comes after the last one is something else.
            let length = record
                .iter()
                .take(most.max(1))
                .take_while(|part| known.contains(&part.kind) || part.kind == first.kind);
            record = &record[..length.count()];
        }
        most = most.max(record.len());
        known.extend(record.iter().map(|part| part.kind));
        letters += record.iter().map(|part| part.letters).sum::<usize>().min(ENOUGH);
        records.push(record.iter().map(|part| part.id).collect::<Vec<_>>());
    }
    // A text with a few titles is no list.
    let mut lengths: Vec<_> = records.iter().map(Vec::len).collect();
    lengths.sort_unstable();
    let usual = lengths[lengths.len() / 2];
    let alike = lengths.iter().filter(|length| length.abs_diff(usual) <= 1).count();
    if !(2..=12).contains(&usual) || 5 * alike < 4 * records.len() {
        return None;
    }
    // Each part of a record is a place of its own.
    let shape = parts.iter().filter(|part| known.contains(&part.kind));
    let shape = shape.flat_map(|part| part.shape.iter().map(|inner| hash(&(part.kind, inner))));
    let shape = shape.collect();
    let start = Some(first.kind);
    Some(Found { around, records, shape, letters, start, kinds: known, ..Found::default() })
}

/// What most of these have.
fn typical(parts: &[&Part]) -> HashSet<u64> {
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for one in parts.iter().flat_map(|part| &part.shape) {
        *counts.entry(*one).or_default() += 1;
    }
    let is_typical = |count: usize| 5 * count >= 2 * parts.len();
    counts.into_iter().filter(|(_, count)| is_typical(*count)).map(|(one, _)| one).collect()
}

/// What an element is, apart from what is in it.
fn kind(element: &Element) -> u64 {
    hash(&(element.name(), class(element)))
}

/// The first class that says what something is, and not in which state it is.
pub fn class(element: &Element) -> Option<&str> {
    const STATES: [&str; 14] = [
        "active",
        "current",
        "disabled",
        "even",
        "featured",
        "first",
        "highlighted",
        "hover",
        "last",
        "new",
        "odd",
        "open",
        "sale",
        "selected",
    ];
    let words = element.get("class")?.split_ascii_whitespace();
    words.into_iter().find(|word| {
        let state = word.rsplit(['-', '_']).next().unwrap_or(word);
        !STATES.contains(&state.to_ascii_lowercase().as_str())
            // Such as the number of the record itself.
            && !word.ends_with(|letter: char| letter.is_ascii_digit())
    })
}

pub fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Turns a grid into the plain table that `read_pages` shows.
impl From<tables::Grid> for Table {
    fn from(grid: tables::Grid) -> Self {
        let rows = grid.rows.into_iter();
        let rows = rows.map(|row| row.into_iter().map(|cell| cell.text).collect());
        Self { name: grid.name, rows: rows.collect() }
    }
}
