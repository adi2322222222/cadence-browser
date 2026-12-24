//! What the browser gets or makes for the person, and that takes a while: a page as a file, and a
//! picture for the clipboard.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use hedgewren_core::Url;
use hedgewren_engine::{CopiedPicture, Download, EventLoopWaker, Later, Progress};

/// The largest file of a picture that can be copied.
const LARGEST_PICTURE: u64 = 50_000_000;
const NO_PICTURE: &str = "This image can't be copied. You can save it instead.";

pub struct Errands {
    /// Pages that are on their way out of their process, with their address and title.
    pages: Vec<(Later<String>, Url, String)>,
    /// Only the last picture that someone wanted to copy counts.
    picture: Option<Picture>,
    waker: Box<dyn EventLoopWaker>,
}

enum Picture {
    Arriving(Download),
    /// Another thread makes dots of it, because that can take a second.
    Opening(Receiver<Option<CopiedPicture>>),
}

/// What came of it.
pub enum Outcome {
    /// A page that is ready to be saved.
    Page(Download),
    /// The file at this address has to come from the website, because it isn't a page.
    Other(Url),
    /// Something that the person should know.
    Tell(&'static str),
}

impl Errands {
    /// `waker` has to make the browser call [`Errands::work`] soon.
    pub fn new(waker: Box<dyn EventLoopWaker>) -> Self {
        Self { pages: Vec::new(), picture: None, waker }
    }

    /// Makes a file of a page once its contents are here.
    pub fn save_page(&mut self, contents: Later<String>, address: Url, title: String) {
        self.pages.push((contents, address, title));
    }

    /// Copies a picture once it is here.
    pub fn copy_picture(&mut self, picture: Download) {
        self.picture = Some(Picture::Arriving(picture));
    }

    /// Goes on with everything, and returns what is done.
    pub fn work(&mut self) -> Vec<Outcome> {
        let mut done = Vec::new();
        self.pages.retain(|(contents, address, title)| {
            let Some(contents) = contents.take() else { return true };
            let page = contents.ok().filter(|text| !text.is_empty()).and_then(|text| {
                Download::of_page(address.clone(), &format!("{title}.html"), text.as_bytes())
            });
            done.push(page.map_or_else(|| Outcome::Other(address.clone()), Outcome::Page));
            false
        });
        match self.picture.take() {
            None => {}
            Some(Picture::Arriving(picture)) => match picture.progress().0 {
                Progress::Arriving => self.picture = Some(Picture::Arriving(picture)),
                Progress::Complete => {
                    let (sender, opened) = channel();
                    let waker = self.waker.clone_box();
                    thread::spawn(move || {
                        let file = picture.read(LARGEST_PICTURE).ok();
                        let _ = sender.send(file.and_then(|file| CopiedPicture::read(&file)));
                        waker.wake();
                    });
                    self.picture = Some(Picture::Opening(opened));
                }
                _ => done.push(Outcome::Tell(NO_PICTURE)),
            },
            Some(Picture::Opening(opened)) => match opened.try_recv() {
                Ok(picture) => {
                    let is_copied = picture.is_some_and(CopiedPicture::copy);
                    let text = if is_copied { "The image is copied." } else { NO_PICTURE };
                    done.push(Outcome::Tell(text));
                }
                Err(_) => self.picture = Some(Picture::Opening(opened)),
            },
        }
        done
    }
}
