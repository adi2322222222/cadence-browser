//! Knows which tabs sleep. Their page process has ended, so they take almost no memory. The engine
//! still knows everything that it takes to load the page again.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use servo_base::id::WebViewId;

/// How many forms and files each tab is sending at the moment.
static SENDING: LazyLock<Mutex<HashMap<WebViewId, usize>>> = LazyLock::new(Mutex::default);

static TABS: LazyLock<Mutex<HashMap<WebViewId, State>>> = LazyLock::new(Mutex::default);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// The browser wants it to sleep.
    Asked,
    Asleep,
}

fn lock() -> MutexGuard<'static, HashMap<WebViewId, State>> {
    TABS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock_sending() -> MutexGuard<'static, HashMap<WebViewId, usize>> {
    SENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// For as long as this is there, its tab is sending something.
pub struct Sending(Option<WebViewId>);

impl Sending {
    pub fn new(tab: Option<WebViewId>) -> Self {
        if let Some(tab) = tab {
            *lock_sending().entry(tab).or_default() += 1;
        }
        Self(tab)
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        let Some(tab) = self.0 else { return };
        let mut sending = lock_sending();
        if let Some(count) = sending.get_mut(&tab) {
            *count -= 1;
            if *count == 0 {
                sending.remove(&tab);
            }
        }
    }
}

/// Whether this tab is sending something. If it fell asleep now, that would never arrive.
pub fn is_sending(tab: WebViewId) -> bool {
    lock_sending().contains_key(&tab)
}

/// Notes that this tab has to fall asleep. The next message to the engine about it does that.
pub fn send_to_sleep(tab: WebViewId) {
    lock().entry(tab).or_insert(State::Asked);
}

/// Whether the browser wants this tab to sleep now. This answers yes only once.
pub fn has_to_sleep(tab: WebViewId) -> bool {
    let mut tabs = lock();
    let has_to = tabs.get(&tab) == Some(&State::Asked);
    if has_to {
        tabs.remove(&tab);
    }
    has_to
}

/// Notes whether a tab sleeps.
pub fn note_sleep(tab: WebViewId, sleeps: bool) {
    let mut tabs = lock();
    if sleeps {
        tabs.insert(tab, State::Asleep);
    } else {
        tabs.remove(&tab);
    }
}

/// Whether this tab sleeps, or is about to.
pub fn sleeps(tab: WebViewId) -> bool {
    lock().contains_key(&tab)
}

#[cfg(test)]
mod tests {
    use servo_base::id::{PainterId, PipelineNamespace, TEST_NAMESPACE};

    use super::*;

    fn tab() -> WebViewId {
        PipelineNamespace::install(TEST_NAMESPACE);
        WebViewId::new(PainterId::next())
    }

    #[test]
    fn a_tab_is_asked_once_and_sleeps_until_it_wakes_up() {
        let tab = tab();
        assert!(!sleeps(tab) && !has_to_sleep(tab));
        send_to_sleep(tab);
        assert!(sleeps(tab));
        assert!(has_to_sleep(tab) && !has_to_sleep(tab));
        note_sleep(tab, true);
        send_to_sleep(tab);
        assert!(sleeps(tab) && !has_to_sleep(tab), "it already sleeps");
        note_sleep(tab, false);
        assert!(!sleeps(tab));
    }

    #[test]
    fn a_tab_sends_until_everything_is_gone() {
        let tab = tab();
        let (one, other) = (Sending::new(Some(tab)), Sending::new(Some(tab)));
        drop(Sending::new(None));
        drop(one);
        assert!(is_sending(tab));
        drop(other);
        assert!(!is_sending(tab));
    }
}
