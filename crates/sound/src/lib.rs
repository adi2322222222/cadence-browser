//! Brings the sound of pages to the loudspeakers.
//!
//! A page process has no way to the loudspeakers, so it hands its sound to the browser ([`page`]). The
//! browser mixes everything and knows which tab it comes from ([`mixer`]).

mod device;
pub mod mixer;
pub mod page;

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use servo_base::generic_channel::{GenericReceiver, GenericSender, channel};

/// Left and right.
pub type Frame = [f32; 2];

/// How many frames make a second.
pub const RATE: u32 = 48_000;

/// How many frames fit into a message.
const MOST_AT_ONCE: usize = 2048;
/// How many frames of one line can wait: a second.
const MOST_WAITING: usize = RATE as usize;
/// How many lines a page process can have. Whoever opens more doesn't get heard.
const MOST_LINES: usize = 64;

/// What a page process asks for. Every player has a line of its own.
#[derive(Debug, Deserialize, Serialize)]
pub enum Order {
    /// The page is Servo's name for it, in two numbers.
    Open {
        line: u32,
        page: (u32, u32),
    },
    Write {
        line: u32,
        frames: Vec<Frame>,
    },
    Play {
        line: u32,
        play: bool,
    },
    /// Throws away what waits. `turn` comes back with the answers after that.
    Clear {
        line: u32,
        turn: u32,
    },
    /// Asks how much people have heard.
    Ask {
        line: u32,
    },
    Close {
        line: u32,
    },
}

/// How many frames of a line people have heard since it was cleared.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub line: u32,
    pub turn: u32,
    pub heard: u64,
}

/// The end of the page process.
#[derive(Debug, Deserialize, Serialize)]
pub struct Connection {
    orders: GenericSender<Order>,
    answers: GenericReceiver<Answer>,
}

/// Connects a page process. The browser keeps the other two.
pub fn connect() -> (Connection, GenericReceiver<Order>, GenericSender<Answer>) {
    let (orders, from_page) = channel().expect("can create a channel");
    let (to_page, answers) = channel().expect("can create a channel");
    (Connection { orders, answers }, from_page, to_page)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
