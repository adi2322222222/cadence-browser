//! Opens the page behind a link right away, instead of the page of a counter in between.
//!
//! Many links lead to a company first that notes who clicked, and only then to the page itself, whose
//! address is a part of the first one. The rules with `urlskip` say where it is.

use std::borrow::Cow;

use adblock::Engine;
use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use hedgewren_core::{Request, Url};
use percent_encoding::percent_decode_str;
use regex::Regex;

use crate::{load, question};

const LENIENT: GeneralPurposeConfig =
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
const USUAL: GeneralPurpose = GeneralPurpose::new(&alphabet::STANDARD, LENIENT);
const FOR_ADDRESSES: GeneralPurpose = GeneralPurpose::new(&alphabet::URL_SAFE, LENIENT);

/// One thing to do with the address, or with what the step before made of it.
#[derive(Debug)]
enum Step {
    /// Takes the value of the part with this name.
    Value(String),
    /// Takes the name of the part with this number. They start at one.
    Name(usize),
    /// Takes what follows the `#`.
    Fragment,
    /// Takes the first group.
    Match(Regex),
    Https,
    Base64,
    SafeBase64,
    Rot13,
    Percent,
}

impl Step {
    fn new(text: &str) -> Option<Self> {
        Some(match text {
            "#" => Self::Fragment,
            "+https" => Self::Https,
            "-base64" => Self::Base64,
            "-safebase64" => Self::SafeBase64,
            "-rot13" => Self::Rot13,
            "-uricomponent" => Self::Percent,
            _ => match text.split_at_checked(1)? {
                ("?", name) => Self::Value(name.to_owned()),
                ("&", number) => Self::Name(number.parse().ok()?),
                ("/", pattern) => Self::Match(Regex::new(pattern.strip_suffix('/')?).ok()?),
                _ => return None,
            },
        })
    }

    fn take(&self, text: &str) -> Option<String> {
        let url = || Url::parse(text).ok();
        let clear = |bytes: Vec<u8>| String::from_utf8(bytes).ok();
        match self {
            Self::Value(name) => {
                let value = url()?.query_pairs().find(|(other, _)| other == name)?.1.into_owned();
                Some(value.replace(' ', "%20"))
            }
            Self::Name(number) => {
                let url = url()?;
                let (name, _) = url.query_pairs().nth(number.checked_sub(1)?)?;
                Some(name.into_owned())
            }
            Self::Fragment => text.split_once('#').map(|(_, rest)| rest.to_owned()),
            Self::Match(pattern) => Some(pattern.captures(text)?.get(1)?.as_str().to_owned()),
            Self::Https => {
                let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
                Some(format!("https://{}", rest.unwrap_or(text)))
            }
            Self::Base64 => clear(USUAL.decode(text).ok()?),
            Self::SafeBase64 => clear(FOR_ADDRESSES.decode(text).ok()?),
            Self::Rot13 => Some(text.chars().map(rot13).collect()),
            Self::Percent => percent_decode_str(text).decode_utf8().ok().map(Cow::into_owned),
        }
    }
}

fn rot13(letter: char) -> char {
    match letter {
        'a'..='m' | 'A'..='M' => (letter as u8 + 13) as char,
        'n'..='z' | 'N'..='Z' => (letter as u8 - 13) as char,
        _ => letter,
    }
}

/// How to get from one address to the one inside it.
#[derive(Debug)]
struct Way {
    steps: Vec<Step>,
    /// Whether it also counts if the first page is on a list.
    even_if_blocked: bool,
}

impl Way {
    /// A step that nobody here knows makes the whole way useless.
    fn new(text: &str) -> Option<Self> {
        let (blocked, steps): (Vec<_>, Vec<_>) =
            text.split_ascii_whitespace().partition(|step| *step == "-blocked");
        let steps = steps.into_iter().map(Step::new).collect::<Option<Vec<_>>>()?;
        Some(Self { steps, even_if_blocked: !blocked.is_empty() })
    }

    /// Every address on the way is a part of the one before. So there is no way back, and nobody can
    /// walk in circles.
    fn walk(&self, from: &Url) -> Option<Url> {
        let end = self.steps.iter().try_fold(from.to_string(), |text, step| step.take(&text))?;
        let end = Url::parse(&end).ok()?;
        let is_page = matches!(end.scheme(), "http" | "https") && end.has_host();
        (is_page && end.as_str().len() < from.as_str().len()).then_some(end)
    }
}

/// The rules about links with another address inside. The engine only finds the one that fits, and
/// answers with the number of the way.
pub struct Skips {
    engine: Engine,
    ways: Vec<Option<Way>>,
}

impl Skips {
    /// `ways` has one of them in each line.
    pub fn new(rules: &[u8], ways: &str) -> Result<Self, String> {
        Ok(Self { engine: load(rules)?, ways: ways.lines().map(Way::new).collect() })
    }

    /// The page that this link leads to in the end, if its address says so.
    pub fn end(&self, request: &Request, is_blocked: bool) -> Option<Url> {
        let numbers = self.engine.get_csp_directives(&question(request)?)?;
        let mut numbers: Vec<usize> =
            numbers.split(',').filter_map(|number| number.parse().ok()).collect();
        numbers.sort_unstable();
        numbers
            .into_iter()
            .filter_map(|number| self.ways.get(number)?.as_ref())
            .filter(|way| way.even_if_blocked || !is_blocked)
            .find_map(|way| way.walk(&request.url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(way: &str, from: &str) -> Option<String> {
        Way::new(way).unwrap().walk(&Url::parse(from).unwrap()).map(String::from)
    }

    #[test]
    fn every_step_does_what_its_name_says() {
        let end = Some("https://shop.example/a?b=c d".replace(' ', "%20"));
        for (way, from) in [
            ("?url", "https://count.example/?id=1&url=https%3A%2F%2Fshop.example%2Fa%3Fb%3Dc+d"),
            ("?url +https", "https://count.example/?url=shop.example%2Fa%3Fb%3Dc%20d&who=me&more"),
            ("&2 -base64", "https://c.example/?a&aHR0cHM6Ly9zaG9wLmV4YW1wbGUvYT9iPWMlMjBk"),
            ("#", "https://count.example/go#https://shop.example/a?b=c%20d"),
            (
                r"/\/go\/(http[^\/]+)\// -uricomponent",
                "https://count.example/go/https%3A%2F%2Fshop.example%2Fa%3Fb%3Dc%2520d/1",
            ),
            ("?u -rot13", "https://count.example/?u=uggcf://fubc.rknzcyr/n?o=p%2520q"),
        ] {
            assert_eq!(walk(way, from), end, "{way}");
        }
    }

    #[test]
    fn only_a_shorter_address_of_a_page_counts() {
        for (way, from) in [
            ("?url", "https://count.example/?url=javascript:alert(1)"),
            ("?url", "https://count.example/?url=file:///C:/a"),
            ("?url", "https://count.example/?url=nothing"),
            ("?url", "https://count.example/"),
            ("+https", "http://count.example/"),
            ("+https", "https://count.example/"),
            ("?url -base64", "https://count.example/?url=%"),
            ("&0", "https://count.example/?https://shop.example"),
        ] {
            assert_eq!(walk(way, from), None, "{way} {from}");
        }
    }

    #[test]
    fn every_way_in_the_lists_is_known() {
        let unknown: Vec<_> = crate::WAYS.lines().filter(|way| Way::new(way).is_none()).collect();
        assert_eq!(unknown, [""; 0]);
    }

    #[test]
    fn a_way_with_an_unknown_step_leads_nowhere() {
        assert!(Way::new("?url -unheard-of").is_none());
        assert!(Way::new("/(/").is_none());
        assert!(Way::new("?url -blocked").unwrap().even_if_blocked);
    }
}
