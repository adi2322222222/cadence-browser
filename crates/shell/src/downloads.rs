//! The files that the person wants to keep. The browser forgets this list when it closes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::{io, thread};

use hedgewren_core::{Url, site};
use hedgewren_engine::{Download, Errand, EventLoopWaker, Progress};

/// How a file is doing.
pub enum State {
    Arriving(Download),
    /// It is on its way to its folder. On another drive, that takes a while.
    Moving,
    Saved(PathBuf),
    Failed(&'static str),
}

/// Where a file goes.
#[derive(Clone, PartialEq)]
enum Place {
    /// The Downloads folder of this computer.
    Usual,
    /// Where the person says, once somebody asks them.
    Unknown,
    /// Somebody is asking them now.
    Asked,
    Chosen(PathBuf),
}

pub struct Item {
    number: usize,
    pub name: String,
    /// Where it comes from.
    pub address: Url,
    pub state: State,
    /// How to get it once more.
    pub again: Option<Box<Errand>>,
    /// Whether it is above the page. Files leave that place when someone has seen them there, but
    /// they stay on the list.
    pub is_new: bool,
    place: Place,
}

pub struct Downloads {
    items: Vec<Item>,
    next_number: usize,
    /// Reports the files that arrived in their folder.
    moved: Receiver<(usize, State)>,
    mover: Sender<(usize, State)>,
    waker: Box<dyn EventLoopWaker>,
}

const INCOMPLETE: &str = "The connection broke off or the disk is full.";
const MISSING: &str = "The website doesn't have it, or doesn't answer.";
const REFUSED: &str = "It belongs to ads or trackers, or to your home network, which websites \
                       should leave alone.";

impl Item {
    /// Whether the person still has to say where it goes.
    pub fn waits(&self) -> bool {
        matches!(self.place, Place::Unknown | Place::Asked)
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.state, State::Saved(_) | State::Failed(_))
    }

    /// Whether it is in the Downloads folder, and not where the person wanted it.
    pub fn is_in_usual_place(&self) -> bool {
        self.place == Place::Usual
    }
}

impl Downloads {
    /// `waker` has to make the browser call [`Downloads::work`] soon.
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        let (mover, moved) = channel();
        Self { items: Vec::new(), next_number: 0, moved, mover, waker }
    }

    /// Keeps a file. If it `asks`, the person says where. Otherwise it goes to the usual folder.
    pub fn save(&mut self, download: Download, asks: bool) {
        // The ones that are done make room for the new one.
        for item in &mut self.items {
            item.is_new &= !matches!(item.state, State::Saved(_));
        }
        self.items.push(Item {
            number: self.next_number,
            name: download.name(),
            address: download.address.clone(),
            again: download.again.clone(),
            state: State::Arriving(download),
            is_new: true,
            place: if asks { Place::Unknown } else { Place::Usual },
        });
        self.next_number += 1;
        self.work();
    }

    /// All files, the latest one last.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Takes a file off the list. If it is still arriving, that stops it.
    pub fn remove(&mut self, index: usize) {
        self.items.remove(index);
    }

    /// Takes a file away from above the page.
    pub fn put_away(&mut self, index: usize) {
        self.items[index].is_new = false;
    }

    /// Takes everything off the list that isn't on its way.
    pub fn clear(&mut self) {
        self.items.retain(|item| !item.is_finished());
    }

    /// Gets a file once more that didn't arrive.
    pub fn start_again(&mut self, index: usize, download: Download) {
        let item = &mut self.items[index];
        item.state = State::Arriving(download);
        item.is_new = true;
        self.work();
    }

    /// A file for which the person has to choose a place, and what it is called. Every one comes once.
    pub fn next_question(&mut self) -> Option<(usize, String)> {
        let is_ready = |item: &&mut Item| {
            let is_known = matches!(&item.state, State::Arriving(file) if file.is_answered());
            item.place == Place::Unknown && is_known
        };
        let item = self.items.iter_mut().find(is_ready)?;
        item.place = Place::Asked;
        Some((item.number, item.name.clone()))
    }

    /// Takes the answer to [`Downloads::next_question`]. Without a place, nobody wants the file.
    pub fn answer(&mut self, number: usize, place: Option<PathBuf>) {
        let Some(index) = self.items.iter().position(|item| item.number == number) else { return };
        match place {
            Some(place) => {
                if let Some(name) = place.file_name() {
                    self.items[index].name = name.to_string_lossy().into_owned();
                }
                self.items[index].place = Place::Chosen(place);
            }
            None => self.remove(index),
        }
        self.work();
    }

    /// How many files would be lost if the browser closed now.
    pub fn unfinished(&self) -> usize {
        self.items.iter().filter(|item| !item.is_finished()).count()
    }

    pub fn has_failures(&self) -> bool {
        self.items.iter().any(|item| item.is_new && matches!(item.state, State::Failed(_)))
    }

    /// Takes care of the files that are complete. Returns whether anything is different now.
    pub fn work(&mut self) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            let State::Arriving(download) = &item.state else { continue };
            if !matches!(item.place, Place::Chosen(_)) && item.name != download.name() {
                item.name = download.name();
                changed = true;
            }
            let next = match download.progress().0 {
                Progress::Complete if item.waits() => continue,
                Progress::Complete => State::Moving,
                Progress::Arriving => continue,
                Progress::Broken | Progress::Stopped => State::Failed(INCOMPLETE),
                Progress::Missing => State::Failed(MISSING),
                Progress::Refused => State::Failed(REFUSED),
            };
            changed = true;
            if let State::Arriving(download) = std::mem::replace(&mut item.state, next)
                && matches!(item.state, State::Moving)
            {
                let (number, mover) = (item.number, self.mover.clone());
                let (place, waker) = (item.place.clone(), self.waker.clone_box());
                thread::spawn(move || {
                    let _ = mover.send((number, keep(download, place)));
                    waker.wake();
                });
            }
        }
        for (number, state) in self.moved.try_iter() {
            if let Some(item) = self.items.iter_mut().find(|item| item.number == number) {
                if let State::Saved(place) = &state
                    && let Some(name) = place.file_name()
                {
                    // Another file may have had its name already.
                    item.name = name.to_string_lossy().into_owned();
                }
                item.state = state;
                changed = true;
            }
        }
        changed
    }
}

/// The folder for files if the person says nothing else. Linux knows it only if someone set it up.
pub fn usual_folder() -> Option<PathBuf> {
    dirs::download_dir().or_else(|| Some(dirs::home_dir()?.join("Downloads")))
}

fn keep(download: Download, place: Place) -> State {
    let (result, problem) = match place {
        Place::Chosen(place) => (
            download.keep_as(&place).map(|()| place),
            "Hedgewren can't write to the place that you chose.",
        ),
        _ => {
            let Some(folder) = usual_folder() else {
                return State::Failed("This computer has no Downloads folder.");
            };
            (download.keep(&folder), "Hedgewren can't write to the Downloads folder.")
        }
    };
    match result {
        Ok(place) => State::Saved(place),
        Err(error) => {
            eprintln!("hedgewren: can't save a file: {error}");
            State::Failed(problem)
        }
    }
}

/// Opens the folder that a file is in, with the file selected where that is possible.
pub fn show_in_folder(file: &Path) -> io::Result<()> {
    #[cfg(windows)]
    if file.exists() {
        use std::os::windows::process::CommandExt;
        // Explorer reads this in its own way. A name can't have quotation marks on Windows.
        let mut explorer = std::process::Command::new("explorer.exe");
        return explorer.raw_arg(format!("/select,\"{}\"", file.display())).spawn().map(drop);
    }
    open_file(file.parent().unwrap_or(file))
}

/// Opens a file or a folder with the program for it.
pub fn open_file(file: &Path) -> io::Result<()> {
    open::that_detached(file)
}

/// Whose website a file comes from, or `None` if a page made it up itself.
pub fn sender(address: &Url) -> Option<String> {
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
    use std::fs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::rules::Shield;

    struct Waker;

    impl EventLoopWaker for Waker {
        fn clone_box(&self) -> Box<dyn EventLoopWaker> {
            Box::new(Self)
        }

        fn wake(&self) {}
    }

    #[test]
    fn a_file_goes_where_the_person_says() {
        let folder = tempfile::tempdir().unwrap();
        // Files wait there until the person decides.
        hedgewren_gate::listen(folder.path(), Arc::new(Shield::default()), || {});
        let mut downloads = Downloads::new(Box::new(Waker));
        let file = |name: &str| {
            let address = Url::parse("https://news.example/today").unwrap();
            Download::of_page(address, name, b"some text").unwrap()
        };
        downloads.save(file("one.html"), true);
        downloads.save(file("two.html"), true);
        let (first, name) = downloads.next_question().unwrap();
        assert_eq!(name, "one.html");
        let (second, _) = downloads.next_question().unwrap();
        assert!(downloads.next_question().is_none(), "nobody asks twice");
        assert_eq!(downloads.unfinished(), 2);

        // They changed their mind about the second one.
        downloads.answer(second, None);
        assert_eq!(downloads.items().len(), 1);
        let place = folder.path().join("mine.html");
        downloads.answer(first, Some(place.clone()));
        let end = Instant::now() + Duration::from_secs(20);
        while downloads.unfinished() > 0 && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
            downloads.work();
        }
        let item = &downloads.items()[0];
        assert!(matches!(&item.state, State::Saved(path) if *path == place));
        assert_eq!((item.name.as_str(), item.is_in_usual_place()), ("mine.html", false));
        assert_eq!(fs::read(&place).unwrap(), b"some text");

        // The list is one thing, and the files are another.
        downloads.clear();
        assert!(downloads.items().is_empty() && place.exists());
    }

    #[test]
    fn a_file_that_a_page_made_comes_from_its_website() {
        let sender = |address: &str| sender(&Url::parse(address).unwrap());
        assert_eq!(sender("https://www.news.example/a.zip").as_deref(), Some("news.example"));
        assert_eq!(sender("blob:https://www.news.example/0a1b").as_deref(), Some("news.example"));
        assert_eq!(sender("data:text/plain,hi"), None);
    }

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
