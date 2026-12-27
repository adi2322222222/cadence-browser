//! The tables of a page.

use crate::tree::{Id, Step, Tree};
use crate::words::{self, shows};

const MOST_ROWS: usize = 5_000;
const MOST_COLUMNS: usize = 100;
const MOST_IN_CELL: usize = 300;

/// A table that is there for what is in it, and not for the layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// What the page calls it, or the title above it.
    pub name: String,
    /// All of them have the same number of cells.
    pub rows: Vec<Vec<String>>,
}

/// All tables in a part of the page.
pub fn tables(tree: &Tree, root: Id) -> Vec<Table> {
    let mut found = Vec::new();
    let mut title = String::new();
    let mut walk = tree.walk(root);
    while let Some(step) = walk.next() {
        let Step::In(id) = step else { continue };
        let Some(element) = tree.element(id) else { continue };
        if !shows(element) {
            walk.leave_out(id);
        } else if words::level(element).is_some() {
            title = words::line(tree, id, MOST_IN_CELL);
        } else if element.name() == "table"
            && !["presentation", "none"].iter().any(|role| element.has("role", role))
            && let Some(mut table) = table(tree, id)
        {
            if table.name.is_empty() {
                table.name.clone_from(&title);
            }
            found.push(table);
            walk.leave_out(id);
        }
    }
    found
}

/// Reads a table. A cell that goes over several rows or columns counts in each of them. There is
/// nothing if this is no real table.
fn table(tree: &Tree, id: Id) -> Option<Table> {
    let mut table = Table::default();
    // How many more rows each column has the same cell for.
    let mut held: Vec<(usize, String)> = Vec::new();
    let mut walk = tree.walk(id);
    walk.next();
    while let Some(step) = walk.next() {
        let Step::In(id) = step else { continue };
        let Some(element) = tree.element(id) else { continue };
        match element.name() {
            // The real one is inside, and this is only the layout around it.
            "table" => return None,
            "caption" => {
                table.name = words::line(tree, id, MOST_IN_CELL);
                walk.leave_out(id);
            }
            "tr" if shows(element) && table.rows.len() < MOST_ROWS => {
                table.rows.push(row(tree, id, &mut held)?);
                walk.leave_out(id);
            }
            "tr" => walk.leave_out(id),
            _ if !shows(element) => walk.leave_out(id),
            _ => {}
        }
    }
    let columns = table.rows.iter().map(Vec::len).max()?;
    if columns < 2 {
        return None;
    }
    table.rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
    table.rows.iter_mut().for_each(|row| row.resize(columns, String::new()));
    (table.rows.len() > 1).then_some(table)
}

/// Reads a row, or returns nothing if there is another table in it.
fn row(tree: &Tree, id: Id, held: &mut Vec<(usize, String)>) -> Option<Vec<String>> {
    let mut row = Vec::new();
    let take_held = |row: &mut Vec<String>, held: &mut Vec<(usize, String)>| {
        while let Some((left, cell)) = held.get_mut(row.len()).filter(|(left, _)| *left > 0) {
            *left -= 1;
            row.push(cell.clone());
        }
    };
    for id in tree.children(id) {
        let Some(cell) = tree.element(id).filter(|cell| matches!(cell.name(), "td" | "th")) else {
            continue;
        };
        if has_table(tree, id) {
            return None;
        }
        take_held(&mut row, held);
        let times = |name: &str, most: usize| {
            cell.get(name).and_then(|times| times.trim().parse().ok()).unwrap_or(1).clamp(1, most)
        };
        let (rows, columns) = (times("rowspan", MOST_ROWS), times("colspan", MOST_COLUMNS));
        let text = if shows(cell) { words::line(tree, id, MOST_IN_CELL) } else { String::new() };
        for _ in 0..columns {
            if row.len() == MOST_COLUMNS {
                break;
            }
            if rows > 1 {
                if held.len() <= row.len() {
                    held.resize(row.len() + 1, (0, String::new()));
                }
                held[row.len()] = (rows - 1, text.clone());
            }
            row.push(text.clone());
        }
    }
    take_held(&mut row, held);
    Some(row)
}

fn has_table(tree: &Tree, id: Id) -> bool {
    const MOST_STEPS: usize = 1_000;
    let elements = tree.walk(id).take(MOST_STEPS).filter_map(|step| match step {
        Step::In(id) => tree.element(id),
        Step::Out(_) => None,
    });
    elements.into_iter().any(|element| element.name() == "table")
}
