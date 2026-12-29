//! Lets the page of a tab sleep that nobody looks at. Its process ends then, and with it goes nearly
//! all of its memory. Once someone looks at the tab again, the page loads again and is where it was.

use std::cell::Cell;
use std::rc::Rc;

use servo::{JSValue, WebView};

use crate::{Page, PageEvent};

/// Tells how far the page is scrolled, or nothing if the person changed something in it that would be
/// lost. What they typed counts too, but the [`Page`] itself knows about that.
const LOOK: &str = include_str!("sleep.js");

/// What a page has to keep in mind for its sleep.
#[derive(Default)]
pub(crate) struct Sleep {
    /// Whether the person wrote something in the page that is open now.
    pub typed: Cell<bool>,
    /// Whether anyone pressed a key or a button in it. Websites fill in fields by themselves too, and
    /// those would be the same after the next load.
    pub touched: Cell<bool>,
    /// How far the page was scrolled when it fell asleep, until it is there again.
    place: Cell<Option<[f64; 2]>>,
}

impl Sleep {
    /// Another page is on its way.
    pub fn starts(&self) {
        self.typed.set(false);
        self.touched.set(false);
    }

    /// The page is there. If it slept, it goes back to where it was, unless someone was faster.
    pub fn is_complete(&self, view: &WebView) {
        if let Some([x, y]) = self.place.take() {
            let script = format!("scrollX || scrollY || scrollTo({x}, {y}), 0");
            view.evaluate_javascript(script, |_| ());
        }
    }
}

impl Page {
    /// Lets the page sleep, unless that would lose something. It wakes up with [`Page::show`].
    /// [`PageEvent::FellAsleep`] tells when it sleeps.
    pub fn fall_asleep(&self) {
        // Who listens to a page doesn't have to look at it.
        if self.sleeps()
            || self.is_loading()
            || self.is_sounding()
            || self.listener().sleep.typed.get()
        {
            return;
        }
        let (view, listener) = (self.view().clone(), Rc::downgrade(self.listener()));
        let address = view.url();
        let look = format!("({LOOK})({})", self.listener().sleep.touched.get());
        self.view().evaluate_javascript(look, move |result| {
            let Some(listener) = listener.upgrade() else { return };
            let Ok(JSValue::Array(place)) = result else { return };
            let [JSValue::Number(x), JSValue::Number(y)] = place[..] else { return };
            // Someone may have come back in the meantime, or the page went somewhere else.
            let is_sending = hedgewren_gate::is_sending(view.id());
            if view.focused() || view.url() != address || listener.sleep.typed.get() || is_sending {
                return;
            }
            listener.sleep.place.set(Some([x, y]).filter(|place| *place != [0.0; 2]));
            hedgewren_gate::send_to_sleep(view.id());
            // Servo has no message for this. The constellation sees that the tab has to sleep.
            view.clear_session_history();
            listener.push(PageEvent::FellAsleep);
        });
    }

    pub fn sleeps(&self) -> bool {
        hedgewren_gate::sleeps(self.view().id())
    }
}
