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
}

impl PageClipboard {
    pub fn person_acted(&self) {
        self.acted.set(Some(Instant::now()));
    }

    pub fn person_pasted(&self) {
        self.pasted.set(Some(Instant::now()));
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
            let _ = with_clipboard(Clipboard::clear);
        }
    }

    fn get_text(&self, _: WebView, request: StringRequest) {
        if !self.may_read() {
            return request.failure("the person didn't paste".to_owned());
        }
        match with_clipboard(Clipboard::get_text) {
            Ok(text) => request.success(text),
            Err(error) => request.failure(error.to_string()),
        }
    }

    fn set_text(&self, _: WebView, text: String) {
        if self.may_write()
            && let Err(error) = with_clipboard(|clipboard| clipboard.set_text(text))
        {
            log::error!("can't copy: {error}");
        }
    }
}

fn is_recent(time: &Cell<Option<Instant>>) -> bool {
    time.get().is_some_and(|time| time.elapsed() < TIME)
}

fn with_clipboard<T>(
    work: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, arboard::Error> {
    // On Linux, what was copied is gone once this is dropped.
    thread_local!(static CLIPBOARD: RefCell<Option<Clipboard>> = RefCell::new(Clipboard::new().ok()));
    CLIPBOARD.with_borrow_mut(|clipboard| match clipboard {
        Some(clipboard) => work(clipboard),
        None => Err(arboard::Error::ClipboardNotSupported),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
