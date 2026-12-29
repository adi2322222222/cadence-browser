use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::mse::Source;

/// How many pictures of a film had to be shown so far. Websites choose the quality by it.
#[derive(Debug, Default)]
pub struct Counts {
    pub(crate) shown: AtomicU32,
    /// Too late to be shown.
    pub(crate) dropped: AtomicU32,
}

impl Counts {
    pub fn shown(&self) -> u32 {
        self.shown.load(Ordering::Relaxed)
    }

    pub fn dropped(&self) -> u32 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// What an element of a page knows about the player that it asks for. Servo's interface has no place
/// for it, but calls the maker of the player in the same thread.
#[derive(Clone, Default)]
pub struct Slip {
    /// The film that a website builds. Without one, the bytes come from the network.
    pub source: Option<Arc<Source>>,
    pub counts: Arc<Counts>,
}

thread_local! {
    static SLIP: RefCell<Option<Slip>> = const { RefCell::new(None) };
}

impl Slip {
    /// For the player that this thread makes next.
    pub fn leave(self) {
        SLIP.set(Some(self));
    }

    pub fn take() -> Self {
        SLIP.take().unwrap_or_default()
    }
}
