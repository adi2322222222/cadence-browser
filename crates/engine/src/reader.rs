//! Lets an agent read and use a page: its text, where things are, and what to press.
//!
//! The answers come from a script in the page (`reader.js`), so a page can say whatever it wants
//! there. Clicks and keys go the same way as those of a person, and the rules for what a page may
//! do after them are the same.

use std::cell::RefCell;
use std::fmt::Display;
use std::rc::Rc;

use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use servo::{
    Code, InputEvent, JSValue, Key, KeyState, KeyboardEvent, Location, Modifiers, NamedKey,
};

use crate::Page;

const READER: &str = include_str!("reader.js");
/// No page has more things to click on than this.
const MOST_NUMBERS: u32 = 100_000;
/// `reader.js` stops a bit earlier, but the page could answer in its place.
const MOST_LETTERS: usize = 700_000;

/// An answer that comes later.
pub struct Later<T>(Rc<RefCell<Option<Result<T, NoAnswer>>>>);

/// The page can't answer, for example because it is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoAnswer;

impl<T: 'static> Later<T> {
    pub(crate) fn new() -> (Self, impl FnOnce(Result<T, NoAnswer>) + 'static) {
        let place = Rc::new(RefCell::new(None));
        let answer = place.clone();
        (Self(place), move |result| *answer.borrow_mut() = Some(result))
    }

    /// The answer, once it is there.
    pub fn take(&self) -> Option<Result<T, NoAnswer>> {
        self.0.borrow_mut().take()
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

    /// Finds out where to click on an element, and scrolls there if `scrolls`.
    pub fn locate(&self, element: u32, scrolls: bool) -> Later<Reply> {
        self.ask(format!("locate({element}, {scrolls})"), reply)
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

    /// Takes a picture of what is in sight, as a PNG file. It waits for the pictures in the page.
    pub fn picture(&self) -> Later<Vec<u8>> {
        let (later, answer) = Later::new();
        self.view().take_screenshot(None, move |result| {
            answer(result.map_err(|_| NoAnswer).and_then(|picture| {
                let mut file = Vec::new();
                let (width, height) = picture.dimensions();
                PngEncoder::new(&mut file)
                    .write_image(picture.as_raw(), width, height, ExtendedColorType::Rgba8)
                    .map_err(|_| NoAnswer)?;
                Ok(file)
            }));
        });
        later
    }

    /// Presses a key and lets it go. `key` is a letter or a name such as `Enter`, and can have
    /// `Control`, `Shift`, `Alt` or `Meta` in front, as in `Control+a`. Returns whether there is
    /// such a key.
    pub fn press(&self, key: &str) -> bool {
        let Some((key, modifiers)) = read_key(key) else { return false };
        self.person_acted();
        if modifiers.contains(Modifiers::CONTROL)
            && matches!(&key, Key::Character(letter) if letter.eq_ignore_ascii_case("v"))
        {
            self.person_pasted();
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
            self.view().notify_input_event(InputEvent::Keyboard(event));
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
        self.person_acted();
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
            self.view().notify_input_event(InputEvent::Keyboard(event));
        }
    }

    fn ask<T: 'static>(
        &self,
        call: impl Display,
        read: impl FnOnce(&[JSValue]) -> Option<T> + 'static,
    ) -> Later<T> {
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
