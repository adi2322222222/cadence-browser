//! Turns a list in a page into rows, page after page.
//!
//! `crates/reader` finds the list and names its columns. This decides where the next part of it
//! comes from: a link to the next page, a button that loads more, or the end of the page, where some
//! websites add more as soon as someone scrolls there.

use std::collections::HashSet;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_agent::{Answer, CollectRows, Format, Which, page_block};
use hedgewren_core::Url;
use hedgewren_engine::Stay;
use hedgewren_reader::{Document, List, Rows};
use serde_json::Value;

use super::fetch::{Reader, Source};
use super::many::TOGETHER;
use super::queue::Queue;
use super::{ANSWERING, Done, QUIET, REACTING, Session, Stop, clean, shorten, shown};

/// How often to look whether the agent still wants an answer.
const TICK: Duration = Duration::from_millis(50);
/// How many rows are in the first answer if all of them have more letters than this, and how many
/// letters are in any answer.
const FIRST_ROWS: usize = 20;
const FEW_LETTERS: usize = 6_000;
const MOST_LETTERS: usize = 12_000;
/// How long a cell of a row can be in the answer. The file has all of it.
const MOST_IN_CELL: usize = 300;
/// How many buttons and how often scrolling can bring nothing new before this is the end.
const MOST_IN_VAIN: usize = 2;
/// How long to remember the rows, so that the agent can get the rest of them.
const KEPT: Duration = Duration::from_secs(10 * 60);

/// What came of a call.
pub struct Collected {
    /// What the agent wanted, and in which tab.
    wish: (String, CollectRows),
    since: Instant,
    address: Url,
    title: String,
    /// The number and the name of the list.
    number: usize,
    name: String,
    /// The other lists of the page: their numbers, names, columns and how many rows they have.
    others: Vec<(usize, String, Vec<String>, usize)>,
    rows: Rows,
    pages: usize,
    next: Next,
    /// Why it ended before the agent wanted that.
    problem: Option<String>,
}

/// How the list goes on.
enum Next {
    /// There is no more, as far as one can tell.
    End,
    /// In another page.
    Page(Url),
    /// In the same page, after a click or after scrolling.
    More,
}

/// Where the pages with the list come from.
trait Pages {
    fn go(&mut self, address: &Url) -> Done<Document>;

    /// Opens a page of which only the file is here.
    fn open(&mut self, address: &Url) -> Done<Document>;

    /// Whether the page is open in the engine, so that it can load more.
    fn is_open(&self) -> bool;

    /// The session that has the page open.
    fn session(&mut self) -> &mut Session;

    /// Lets the open page load more, by this button or by scrolling to its end.
    fn more(&mut self, button: Option<u32>, address: &Url) -> Done<Document> {
        let session = self.session();
        let later = session.page(move |page| match button {
            Some(number) => page.press_button(number),
            None => page.scroll_by_page("bottom"),
        })?;
        // A page that is busy with leaving can't answer any more. What comes then counts.
        match session.wait_for(&later, ANSWERING) {
            Err(Stop::Because(_)) if !session.known().is_stuck => {}
            result => drop(result?),
        }
        session.acts(REACTING);
        session.settle(QUIET)?;
        session.document(address)
    }

    /// Waits a moment longer for what `more` should bring. Returns nothing if that didn't come.
    fn later(&mut self, address: &Url) -> Done<Option<Document>> {
        let session = self.session();
        if !session.rest_until_news(session.patient_until)? {
            return Ok(None);
        }
        session.settle(QUIET)?;
        session.document(address).map(Some)
    }
}

/// The page of a tab or of a clean page that the agent has open.
struct Here<'a>(&'a mut Session);

impl Pages for Here<'_> {
    fn go(&mut self, address: &Url) -> Done<Document> {
        self.0.visit(address)?;
        let look = self.0.ask_there(|browser, seat| browser.agent_looks(seat))?;
        if look.failure.is_some() || look.has_crashed || look.message.is_some() {
            return Err(Stop::Look);
        }
        self.0.document(look.address.as_ref().unwrap_or(address))
    }

    fn open(&mut self, address: &Url) -> Done<Document> {
        self.go(address)
    }

    fn is_open(&self) -> bool {
        true
    }

    fn session(&mut self) -> &mut Session {
        self.0
    }
}

/// Pages that nobody has open.
struct Aside<'a> {
    reader: Reader<'a, ()>,
    wanted: &'a CollectRows,
    /// Whether the pages of this website show the list only with scripts.
    needs_engine: bool,
}

impl Pages for Aside<'_> {
    fn go(&mut self, address: &Url) -> Done<Document> {
        self.reader.close()?;
        self.reader.queue.add(address.clone());
        while let Some(job) = self.reader.queue.next() {
            let wanted = self.wanted;
            let source =
                self.reader.bring(&job, !self.needs_engine, |document| has_list(document, wanted));
            match source? {
                Source::Page(document) => {
                    self.reader.queue.finish(&job, ());
                    self.needs_engine = self.reader.is_open();
                    return Ok(document);
                }
                Source::Text(_) => {
                    return Err("This is no page with a list, but a text. Use read_pages.".into());
                }
                Source::Later => {}
                Source::GivesUp(why) => return Err(why.into()),
            }
        }
        Err("There was no time for this.".into())
    }

    fn open(&mut self, address: &Url) -> Done<Document> {
        self.reader.open(address)
    }

    fn is_open(&self) -> bool {
        self.reader.is_open()
    }

    fn session(&mut self) -> &mut Session {
        &mut self.reader.session
    }
}

/// Whether the file of a page has what the agent wants, so that the page doesn't have to open.
fn has_list(document: &Document, wanted: &CollectRows) -> bool {
    if !document.has_scripts() {
        return true;
    }
    let lists = document.lists();
    match &wanted.list {
        Some(which) => find(&lists, which).is_some(),
        None => lists.first().is_some_and(|list| !list.is_menu),
    }
}

/// Which of the lists the agent means.
fn find(lists: &[List], which: &Which) -> Option<usize> {
    match which {
        Which::Number(number) => number.checked_sub(1).filter(|index| *index < lists.len()),
        Which::Text(text) => {
            let text = text.to_lowercase();
            let is_named = |list: &List| list.name.to_lowercase().contains(&text);
            lists
                .iter()
                .position(is_named)
                .or_else(|| lists.iter().position(|list| list.has(&text)))
        }
    }
}

impl Session {
    /// Collects rows from the page that the agent has open.
    pub(super) fn collect_here(&mut self, wanted: &CollectRows) -> Done {
        let wish = (self.tab.to_string(), wanted.clone());
        if let Some(answer) = self.goes_on(&wish) {
            return answer;
        }
        self.settle(QUIET)?;
        let look = self.ask_there(|browser, seat| browser.agent_looks(seat))?;
        let Some(address) = look.address.filter(|_| look.failure.is_none() && !look.has_crashed)
        else {
            return Err(Stop::Look);
        };
        let first = self.document(&address)?;
        let (count, end) = (wanted.pages.0, Instant::now() + TOGETHER);
        let mut said = 0;
        let mut pages = Here(self);
        let collected = gather(&mut pages, first, &wish, end, |session, done, rows| {
            if done > said {
                said = done;
                session.says(done, count, progress(done, rows))?;
            }
            Ok(())
        });
        // The agent hasn't seen what is there now.
        self.known().seen = None;
        self.known().place.clear();
        let collected = collected?;
        self.deliver(collected)
    }

    /// Collects rows from pages that nobody has open.
    pub(super) fn collect_aside(&mut self, wanted: &CollectRows) -> Done {
        let wish = (String::new(), wanted.clone());
        if let Some(answer) = self.goes_on(&wish) {
            return answer;
        }
        let address = self.address(wanted.address.as_deref().unwrap_or_default())?;
        let most_open = self.ask(|browser, _| browser.most_open_to_read())?;
        let end = Instant::now() + TOGETHER;
        let queue = Queue::new(Vec::new(), 0, end, most_open);
        let side = Stay::new();
        let (sender, news) = channel::<(usize, usize)>();
        let collected = thread::scope(|scope| {
            let reader = Reader::new(self, &side, &queue);
            let (wish, address) = (&wish, &address);
            let worker = scope.spawn(move || {
                let mut pages = Aside { reader, wanted, needs_engine: false };
                let first = pages.go(address)?;
                gather(&mut pages, first, wish, end, |_, done, rows| {
                    send(&sender, (done, rows));
                    Ok(())
                })
            });
            let result = loop {
                let result = match news.recv_timeout(TICK) {
                    Ok((done, rows)) => self.says(done, wanted.pages.0, progress(done, rows)),
                    Err(RecvTimeoutError::Timeout) => self.still_welcome(),
                    Err(RecvTimeoutError::Disconnected) => break Ok(()),
                };
                if result.is_err() {
                    break result;
                }
            };
            // The scope ends once the other thread has noticed this.
            queue.stop();
            let collected = worker.join().unwrap_or_else(|_| Err("This didn't work.".into()));
            result.and(collected)
        });
        self.deliver(collected?)
    }

    /// The next rows of the last answer, if the agent asks for them and they are still here.
    fn goes_on(&mut self, wish: &(String, CollectRows)) -> Option<Done> {
        let from = wish.1.from_row?;
        let known = self.collected();
        let known = known.as_ref().filter(|known| known.since.elapsed() < KEPT)?;
        let plain = |wanted: &CollectRows| CollectRows { from_row: None, ..wanted.clone() };
        let is_same = known.wish.0 == wish.0 && plain(&known.wish.1) == plain(&wish.1);
        is_same.then(|| Ok(word(known, from, None, false)))
    }

    /// Writes all rows into a file if they don't fit into the answer, and words that.
    fn deliver(&mut self, collected: Collected) -> Done {
        let CollectRows { from_row, format, .. } = collected.wish.1;
        let rows = &collected.rows;
        let mut file = None;
        let is_long = format.is_some() || rows.rows.len() > FIRST_ROWS || self.agent.is_command;
        // An agent that works somewhere else asks for the rows part by part.
        if is_long && !self.agent.is_afar {
            let (kind, text) = match format.unwrap_or_default() {
                Format::Csv => ("csv", csv(rows)),
                Format::Json => ("json", json(rows)),
            };
            let mut files = self.agent.files.lock().unwrap_or_else(PoisonError::into_inner);
            file = Some(files.write("rows", kind, text.as_bytes()));
        }
        let file = file.map(|file| file.map(|place| place.display().to_string()));
        let answer = word(&collected, from_row.unwrap_or(1), file, self.agent.is_command);
        *self.collected() = Some(collected);
        Ok(answer)
    }

    fn collected(&self) -> MutexGuard<'_, Option<Collected>> {
        self.agent.collected.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn send<T>(sender: &Sender<T>, news: T) {
    // The one who listens may have given up already.
    let _ = sender.send(news);
}

fn progress(pages: usize, rows: usize) -> String {
    let pages = if pages == 1 { "one page".to_owned() } else { format!("{pages} pages") };
    format!("Collected {rows} rows from {pages}")
}

/// Goes from page to page until there are enough, or no more.
fn gather<P: Pages>(
    pages: &mut P,
    first: Document,
    wish: &(String, CollectRows),
    end: Instant,
    mut says: impl FnMut(&mut Session, usize, usize) -> Done<()>,
) -> Done<Collected> {
    let wanted = &wish.1;
    let mut lists = first.lists();
    let index = match &wanted.list {
        _ if lists.is_empty() => {
            return Err("This page has no list or table. Read it with read_pages or read_page. If \
                        the list opens only after a click, open the page with open_page, click, and \
                        use collect_rows with its tab."
                .into());
        }
        None => 0,
        Some(which) => find(&lists, which).ok_or_else(|| no_such_list(&lists))?,
    };
    let about = |(index, list): (usize, &List)| {
        let columns = list.rows().columns;
        (index + 1, clean(&list.name), columns, list.len())
    };
    let mut others: Vec<_> = lists.iter().enumerate().map(about).collect();
    let (number, name, ..) = others.remove(index);
    let mut list = lists.swap_remove(index);
    drop(lists);

    let (address, title) = (first.address().clone(), shorten(&first.title()));
    let mut known = HashSet::from([address.clone()]);
    let mut pressed = HashSet::new();
    let mut document = first;
    let (mut count, mut follows_links) = (1, false);
    // How many buttons were of no use, and how often scrolling wasn't.
    let mut in_vain = (0, 0);
    let mut problem = None;
    let next = loop {
        says(pages.session(), count, list.len())?;
        let link = document.next_page().filter(|address| !known.contains(address));
        let acts = pages.session().rights.acts;
        let button = document.buttons_for_more().into_iter().find(|button| match button {
            Some(number) => acts && in_vain.0 < MOST_IN_VAIN && !pressed.contains(number),
            None => true,
        });
        if count >= wanted.pages.0 {
            break match (link, button) {
                (Some(link), _) => Next::Page(link),
                (None, Some(_)) if !follows_links => Next::More,
                _ => Next::End,
            };
        }
        if Instant::now() >= end {
            problem = Some("There was no time for more.".to_owned());
            break link.map_or(Next::More, Next::Page);
        }
        let is_open = pages.is_open();
        let here = document.address().clone();
        let mut loads_more = false;
        let result = if let Some(link) = &link {
            known.insert(link.clone());
            follows_links = true;
            pages.go(link)
        } else if follows_links || !is_open && !document.has_scripts() {
            break Next::End;
        } else if !is_open {
            pages.open(&here)
        } else {
            loads_more = true;
            pages.more(button.flatten(), &here)
        };
        document = match result {
            Ok(document) => document,
            Err(Stop::Unwanted) if Instant::now() < end => return Err(Stop::Unwanted),
            Err(why) => {
                problem = Some(match why {
                    Stop::Because(why) => why,
                    Stop::Look => "The page needs you first. Look at it with read_page.".to_owned(),
                    Stop::Unwanted => "There was no time for more.".to_owned(),
                });
                break link.map_or(Next::End, Next::Page);
            }
        };
        let Some(same) = document.rest_of(&list) else { break Next::End };
        if link.is_none() && !is_open {
            // This is the same page, but now its scripts are at work too.
            if same.len() >= list.len() {
                list = same;
            }
            continue;
        }
        let mut new = list.add(same);
        while new == 0 && loads_more {
            let Some(later) = pages.later(&here)? else { break };
            new = later.rest_of(&list).map_or(0, |same| list.add(same));
            document = later;
        }
        if new > 0 {
            (count, in_vain) = (count + 1, (0, 0));
        } else if let Some(number) = button.flatten().filter(|_| link.is_none()) {
            // The same button could load more another time, but this one isn't for the list.
            pressed.insert(number);
            in_vain.0 += 1;
        } else {
            in_vain.1 += 1;
            if link.is_some() || in_vain.1 == MOST_IN_VAIN {
                break Next::End;
            }
        }
    };
    let rows = choose(list.rows(), &wanted.fields)?;
    Ok(Collected {
        wish: wish.clone(),
        since: Instant::now(),
        address,
        title,
        number,
        name,
        others,
        rows,
        pages: count,
        next,
        problem,
    })
}

fn no_such_list(lists: &[List]) -> String {
    let mut inside = String::new();
    for (index, list) in lists.iter().enumerate() {
        let columns = list.rows().columns;
        inside.push_str(&about(index + 1, &clean(&list.name), &columns, list.len()));
        inside.push('\n');
    }
    format!("The page has no such list. It has these:\n{}", page_block(inside.trim_end()))
}

/// Describes a list in one line.
fn about(number: usize, name: &str, columns: &[String], rows: usize) -> String {
    let name = if name.is_empty() { String::new() } else { format!(" \"{name}\"") };
    let columns = clean(&columns.join(", ")).replace('\n', " ");
    let columns: String = columns.chars().take(MOST_IN_CELL).collect();
    let rows = if rows == 1 { "one row".to_owned() } else { format!("{rows} rows") };
    format!("List {number}{name}, {rows}: {columns}")
}

/// Leaves only the columns that the agent wants, in its order.
fn choose(rows: Rows, fields: &[String]) -> Result<Rows, String> {
    if fields.is_empty() {
        return Ok(rows);
    }
    let place = |field: &String| {
        let field = field.trim().to_lowercase();
        rows.columns.iter().position(|column| column.to_lowercase() == field)
    };
    let places: Option<Vec<_>> = fields.iter().map(place).collect();
    let Some(places) = places else {
        let wrong = fields.iter().filter(|field| place(field).is_none());
        let wrong: Vec<_> = wrong.map(String::as_str).collect();
        return Err(format!(
            "There is no column {}. The list has these:\n{}",
            wrong.join(", "),
            page_block(&clean(&rows.columns.join(", ")))
        ));
    };
    let pick = |row: &Vec<String>| places.iter().map(|place| row[*place].clone()).collect();
    Ok(Rows {
        columns: pick(&rows.columns),
        rows: rows.rows.iter().map(pick).collect(),
        always: rows.always,
    })
}

/// Words the answer. `file` is where all rows are, or why they are in no file.
/// A command in a terminal has all rows in its file, so it gets none of them here.
fn word(
    collected: &Collected,
    from: usize,
    file: Option<Result<String, String>>,
    is_command: bool,
) -> Answer {
    let Collected { address, title, number, name, others, rows, pages, next, problem, .. } =
        collected;
    let is_json = collected.wish.1.format == Some(Format::Json);
    let count = rows.rows.len();
    let from = from.max(1);
    let mut inside = vec![format!("Address: {}", shown(address))];
    if !title.is_empty() {
        inside.push(format!("Title: {title}"));
    }
    inside.push(about(*number, name, &rows.columns, count));
    if !rows.always.is_empty() {
        inside.push(format!("The same in every row: {}", line(&rows.always)));
    }
    if !is_json {
        inside.push(line(&rows.columns));
    }
    let lines = rows.rows.iter().skip(from - 1).map(|row| match is_json {
        true => object(&rows.columns, row),
        false => line(row),
    });
    let lines: Vec<_> = lines.collect();
    let mut letters = 0;
    let has_few = || lines.iter().map(|line| line.chars().count()).sum::<usize>() <= FEW_LETTERS;
    let is_all = collected.wish.1.from_row.is_some() || has_few();
    let most = if is_all { usize::MAX } else { FIRST_ROWS };
    let lines = lines.into_iter().take(most).take_while(|line| {
        // At least one, so that the agent gets on.
        let is_first = letters == 0;
        letters += line.chars().count() + 1;
        is_first || letters <= MOST_LETTERS
    });
    let before = inside.len();
    inside.extend(lines);
    let last = from - 1 + inside.len() - before;
    let others =
        others.iter().map(|(number, name, columns, rows)| about(*number, name, columns, *rows));
    let others: Vec<_> = others.collect();
    if from == 1 && !others.is_empty() {
        inside.push("\nAlso in this page:".to_owned());
        inside.extend(others.iter().cloned());
    }
    if let Next::Page(next) = next {
        inside.push(format!("\nNext page: {}", shown(next)));
    }

    let mut parts = vec![page_block(&inside.join("\n"))];
    let pages = if *pages == 1 { "one page".to_owned() } else { format!("{pages} pages") };
    let is_whole = is_command || last == count && from == 1;
    parts.push(match (last < from, !is_whole) {
        (true, _) => format!("There are only {count} rows."),
        (_, true) => format!("Rows {from} to {last} of {count}, from {pages}."),
        (_, false) => format!("All {count} rows, from {pages}."),
    });
    match &file {
        Some(Ok(file)) => parts.push(format!(
            "All rows are in this file, which stays until you are done with Hedgewren: {file}"
        )),
        Some(Err(why)) => parts.push(why.clone()),
        None => {}
    }
    if last < count && !is_command {
        let start = if file.as_ref().is_some_and(Result::is_ok) {
            "If you can't open it, ask"
        } else {
            "Ask"
        };
        parts.push(format!("{start} for the next rows with from_row {}.", last + 1));
    }
    if let Some(problem) = problem {
        parts.push(format!("It ended early. {problem}"));
    }
    match next {
        // An agent that doesn't know this looks for more on its own.
        Next::End if problem.is_none() && last >= from => {
            parts.push("The list ends there.".to_owned());
        }
        Next::End => {}
        Next::Page(_) => parts.push(
            "The list goes on. Ask for more pages, or go on with the address of the next page."
                .to_owned(),
        ),
        Next::More => {
            parts.push("The page seems to have more. Ask for more pages to load it.".to_owned());
        }
    }
    if from == 1 && !others.is_empty() {
        parts.push("If you need another list of this page, choose it with list.".to_owned());
    }
    Answer { text: parts.join("\n"), file: file.and_then(Result::ok), ..Answer::default() }
}

/// A row in one line. Very long texts end early.
fn line(row: &[String]) -> String {
    let cell = |cell: &String| {
        let text = clean(cell).replace('\n', " ");
        match text.char_indices().nth(MOST_IN_CELL) {
            Some((end, _)) => format!("{}...", &text[..end]),
            None => text,
        }
    };
    row.iter().map(cell).collect::<Vec<_>>().join(" | ")
}

/// A row as JSON. Empty cells are left out.
fn object(columns: &[String], row: &[String]) -> String {
    let cells = columns.iter().zip(row).filter(|(_, cell)| !cell.is_empty());
    let cells = cells.map(|(name, cell)| {
        let text = |text: &str| Value::from(text).to_string();
        format!("{}: {}", text(name), text(cell))
    });
    format!("{{{}}}", cells.collect::<Vec<_>>().join(", "))
}

/// All rows as JSON, one in each line.
fn json(rows: &Rows) -> String {
    let lines: Vec<_> = rows.rows.iter().map(|row| object(&rows.columns, row)).collect();
    format!("[\n{}\n]\n", lines.join(",\n"))
}

/// All rows in the form that every program for tables reads.
fn csv(rows: &Rows) -> String {
    let line = |row: &Vec<String>| {
        let cells = row.iter().map(|cell| quoted(&harmless(cell)));
        cells.collect::<Vec<_>>().join(",") + "\n"
    };
    std::iter::once(&rows.columns).chain(&rows.rows).map(line).collect()
}

fn quoted(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

/// Programs such as Excel run a cell that begins like a formula, and a website could write one that
/// sends data away. With an apostrophe in front, it is a text.
fn harmless(cell: &str) -> String {
    let is_number = |text: &str| {
        text.trim_start().starts_with(|letter: char| {
            letter.is_ascii_digit() || matches!(letter, '.' | '$' | '€' | '£' | '¥')
        }) && !text.contains(['=', '(', '|', '!'])
    };
    let is_formula = match cell.chars().next() {
        Some('=' | '@' | '\t' | '\r') => true,
        Some('+' | '-') => !is_number(&cell[1..]) && cell.len() > 1,
        _ => false,
    };
    if is_formula { format!("'{cell}") } else { cell.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `count` owls, two of them with something special.
    fn rows(count: usize) -> Rows {
        let words = |row: &[&str]| row.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let mut rows = vec![words(&["Barn owl", "-5 °C"]), words(&["He said \"hu\", twice", ""])];
        rows.extend((3..=count).map(|number| words(&[&format!("Owl {number}"), "=1+1"])));
        Rows { columns: words(&["title", "price"]), rows, always: words(&["Buy"]) }
    }

    fn collected(wanted: CollectRows, next: Next) -> Collected {
        Collected {
            wish: (String::new(), wanted),
            since: Instant::now(),
            address: Url::parse("https://owls.example/").unwrap(),
            title: "Shop".to_owned(),
            number: 1,
            name: "Owls".to_owned(),
            others: vec![(2, "News".to_owned(), vec!["text".to_owned()], 5)],
            rows: rows(30),
            pages: 3,
            next,
            problem: None,
        }
    }

    fn wanted() -> CollectRows {
        let nothing = CollectRows {
            address: None,
            list: None,
            fields: Vec::new(),
            pages: Default::default(),
            format: None,
            from_row: None,
        };
        CollectRows { address: Some("owls.example".to_owned()), ..nothing }
    }

    #[test]
    fn a_file_has_everything_and_no_formulas() {
        let text = csv(&rows(30));
        let lines: Vec<_> = text.lines().collect();
        let start =
            ["title,price", "Barn owl,-5 °C", "\"He said \"\"hu\"\", twice\",", "Owl 3,'=1+1"];
        assert_eq!(lines[..4], start);
        assert_eq!(lines.len(), 31);
        for (cell, expected) in [
            ("=HYPERLINK(1)", "'=HYPERLINK(1)"),
            ("@SUM(1)", "'@SUM(1)"),
            ("+1-555", "+1-555"),
            ("-3.50 €", "-3.50 €"),
            ("-€3", "-€3"),
            ("-", "-"),
            ("+cmd|' /C calc'!A0", "'+cmd|' /C calc'!A0"),
            ("-1+cmd|' /C calc'!A0", "'-1+cmd|' /C calc'!A0"),
            ("a=b", "a=b"),
        ] {
            assert_eq!(harmless(cell), expected);
        }
        let parsed: Value = serde_json::from_str(&json(&rows(30))).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 30);
        assert_eq!(parsed[1], serde_json::json!({ "title": "He said \"hu\", twice" }));
        assert_eq!(parsed[2]["price"], "=1+1");
    }

    #[test]
    fn an_agent_gets_the_columns_that_it_wants() {
        let names =
            |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let chosen = choose(rows(30), &names(&[" Price", "title"])).unwrap();
        assert_eq!(chosen.columns, ["price", "title"]);
        assert_eq!(chosen.rows[0], ["-5 °C", "Barn owl"]);
        let error = choose(rows(30), &names(&["title", "colour"])).unwrap_err();
        assert!(error.starts_with("There is no column colour.") && error.contains("title, price"));
    }

    #[test]
    fn the_answer_says_where_the_rest_is() {
        let next = Url::parse("https://owls.example/?p=4").unwrap();
        let collected = collected(wanted(), Next::Page(next));
        let few = word(&collected, 1, Some(Ok("/files/rows-1.csv".to_owned())), false).text;
        assert!(few.contains("Owl 30 | =1+1\n") && !few.contains("from_row"), "{few}");
        assert!(few.contains("\nAll 30 rows, from 3 pages.\n"), "{few}");

        let collected = Collected { rows: rows(600), ..collected };
        let answer = word(&collected, 1, Some(Ok("/files/rows-1.csv".to_owned())), false);
        let lines: Vec<_> = answer.text.lines().collect();
        assert_eq!(
            lines[1..4],
            [
                "Address: https://owls.example/",
                "Title: Shop",
                "List 1 \"Owls\", 600 rows: title, price"
            ]
        );
        assert_eq!(
            lines[4..7],
            ["The same in every row: Buy", "title | price", "Barn owl | -5 °C"]
        );
        assert!(answer.text.contains("Owl 20 | =1+1\n") && !answer.text.contains("Owl 21"));
        assert!(answer.text.contains("Also in this page:\nList 2 \"News\", 5 rows: text\n"));
        // What the website decides stays between the marks.
        let end = lines.iter().position(|line| line.starts_with("</page")).unwrap();
        assert_eq!(lines[end - 1], "Next page: https://owls.example/?p=4");
        assert_eq!(lines[end + 1], "Rows 1 to 20 of 600, from 3 pages.");
        assert!(lines[end + 2].ends_with("/files/rows-1.csv"));
        assert_eq!(lines[end + 3], "If you can't open it, ask for the next rows with from_row 21.");
        assert!(lines[end + 4].starts_with("The list goes on."));

        let collected = Collected {
            wish: (String::new(), CollectRows { from_row: Some(21), ..wanted() }),
            next: Next::End,
            ..collected
        };
        let text = word(&collected, 21, None, false).text;
        assert!(text.contains("title | price\nOwl 21 | =1+1\n") && text.contains("Owl 600 |"));
        let end = "Rows 21 to 600 of 600, from 3 pages.\nThe list ends there.";
        assert!(text.ends_with(end), "{text}");
        assert!(word(&collected, 601, None, false).text.ends_with("There are only 600 rows."));

        let file = Some(Ok("/files/rows-1.csv".to_owned()));
        let text = word(&collected, 1, file, true).text;
        assert!(text.contains("\nAll 600 rows, from 3 pages.\n"), "{text}");
        assert!(text.contains("/files/rows-1.csv\n") && !text.contains("from_row"), "{text}");
    }
}
