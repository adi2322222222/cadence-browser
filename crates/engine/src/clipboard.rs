//! Decides when a page may use the clipboard.

use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::time::{Duration, Instant};

use arboard::{Clipboard, ImageData};
use image::{ImageReader, Limits};
use servo::{ClipboardDelegate, StringRequest, WebView};

/// How long a page has to answer when the person pastes or copies something.
const TIME: Duration = Duration::from_secs(5);

/// The largest picture that can be copied, in pixels to a side. Without limits, a small file could
/// fill the whole memory.
const LONGEST_SIDE: u32 = 16_384;
/// How much memory reading a picture may take, in bytes.
const MOST_MEMORY: u64 = 512 << 20;

/// A picture that is ready for the clipboard. It is made of dots only, so nothing that the file says
/// about its place or its camera goes along.
pub struct CopiedPicture(ImageData<'static>);

impl CopiedPicture {
    /// Reads the file of a picture. That can take a while. Returns nothing if this is another kind of
    /// file, such as a drawing made of lines.
    pub fn read(file: &[u8]) -> Option<Self> {
        let mut limits = Limits::default();
        limits.max_image_width = Some(LONGEST_SIDE);
        limits.max_image_height = Some(LONGEST_SIDE);
        limits.max_alloc = Some(MOST_MEMORY);
        let mut reader = ImageReader::new(Cursor::new(file)).with_guessed_format().ok()?;
        reader.limits(limits);
        let picture = reader.decode().ok()?.into_rgba8();
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        Some(Self(ImageData { width, height, bytes: picture.into_raw().into() }))
    }

    /// Puts the picture into the clipboard. Returns whether that worked.
    pub fn copy(self) -> bool {
        with_clipboard_of_person(|board| board.set_picture(self.0))
            .inspect_err(|error| log::error!("can't copy a picture: {error}"))
            .is_ok()
    }
}

/// The text that the person copied, for the browser's own fields.
pub fn copied_text() -> Option<String> {
    with_clipboard_of_person(Board::get_text).ok().filter(|text| !text.is_empty())
}

/// The connection of one page to the clipboard. Without the limits, a hacked page could read
/// everything that the person copies anywhere, such as passwords.
#[derive(Default)]
pub struct PageClipboard {
    /// When the person last clicked or pressed a key in the page.
    acted: Cell<Option<Instant>>,
    /// When the person last asked to paste.
    pasted: Cell<Option<Instant>>,
    /// Whether the last of these was an agent and not the person.
    is_of_agent: Cell<bool>,
}

impl PageClipboard {
    pub fn person_acted(&self) {
        if self.is_of_agent.replace(false) {
            // The agent asked to paste its own text, and not what the person has copied.
            self.pasted.set(None);
        }
        self.acted.set(Some(Instant::now()));
    }

    pub fn person_pasted(&self) {
        self.pasted.set(Some(Instant::now()));
    }

    /// The same for an agent. It has a clipboard of its own, or it would hand what the person copied
    /// to a website, or replace it.
    pub fn agent_acted(&self) {
        if !self.is_of_agent.replace(true) {
            self.pasted.set(None);
        }
        self.acted.set(Some(Instant::now()));
    }

    /// Nothing that the page does from now on comes from a click or a key.
    pub fn forget(&self) {
        self.acted.set(None);
        self.pasted.set(None);
    }

    fn with_clipboard<T>(
        &self,
        work: impl FnOnce(&mut Board) -> Result<T, arboard::Error>,
    ) -> Result<T, arboard::Error> {
        if !self.is_of_agent.get() {
            return with_clipboard_of_person(work);
        }
        let open = || Board::Own(String::new());
        OF_AGENTS.with_borrow_mut(|board| work(board.get_or_insert_with(open)))
    }

    fn may_read(&self) -> bool {
        is_recent(&self.pasted)
    }

    fn may_write(&self) -> bool {
        is_recent(&self.acted)
    }
}

impl ClipboardDelegate for PageClipboard {
    fn clear(&self, _: WebView) {
        if self.may_write() {
            let _ = self.with_clipboard(Board::clear);
        }
    }

    fn get_text(&self, _: WebView, request: StringRequest) {
        if !self.may_read() {
            return request.failure("the person didn't paste".to_owned());
        }
        match self.with_clipboard(Board::get_text) {
            Ok(text) => request.success(text),
            Err(error) => request.failure(error.to_string()),
        }
    }

    fn set_text(&self, _: WebView, text: String) {
        if self.may_write()
            && let Err(error) = self.with_clipboard(|clipboard| clipboard.set_text(text))
        {
            log::error!("can't copy: {error}");
        }
    }
}

fn is_recent(time: &Cell<Option<Instant>>) -> bool {
    time.get().is_some_and(|time| time.elapsed() < TIME)
}

/// Where copied text goes.
enum Board {
    /// The clipboard of the computer, which every program shares.
    Shared(Clipboard),
    /// Only what agents do uses it.
    Own(String),
    Missing,
}

impl Board {
    fn open() -> Self {
        Clipboard::new().map_or(Self::Missing, Self::Shared)
    }

    fn clear(&mut self) -> Result<(), arboard::Error> {
        match self {
            Self::Shared(clipboard) => clipboard.clear(),
            Self::Own(text) => {
                text.clear();
                Ok(())
            }
            Self::Missing => Err(arboard::Error::ClipboardNotSupported),
        }
    }

    fn get_text(&mut self) -> Result<String, arboard::Error> {
        match self {
            Self::Shared(clipboard) => clipboard.get_text(),
            Self::Own(text) => Ok(text.clone()),
            Self::Missing => Err(arboard::Error::ClipboardNotSupported),
        }
    }

    fn set_picture(&mut self, picture: ImageData<'static>) -> Result<(), arboard::Error> {
        match self {
            Self::Shared(clipboard) => clipboard.set_image(picture),
            Self::Own(_) | Self::Missing => Err(arboard::Error::ClipboardNotSupported),
        }
    }

    fn set_text(&mut self, new: String) -> Result<(), arboard::Error> {
        match self {
            Self::Shared(clipboard) => clipboard.set_text(new),
            Self::Own(text) => {
                *text = new;
                Ok(())
            }
            Self::Missing => Err(arboard::Error::ClipboardNotSupported),
        }
    }
}

thread_local! {
    /// On Linux, what was copied is gone once this is dropped.
    static CLIPBOARD: RefCell<Option<Board>> = const { RefCell::new(None) };
    static OF_AGENTS: RefCell<Option<Board>> = const { RefCell::new(None) };
}

fn with_clipboard_of_person<T>(
    work: impl FnOnce(&mut Board) -> Result<T, arboard::Error>,
) -> Result<T, arboard::Error> {
    CLIPBOARD.with_borrow_mut(|board| work(board.get_or_insert_with(Board::open)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_never_uses_the_clipboard_of_the_person() {
        CLIPBOARD.set(Some(Board::Own("of the person".to_owned())));
        let page = PageClipboard::default();
        page.person_acted();
        page.person_pasted();
        page.agent_acted();
        assert!(!page.may_read());
        page.with_clipboard(|board| board.set_text("of the agent".to_owned())).unwrap();
        page.person_pasted();
        assert_eq!(page.with_clipboard(Board::get_text).unwrap(), "of the agent");
        page.person_acted();
        assert!(!page.may_read());
        assert_eq!(page.with_clipboard(Board::get_text).unwrap(), "of the person");
    }

    #[test]
    fn a_picture_is_read_within_limits() {
        let mut file = Vec::new();
        let picture = image::RgbImage::from_pixel(3, 2, image::Rgb([1, 2, 3]));
        picture.write_to(&mut Cursor::new(&mut file), image::ImageFormat::Png).unwrap();
        let read = CopiedPicture::read(&file).unwrap().0;
        assert_eq!((read.width, read.height), (3, 2));
        assert_eq!(read.bytes[..4], [1, 2, 3, 255]);
        assert!(CopiedPicture::read(b"<svg></svg>").is_none());
        // The width is right behind the name of the first part.
        file[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        assert!(CopiedPicture::read(&file).is_none());
    }

    #[test]
    fn a_page_uses_the_clipboard_only_when_the_person_does() {
        let page = PageClipboard::default();
        assert!(!page.may_read() && !page.may_write());
        page.person_acted();
        assert!(!page.may_read() && page.may_write());
        page.person_pasted();
        assert!(page.may_read());
        let earlier = Instant::now().checked_sub(TIME);
        page.acted.set(earlier);
        page.pasted.set(earlier);
        assert!(!page.may_read() && !page.may_write());
    }
}
