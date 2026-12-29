//! Lets an agent read and use a page: its text, where things are, and what to press.
//!
//! The answers come from a script in the page (`reader.js`), so a page can say whatever it wants
//! there. Clicks and keys go the same way as those of a person, and the rules for what a page may
//! do after them are the same.

use std::fmt::Display;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use image::RgbaImage;
use servo::{
    Code, DevicePoint, InputEvent, JSValue, Key, KeyState, KeyboardEvent, Location, Modifiers,
    MouseButton, MouseButtonAction, NamedKey,
};

use crate::Page;

const READER: &str = include_str!("reader.js");
/// No page has more things to click on than this.
const MOST_NUMBERS: u32 = 100_000;
/// `reader.js` stops a bit earlier, but the page could answer in its place.
const MOST_LETTERS: usize = 700_000;
/// The same for the page as a file. A letter can have up to four bytes.
const MOST_IN_FILE: usize = 16_000_000;
/// How many labels a picture can have.
const MOST_LABELS: usize = 400;

type Place<T> = Arc<(Mutex<Option<Result<T, NoAnswer>>>, Condvar)>;

/// An answer that comes later. Any thread can wait for it, except the one of the window.
pub struct Later<T>(Place<T>);

/// The page can't answer, for example because it is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoAnswer;

impl<T: 'static> Later<T> {
    pub(crate) fn new() -> (Self, impl FnOnce(Result<T, NoAnswer>) + 'static) {
        let place: Place<T> = Arc::new((Mutex::new(None), Condvar::new()));
        let theirs = place.clone();
        let answer = move |result| {
            *theirs.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            theirs.1.notify_all();
        };
        (Self(place), answer)
    }

    /// The answer, once it is there.
    pub fn take(&self) -> Option<Result<T, NoAnswer>> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The answer, as soon as it is there, but at most this much later.
    pub fn wait(&self, most: Duration) -> Option<Result<T, NoAnswer>> {
        let (place, comes) = &*self.0;
        let answer = place.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = comes.wait_timeout_while(answer, most, |answer| answer.is_none());
        waited.unwrap_or_else(PoisonError::into_inner).0.take()
    }
}

/// What a page looks like as text.
pub struct Reading {
    pub text: String,
    /// The first number that no element has yet.
    pub next: u32,
}

/// Why something can't be done, or what came of it. The first text says what it is, and the others
/// depend on that.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub what: String,
    pub text: String,
    pub numbers: Vec<f64>,
}

impl Page {
    /// Reads the page. New elements get numbers from `next` on.
    pub fn read(&self, next: u32, with_addresses: bool) -> Later<Reading> {
        self.ask(format!("read({next}, {with_addresses})"), move |answer| match answer {
            [JSValue::Number(last), JSValue::String(text)] => {
                // The page could answer anything, so that no numbers are left for others.
                let last = (*last as u32).clamp(next, next.saturating_add(MOST_NUMBERS));
                let text = text.chars().take(MOST_LETTERS).collect();
                Some(Reading { text, next: last })
            }
            _ => None,
        })
    }

    /// The page as it is now, in the form of a file, without what nobody can see.
    pub fn file(&self) -> Later<String> {
        self.ask("file()", |answer| match answer {
            [JSValue::String(text)] if text.len() <= MOST_IN_FILE => Some(text.clone()),
            _ => None,
        })
    }

    /// Finds out where to click on an element. If that isn't in sight, it scrolls there if `scrolls`,
    /// and says so with the text `scrolled`.
    pub fn locate(&self, element: u32, scrolls: bool) -> Later<Reply> {
        self.ask_places(format!("locate({element}, {scrolls})"))
    }

    /// Asks the page for nothing. The answer comes once the page is done with what it got before.
    pub fn call(&self) -> Later<()> {
        let (later, answer) = Later::new();
        self.view().evaluate_javascript("0", move |result| {
            answer(result.map(drop).map_err(|_| NoAnswer));
        });
        later
    }

    /// Presses the main mouse button and lets it go, as often as `times` says.
    pub fn click(&self, (x, y): (f32, f32), times: u32) {
        self.agent_acted();
        for _ in 0..times {
            for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
                self.send_button(action, MouseButton::Primary, DevicePoint::new(x, y));
            }
        }
    }

    /// Presses a button that is in the [file](Self::file) with this number, by a script. So the page
    /// doesn't have to be in sight.
    pub fn press_button(&self, number: u32) -> Later<Reply> {
        self.ask(format!("press({number})"), reply)
    }

    pub fn scroll_to(&self, element: u32) -> Later<Reply> {
        self.ask(format!("scrollTo({element})"), reply)
    }

    /// Scrolls by most of the height of the page. `direction` is `up`, `down`, `top` or `bottom`.
    pub fn scroll_by_page(&self, direction: &str) -> Later<Reply> {
        self.ask(format!("scroll({})", quoted(direction)), reply)
    }

    /// Puts the cursor into a field.
    pub fn prepare_field(&self, element: u32, text: &str, appends: bool) -> Later<Reply> {
        self.ask(format!("prepare({element}, {}, {appends})", quoted(text)), reply)
    }

    pub fn value(&self, element: u32) -> Later<Reply> {
        self.ask(format!("valueOf({element})"), reply)
    }

    pub fn choose(&self, element: u32, options: &[String]) -> Later<Reply> {
        let options: Vec<_> = options.iter().map(quoted).collect();
        self.ask(format!("choose({element}, [{}])", options.join(", ")), reply)
    }

    /// Takes a picture of what is in sight. It waits for the pictures and fonts of the page, which
    /// can last for ever.
    pub fn photo(&self) -> Later<RgbaImage> {
        let (later, answer) = Later::new();
        self.view().take_screenshot(None, move |result| answer(result.map_err(|_| NoAnswer)));
        later
    }

    /// Finds out where an element is, or everything in the page, and scrolls there if it isn't in
    /// sight. The numbers are the left, top, right and bottom edge of the window onto what scrolls,
    /// the first and the last line of the element in there, and the first line that shows now. The
    /// text says `part` if it isn't the page itself that scrolls.
    pub fn area(&self, element: Option<u32>) -> Later<Reply> {
        self.ask_places(format!("area({})", number(element)))
    }

    /// Scrolls so that this line of an [area](Self::area) is the first one that shows, or comes as
    /// near as it can. The answer is the same as there.
    pub fn move_to(&self, element: Option<u32>, line: f32) -> Later<Reply> {
        let line = line / self.pixels();
        self.ask_places(format!("moveTo({}, {line})", number(element)))
    }

    /// Finds out where everything is that has a number and can be clicked now: its number and its
    /// left, top, right and bottom edge.
    pub fn labels(&self) -> Later<Vec<(u32, [f32; 4])>> {
        let pixels = self.pixels();
        self.ask("labels()", move |answer| {
            let numbers = reply(answer)?.numbers;
            let labels =
                numbers.as_chunks::<5>().0.iter().take(MOST_LABELS).map(|[number, edges @ ..]| {
                    (*number as u32, edges.map(|edge| edge as f32 * pixels))
                });
            Some(labels.collect())
        })
    }

    fn ask_places(&self, call: String) -> Later<Reply> {
        let pixels = f64::from(self.pixels());
        self.ask(call, move |answer| {
            let mut reply = reply(answer)?;
            reply.numbers.iter_mut().for_each(|number| *number *= pixels);
            Some(reply)
        })
    }

    /// Presses the main mouse button there, or lets it go.
    pub fn hold(&self, (x, y): (f32, f32), is_down: bool) {
        self.agent_acted();
        let action = if is_down { MouseButtonAction::Down } else { MouseButtonAction::Up };
        self.send_button(action, MouseButton::Primary, DevicePoint::new(x, y));
    }

    /// Clicks with the other mouse button, which opens the menu of a page if it has one.
    pub fn right_click(&self, (x, y): (f32, f32)) {
        self.agent_acted();
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            self.send_button(action, MouseButton::Secondary, DevicePoint::new(x, y));
        }
    }

    /// Picks up what is there, if the page wants to have it dragged and dropped. Otherwise it says
    /// `no`, and a mouse that moves is enough.
    pub fn pick_up(&self, place: (f32, f32)) -> Later<Reply> {
        self.ask(format!("pickUp({})", self.place(place)), reply)
    }

    /// Drops what [`Self::pick_up`] picked up.
    pub fn drop_there(&self, place: (f32, f32)) -> Later<Reply> {
        self.ask(format!("drop({})", self.place(place)), reply)
    }

    /// A place as it looks in a script.
    fn place(&self, (x, y): (f32, f32)) -> String {
        let pixels = self.pixels();
        format!("{}, {}", x / pixels, y / pixels)
    }

    /// Presses a key and lets it go. `key` is a letter or a name such as `Enter`, and can have
    /// `Control`, `Shift`, `Alt` or `Meta` in front, as in `Control+a`. Returns whether there is
    /// such a key.
    pub fn press(&self, key: &str) -> bool {
        let Some((key, modifiers)) = read_key(key) else { return false };
        self.agent_acted();
        if modifiers.contains(Modifiers::CONTROL)
            && matches!(&key, Key::Character(letter) if letter.eq_ignore_ascii_case("v"))
        {
            self.agent_pasted();
        }
        for state in [KeyState::Down, KeyState::Up] {
            let (code, place) = (code(&key), Location::Standard);
            let event = KeyboardEvent::new_without_event(
                state,
                key.clone(),
                code,
                place,
                modifiers,
                false,
                false,
            );
            self.send(InputEvent::Keyboard(event));
        }
        true
    }

    /// Types a text letter by letter.
    pub fn write(&self, text: &str) {
        for letter in text.chars() {
            match letter {
                '\r' => {}
                '\n' => drop(self.press("Enter")),
                // A plus sign or a space would mean something else in the name of a key, and the
                // Tab key would go to the next field.
                _ => self.write_letter(letter),
            }
        }
    }

    fn write_letter(&self, letter: char) {
        self.agent_acted();
        let key = Key::Character(letter.to_string());
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent::new_without_event(
                state,
                key.clone(),
                code(&key),
                Location::Standard,
                Modifiers::empty(),
                false,
                false,
            );
            self.send(InputEvent::Keyboard(event));
        }
    }

    fn ask<T: 'static>(
        &self,
        call: impl Display,
        read: impl FnOnce(&[JSValue]) -> Option<T> + 'static,
    ) -> Later<T> {
        // It may have been to choose something in the page.
        self.listener().sleep.touched.set(true);
        let (later, answer) = Later::new();
        let script = format!("({}).{call}", READER.trim_end());
        self.view().evaluate_javascript(script, move |result| {
            answer(match &result {
                Ok(JSValue::Array(parts)) => read(parts).ok_or(NoAnswer),
                other => {
                    log::warn!("a page gave a strange answer: {other:?}");
                    Err(NoAnswer)
                }
            });
        });
        later
    }
}

fn reply(answer: &[JSValue]) -> Option<Reply> {
    let mut reply = Reply::default();
    let (JSValue::String(what), others) = answer.split_first()? else { return None };
    reply.what.clone_from(what);
    for part in others {
        match part {
            JSValue::String(text) => reply.text.clone_from(text),
            JSValue::Number(number) => reply.numbers.push(*number),
            _ => return None,
        }
    }
    Some(reply)
}

/// The number of an element as it looks in a script.
fn number(element: Option<u32>) -> String {
    element.map_or("null".to_owned(), |number| number.to_string())
}

/// A text as it looks in a script. JSON has the same rules.
fn quoted(text: impl AsRef<str>) -> String {
    serde_json::Value::from(text.as_ref()).to_string()
}

fn read_key(name: &str) -> Option<(Key, Modifiers)> {
    let mut modifiers = Modifiers::empty();
    let mut name = name;
    while let Some((modifier, others)) = name.split_once('+')
        && !modifier.is_empty()
        && !others.is_empty()
    {
        modifiers |= match modifier.to_ascii_lowercase().as_str() {
            "control" | "ctrl" => Modifiers::CONTROL,
            "shift" => Modifiers::SHIFT,
            "alt" => Modifiers::ALT,
            "meta" | "cmd" | "command" => Modifiers::META,
            _ => return None,
        };
        name = others;
    }
    let name = match name {
        "Space" => " ",
        "Esc" => "Escape",
        "Return" => "Enter",
        name => name,
    };
    let is_letter = name.chars().count() == 1;
    let key = if is_letter {
        Key::Character(name.to_owned())
    } else {
        Key::Named(name.parse::<NamedKey>().ok()?)
    };
    Some((key, modifiers))
}

/// The key on an American keyboard, because some pages look at that.
fn code(key: &Key) -> Code {
    let name = match key {
        Key::Character(letter) => match letter.as_bytes() {
            [letter] if letter.is_ascii_alphabetic() => {
                format!("Key{}", char::from(letter.to_ascii_uppercase()))
            }
            [digit] if digit.is_ascii_digit() => format!("Digit{}", char::from(*digit)),
            b" " => "Space".to_owned(),
            _ => return Code::Unidentified,
        },
        Key::Named(name) => name.to_string(),
    };
    name.parse().unwrap_or(Code::Unidentified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_names() {
        let key = |letter: &str| Key::Character(letter.to_owned());
        assert_eq!(read_key("Enter"), Some((Key::Named(NamedKey::Enter), Modifiers::empty())));
        assert_eq!(read_key("ctrl+a"), Some((key("a"), Modifiers::CONTROL)));
        let both = Modifiers::CONTROL | Modifiers::SHIFT;
        assert_eq!(read_key("Control+Shift+Tab"), Some((Key::Named(NamedKey::Tab), both)));
        assert_eq!(read_key("+"), Some((key("+"), Modifiers::empty())));
        assert_eq!(read_key("Control++"), Some((key("+"), Modifiers::CONTROL)));
        assert_eq!(read_key("Space"), Some((key(" "), Modifiers::empty())));
        assert_eq!(read_key("Launch+a"), None);
        assert_eq!(read_key("Any key"), None);
        assert_eq!(code(&key("a")), Code::KeyA);
        assert_eq!(code(&Key::Named(NamedKey::Enter)), Code::Enter);
    }

    #[test]
    fn a_text_cant_become_a_script() {
        assert_eq!(quoted("\"); alert('\n"), r#""\"); alert('\n""#);
    }
}
