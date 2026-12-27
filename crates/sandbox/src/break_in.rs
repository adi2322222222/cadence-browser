//! The break-in test: this program plays a hacked page and tries to get out of the container.
//!
//! It plays the page twice. The first time there is no container, and the attacks have to work.
//! Otherwise nobody would know whether they are worth anything. The second time the page is in the
//! same container as every website. People can run this from the settings, and
//! `tests/escape.rs` runs it on every change.

#[cfg(target_os = "linux")]
#[path = "break_in/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "break_in/windows.rs"]
mod system;

#[cfg(windows)]
pub use system::{break_in, play_hacked_page};
#[cfg(target_os = "linux")]
pub use system::{play_hacked_page, rehearse_break_in};

/// What the hacked page tries to do, in this order.
pub const ATTACKS: [&str; 16] = [
    "Read a file of yours",
    "List a folder of yours",
    "Write into a folder of yours",
    "Write into a folder for everyone",
    "Write into a folder of its own",
    "Start a program",
    "Make new machine code",
    "Change its machine code",
    "Use the clipboard",
    "Draw on your screen",
    "Connect to a program on this computer",
    "Connect to the internet",
    "Look up a website",
    "Look at the process of the browser",
    "Take what the browser has open",
    "Pretend to be an AI agent",
];

/// The argument with which this program plays the hacked page. A token for reaching the browser
/// comes after it.
const PLAYS: &str = "--play-hacked-page";

/// One thing that the hacked page tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// Which one of [`ATTACKS`] it is.
    pub attack: usize,
    /// Whether the page was in the container.
    pub is_locked_in: bool,
    pub worked: bool,
}

/// The token, if this process is there to play the hacked page.
pub fn hacked_page_token(mut arguments: impl Iterator<Item = String>) -> Option<String> {
    // Only right behind the name of the program, because an address can look like anything.
    (arguments.nth(1)? == PLAYS).then(|| arguments.next()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_argument_counts() {
        let token = |arguments: &[&str]| {
            hacked_page_token(arguments.iter().map(|argument| (*argument).to_owned()))
        };
        assert_eq!(token(&["hedgewren", PLAYS, "abc"]), Some("abc".to_owned()));
        assert_eq!(token(&["hedgewren", "https://example.com/", PLAYS, "abc"]), None);
        assert_eq!(token(&["hedgewren", PLAYS]), None);
        assert_eq!(token(&["hedgewren"]), None);
    }
}
