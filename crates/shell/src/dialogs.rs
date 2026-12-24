//! The windows of the computer in which someone chooses a file. Only one is open at a time.
//!
//! They come from Windows, so they know every folder and look the way people are used to. The browser
//! gets the files that the person chose there, and a page gets only those.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use hedgewren_engine::{EventLoopWaker, FilePicker};
use winit::window::Window;

use crate::downloads::usual_folder;

/// What the person chooses files for.
pub enum Purpose {
    /// Where to keep the file with this number.
    Save(usize),
    /// What to give to a page.
    Upload(FilePicker),
}

/// What one of these windows asks.
struct Question {
    title: String,
    /// The name that a file gets if the person doesn't change it. There is none if they choose files
    /// that are there already.
    name: Option<String>,
    /// The endings of the files that the page wants.
    endings: Vec<String>,
    takes_several: bool,
    takes_folder: bool,
}

/// The files that the person chose, or nothing if they changed their mind.
pub type Answer = Result<Vec<PathBuf>, Missing>;

/// This computer has no such window. That happens only on Linux.
pub struct Missing;

pub struct Dialogs {
    open: Option<(Purpose, Receiver<Answer>)>,
    waker: Box<dyn EventLoopWaker>,
}

impl Dialogs {
    /// `waker` has to make the browser call [`Dialogs::answer`] soon.
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        Self { open: None, waker }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Asks where the file with this number goes.
    pub fn ask_where(&mut self, window: &Window, number: usize, name: String) {
        let question = Question {
            title: "Save the file".to_owned(),
            name: Some(name),
            endings: Vec::new(),
            takes_several: false,
            takes_folder: false,
        };
        self.ask(window, Purpose::Save(number), question);
    }

    /// Asks which files a page may have. `site` is whose page it is.
    pub fn upload(&mut self, window: &Window, picker: FilePicker, site: &str) {
        // A page that asks twice gets no answer the second time.
        if self.is_open() {
            return;
        }
        let what = match (picker.select_directory(), picker.allow_select_multiple()) {
            (true, _) => "a folder",
            (false, true) => "files",
            (false, false) => "a file",
        };
        let patterns = picker.filter_patterns().iter();
        let question = Question {
            title: format!("Choose {what} for {site}"),
            name: None,
            endings: patterns
                .map(|pattern| pattern.0.clone())
                .filter(|end| is_ending(end))
                .collect(),
            takes_several: picker.allow_select_multiple(),
            takes_folder: picker.select_directory(),
        };
        self.ask(window, Purpose::Upload(picker), question);
    }

    fn ask(&mut self, window: &Window, purpose: Purpose, question: Question) {
        let (sender, answer) = channel();
        let waker = self.waker.clone_box();
        let ask = question.prepare(window);
        // It stays open for as long as the person likes, and the pages go on in the meantime.
        thread::spawn(move || {
            let _ = sender.send(ask());
            waker.wake();
        });
        self.open = Some((purpose, answer));
    }

    /// What the person chose, once they did.
    pub fn answer(&mut self) -> Option<(Purpose, Answer)> {
        let answer = match self.open.as_ref()?.1.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Ok(Vec::new()),
        };
        self.open.take().map(|(purpose, _)| (purpose, answer))
    }
}

/// Whether this can be the ending of a name. A page chooses it.
fn is_ending(text: &str) -> bool {
    (1..=16).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(windows)]
impl Question {
    /// Makes everything ready for the window, which has to be opened in a thread of its own.
    fn prepare(self, window: &Window) -> impl FnOnce() -> Answer + Send + 'static {
        // The person can't use the window of the browser until they answered.
        let mut dialog = rfd::FileDialog::new().set_title(&self.title).set_parent(window);
        let ending = self.name.as_deref().and_then(|name| name.rsplit_once('.'));
        if let Some((_, ending)) = ending.filter(|(_, ending)| is_ending(ending)) {
            // Without this, a name that the person types would have no ending.
            dialog = dialog.add_filter(format!("{} file", ending.to_uppercase()), &[ending]);
        }
        if !self.endings.is_empty() {
            dialog = dialog.add_filter("Files for this page", &self.endings);
        }
        dialog = dialog.add_filter("All files", &["*"]);
        if let Some(name) = &self.name {
            dialog = dialog.set_file_name(name);
            if let Some(folder) = usual_folder() {
                dialog = dialog.set_directory(folder);
            }
        }
        move || {
            let one = |file: Option<PathBuf>| file.into_iter().collect();
            Ok(match self {
                Self { name: Some(_), .. } => one(dialog.save_file()),
                Self { takes_folder: true, .. } => one(dialog.pick_folder()),
                Self { takes_several: true, .. } => dialog.pick_files().unwrap_or_default(),
                _ => one(dialog.pick_file()),
            })
        }
    }
}

#[cfg(not(windows))]
impl Question {
    /// Linux has no window of its own for this, but many computers have a program that shows one.
    fn prepare(self, _: &Window) -> impl FnOnce() -> Answer + Send + 'static {
        let mut program = std::process::Command::new("zenity");
        program.args(["--file-selection", "--separator=\n"]).arg(format!("--title={}", self.title));
        if let Some(name) = &self.name {
            let place = usual_folder().unwrap_or_default().join(name);
            program.arg("--save").arg("--filename").arg(place);
        }
        if self.takes_several {
            program.arg("--multiple");
        }
        if self.takes_folder {
            program.arg("--directory");
        }
        if !self.endings.is_empty() {
            let endings: Vec<_> = self.endings.iter().map(|ending| format!("*.{ending}")).collect();
            program.arg(format!("--file-filter=Files for this page | {}", endings.join(" ")));
            program.arg("--file-filter=All files | *");
        }
        move || {
            let output = program.output().map_err(|_| Missing)?;
            let files = String::from_utf8_lossy(&output.stdout).into_owned();
            Ok(files.lines().filter(|file| !file.is_empty()).map(PathBuf::from).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_can_ask_only_for_real_endings() {
        assert!(is_ending("png") && is_ending("7z"));
        for text in ["", "*", "*;*", "p g", "../x", "png | *", &"a".repeat(17)] {
            assert!(!is_ending(text), "{text}");
        }
    }
}
