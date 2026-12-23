//! The files that the person wants to keep. The browser forgets this list when it closes.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use hedgewren_core::site;
use hedgewren_engine::{Download, EventLoopWaker, Progress};

/// How a file is doing.
pub enum State {
    Arriving(Download),
    /// It is on its way to the Downloads folder. On another drive, that takes a while.
    Moving,
    Saved(PathBuf),
    Failed(&'static str),
}

pub struct Item {
    number: usize,
    pub name: String,
    pub state: State,
}

pub struct Downloads {
    items: Vec<Item>,
    next_number: usize,
    /// Reports the files that arrived in the Downloads folder.
    moved: Receiver<(usize, State)>,
    mover: Sender<(usize, State)>,
    waker: Box<dyn EventLoopWaker>,
}

pub const INCOMPLETE: &str = "The connection broke off or the disk is full.";

impl Downloads {
    /// `waker` has to make the browser call [`Downloads::work`] soon.
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let (mover, moved) = channel();
        Self { items: Vec::new(), next_number: 0, moved, mover, waker }
    }

    pub fn save(&mut self, download: Download) {
        let name = download.name.clone();
        self.items.push(Item { number: self.next_number, name, state: State::Arriving(download) });
        self.next_number += 1;
        self.work();
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Takes a file off the list. If it is still arriving, that stops it.
    pub fn remove(&mut self, index: usize) {
        self.items.remove(index);
    }

    /// How many files would be lost if the browser closed now.
    pub fn unfinished(&self) -> usize {
        let is_unfinished = |item: &&Item| matches!(item.state, State::Arriving(_) | State::Moving);
        self.items.iter().filter(is_unfinished).count()
    }

    pub fn has_failures(&self) -> bool {
        self.items.iter().any(|item| matches!(item.state, State::Failed(_)))
    }

    /// Takes care of the files that are complete. Returns whether anything is different now.
    pub fn work(&mut self) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            let State::Arriving(download) = &item.state else { continue };
            let next = match download.progress().0 {
                Progress::Arriving => continue,
                Progress::Complete => State::Moving,
                Progress::Broken | Progress::Stopped => State::Failed(INCOMPLETE),
            };
            changed = true;
            if let State::Arriving(download) = std::mem::replace(&mut item.state, next)
                && matches!(item.state, State::Moving)
            {
                let (number, mover) = (item.number, self.mover.clone());
                let waker = self.waker.clone_box();
                thread::spawn(move || {
                    let _ = mover.send((number, keep(download)));
                    waker.wake();
                });
            }
        }
        for (number, state) in self.moved.try_iter() {
            if let Some(item) = self.items.iter_mut().find(|item| item.number == number) {
                item.state = state;
                changed = true;
            }
        }
        changed
    }
}

fn keep(download: Download) -> State {
    // Linux knows this folder only if someone set it up.
    let folder = dirs::download_dir().or_else(|| Some(dirs::home_dir()?.join("Downloads")));
    let Some(folder) = folder else {
        return State::Failed("This computer has no Downloads folder.");
    };
    match download.keep(&folder) {
        Ok(place) => State::Saved(place),
        Err(error) => {
            eprintln!("hedgewren: can't save a file: {error}");
            State::Failed("Hedgewren can't write to the Downloads folder.")
        }
    }
}

/// Whose website a file comes from, or `None` if a page made it up itself.
pub fn sender(download: &Download) -> Option<String> {
    let address = &download.address;
    let site_of = |address| site(address).map(str::to_owned);
    match address.scheme() {
        "blob" => site_of(&address.path().parse().ok()?),
        _ => site_of(address),
    }
}

/// A file size in the unit that people would use.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut size = bytes as f64 / 1000.0;
    let mut unit = 0;
    while size >= 999.5 && unit + 1 < UNITS.len() {
        size /= 1000.0;
        unit += 1;
    }
    let digits = usize::from(size < 10.0);
    format!("{size:.digits$} {}", UNITS[unit])
}

/// Shortens a long name in the middle, because its ending says what kind of file it is.
pub fn short(name: &str) -> String {
    const START: usize = 30;
    const END: usize = 18;
    let letters: Vec<char> = name.chars().collect();
    if letters.len() <= START + END + 1 {
        return name.to_owned();
    }
    let start: String = letters[..START].iter().collect();
    let end: String = letters[letters.len() - END..].iter().collect();
    format!("{start}…{end}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_easy_to_read() {
        let cases = [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1000, "1.0 KB"),
            (9_940, "9.9 KB"),
            (52_300, "52 KB"),
            (999_600, "1.0 MB"),
            (2_400_000_000, "2.4 GB"),
        ];
        for (bytes, text) in cases {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn a_long_name_keeps_its_ending() {
        assert_eq!(short("report.pdf"), "report.pdf");
        let name = short(&format!("{}.pdf.exe", "a".repeat(200)));
        assert!(name.chars().count() == 49 && name.ends_with(".pdf.exe"), "{name}");
    }
}
