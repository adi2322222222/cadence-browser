//! Decides when a page may use the clipboard.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use arboard::Clipboard;
use servo::{ClipboardDelegate, StringRequest, WebView};

/// How long a page has to answer when the person pastes or copies something.
const TIME: Duration = Duration::from_secs(5);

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

    fn with_clipboard<T>(
        &self,
        work: impl FnOnce(&mut Board) -> Result<T, arboard::Error>,
    ) -> Result<T, arboard::Error> {
        let (board, open): (_, fn() -> Board) = if self.is_of_agent.get() {
            (&OF_AGENTS, || Board::Own(String::new()))
        } else {
            (&CLIPBOARD, Board::open)
        };
        board.with_borrow_mut(|board| work(board.get_or_insert_with(open)))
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
