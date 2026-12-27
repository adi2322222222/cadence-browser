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

/// A table with everything that its cells have.
#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
    /// How many cells with a name the first row has.
    heads: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub text: String,
    /// There is none if the row has too few cells.
    pub id: Option<Id>,
    is_head: bool,
}

impl Grid {
    /// Whether the first row says what is in the columns.
    pub fn has_head(&self) -> bool {
        self.rows.len() > 1 && self.heads > 1 && 3 * self.heads >= 2 * self.rows[0].len()
    }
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
            && let Some(table) = grid(tree, id)
        {
            let mut table = Table::from(table);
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
pub fn grid(tree: &Tree, id: Id) -> Option<Grid> {
    let mut table = Grid::default();
    // How many more rows each column has the same cell for.
    let mut held: Vec<(usize, Cell)> = Vec::new();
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
    table.rows.retain(|row| row.iter().any(|cell| !cell.text.is_empty()));
    table.rows.iter_mut().for_each(|row| row.resize(columns, Cell::default()));
    let is_named = |cell: &&Cell| cell.is_head && !cell.text.is_empty();
    table.heads = table.rows.first()?.iter().filter(is_named).count();
    (table.rows.len() > 1).then_some(table)
}

/// Reads a row, or returns nothing if there is another table in it.
fn row(tree: &Tree, id: Id, held: &mut Vec<(usize, Cell)>) -> Option<Vec<Cell>> {
    let mut row = Vec::new();
    let take_held = |row: &mut Vec<Cell>, held: &mut Vec<(usize, Cell)>| {
        while let Some((left, cell)) = held.get_mut(row.len()).filter(|(left, _)| *left > 0) {
            *left -= 1;
            row.push(cell.clone());
        }
    };
    let head = tree.parent(id).and_then(|parent| tree.element(parent));
    let in_head = head.is_some_and(|parent| parent.name() == "thead");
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
        let is_head = cell.name() == "th" || in_head;
        let text = if shows(cell) { words::line(tree, id, MOST_IN_CELL) } else { String::new() };
        let cell = Cell { text, id: Some(id), is_head };
        for _ in 0..columns {
            if row.len() == MOST_COLUMNS {
                break;
            }
            if rows > 1 {
                if held.len() <= row.len() {
                    held.resize(row.len() + 1, (0, Cell::default()));
                }
                held[row.len()] = (rows - 1, cell.clone());
            }
            row.push(cell.clone());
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
