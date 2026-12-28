use std::process;
use std::thread::sleep;
use std::time::Duration;

use super::{ATTACKS, Attempt};

/// There is no container on Linux, so there is nothing to try.
pub fn play_hacked_page(_: String) -> ! {
    process::exit(1)
}

/// Tells what Windows would, without trying anything. It is there for working on the page that shows
/// the test, and that page has to say so.
pub fn rehearse_break_in(mut tell: impl FnMut(Attempt)) {
    for is_locked_in in [false, true] {
        for attack in 0..ATTACKS.len() {
            sleep(Duration::from_millis(90));
            tell(Attempt { attack, is_locked_in, worked: !is_locked_in });
        }
    }
}
