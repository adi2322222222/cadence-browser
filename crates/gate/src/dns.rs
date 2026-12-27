//! Writes and reads the messages of the domain name system, for services that find names over an
//! encrypted connection. RFC 1035 has their format, and RFC 8484 how they travel over HTTPS. The key
//! that hides the name of a website is in RFC 9460 and 9848.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

/// What to ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    V4 = 1,
    V6 = 28,
    /// How to connect over HTTPS.
    Https = 65,
}

const ALIAS: u16 = 5;
const INTERNET: u16 = 1;
/// The part of a message that can hold options.
const OPTIONS: u16 = 41;
const PADDING: u16 = 12;
/// What an answer about HTTPS can say: which things in it matter so much that whoever doesn't know
/// them has to ignore it all, that the website has another port, and the key.
const MUST_KNOW: u16 = 0;
const PORT: u16 = 3;
const KEY: u16 = 5;
/// The last thing that this file knows about.
const LAST: u16 = 6;
/// All questions are this long, so that nobody can guess the name from the size.
const SIZE: usize = 128;
/// No name has more letters, or needs more steps to read.
const LONGEST_NAME: usize = 255;

/// Where a name leads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub addresses: Vec<IpAddr>,
    /// The names that this one stands for, in order. Some trackers hide behind a name of the
    /// website that they are on.
    pub aliases: Vec<String>,
    /// With this, a connection can start without showing the name to everyone on the way (Encrypted
    /// Client Hello). It is empty if the website has none.
    pub key: Vec<u8>,
    /// How long that is true.
    pub fresh: Duration,
}

/// The question where `name` leads, or nothing if this can't be a name.
pub fn question(name: &str, kind: Kind) -> Option<Vec<u8>> {
    // The number is 0, and the service may ask others. There is one question, and one part with
    // options at the end.
    let mut message = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 1];
    let name = name.trim_end_matches('.');
    if name.is_empty() || name.len() > LONGEST_NAME - 2 {
        return None;
    }
    for label in name.split('.') {
        let length = u8::try_from(label.len()).ok().filter(|length| (1..64).contains(length))?;
        message.push(length);
        message.extend(label.bytes());
    }
    message.push(0);
    for number in [kind as u16, INTERNET] {
        message.extend(number.to_be_bytes());
    }
    // An empty name, the kind, the longest answer, and no flags.
    message.push(0);
    message.extend(OPTIONS.to_be_bytes());
    message.extend(4096_u16.to_be_bytes());
    message.extend([0; 4]);
    let padding = (message.len() + 6).next_multiple_of(SIZE) - message.len() - 6;
    for number in [padding + 4, PADDING.into(), padding] {
        message.extend(u16::try_from(number).expect("less than SIZE").to_be_bytes());
    }
    message.resize(message.len() + padding, 0);
    Some(message)
}

/// Reads the answer to a question about `name`. A name that leads nowhere has no addresses. Returns
/// nothing if this is no answer.
pub fn answer(message: &[u8], name: &str) -> Option<Found> {
    let mut reader = Reader { message, at: 0 };
    let [_, flags, questions, answers, ..] = [(); 6].map(|()| reader.number());
    let (flags, questions, answers) = (flags?, questions?, answers?);
    let is_answer = flags & 0x8000 != 0;
    // There was no mistake, or there is no such name.
    if !is_answer || !matches!(flags & 0xf, 0 | 3) {
        return None;
    }
    for _ in 0..questions {
        reader.name()?;
        reader.skip(4)?;
    }
    let mut aliases = Vec::new();
    let mut addresses = Vec::new();
    let mut keys = Vec::new();
    let mut fresh = u32::MAX;
    for _ in 0..answers {
        let owner = reader.name()?;
        let (kind, class) = (reader.number()?, reader.number()?);
        let time = u32::from(reader.number()?) << 16 | u32::from(reader.number()?);
        let length = usize::from(reader.number()?);
        let start = reader.at;
        let data = message.get(start..start + length)?;
        if class == INTERNET {
            let address = match kind {
                1 => <[u8; 4]>::try_from(data).ok().map(|data| Ipv4Addr::from(data).into()),
                28 => <[u8; 16]>::try_from(data).ok().map(|data| Ipv6Addr::from(data).into()),
                ALIAS => {
                    aliases.push((owner.clone(), reader.name()?));
                    None
                }
                kind if kind == Kind::Https as u16 => {
                    keys.extend(key(&mut reader, start + length, &owner)?);
                    None
                }
                _ => None,
            };
            if let Some(address) = address {
                addresses.push((owner, address));
            }
            fresh = fresh.min(time);
        }
        reader.at = start + length;
    }

    // From the name to what it stands for. The answers can be in any order.
    let mut found = Found { fresh: Duration::from_secs(fresh.into()), ..Found::default() };
    let mut current = name.trim_end_matches('.').to_ascii_lowercase();
    while let Some(at) = aliases.iter().position(|(owner, _)| *owner == current) {
        current = aliases.swap_remove(at).1;
        found.aliases.push(current.clone());
    }
    let is_current = |(owner, address): (String, IpAddr)| (owner == current).then_some(address);
    found.addresses = addresses.into_iter().filter_map(is_current).collect();
    // The smallest number is the one that the website likes most.
    let mine = keys.into_iter().filter(|key| key.owner == current);
    found.key = mine.min_by_key(|key| key.place).map(|key| key.key).unwrap_or_default();
    Some(found)
}

struct Key {
    owner: String,
    place: u16,
    key: Vec<u8>,
}

/// Reads one way to connect over HTTPS, which ends at `end`. The outer nothing means that this is no
/// answer, and the inner one that this way is not for this browser: it leads to another name or port,
/// or needs something that the browser doesn't know.
fn key(reader: &mut Reader, end: usize, owner: &str) -> Option<Option<Key>> {
    let place = reader.number()?;
    let target = reader.name()?;
    let mut known = Key { owner: owner.to_owned(), place, key: Vec::new() };
    // For another port than the usual one, the owner has it in front of the name.
    let is_owner = |rest: &str| rest.is_empty() || rest.ends_with("._https.");
    let is_same = target.is_empty() || owner.strip_suffix(&target).is_some_and(is_owner);
    let mut is_mine = place != 0 && is_same;
    while reader.at < end {
        let (kind, length) = (reader.number()?, usize::from(reader.number()?));
        let start = reader.at;
        reader.skip(length)?;
        let value = &reader.message[start..reader.at];
        match kind {
            MUST_KNOW => {
                let mut kinds = value.chunks(2);
                is_mine &= kinds.all(|kind| matches!(kind, [0, low] if u16::from(*low) <= LAST));
            }
            PORT => is_mine = false,
            KEY => known.key = value.to_owned(),
            _ => {}
        }
    }
    (reader.at == end).then_some(is_mine.then_some(known))
}

struct Reader<'a> {
    message: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self, count: usize) -> Option<()> {
        self.at = self.at.checked_add(count).filter(|&at| at <= self.message.len())?;
        Some(())
    }

    fn number(&mut self) -> Option<u16> {
        let bytes = self.message.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(u16::from_be_bytes(bytes.try_into().ok()?))
    }

    /// Reads a name, in small letters. The end of it can be somewhere earlier in the message.
    fn name(&mut self) -> Option<String> {
        let mut name = String::new();
        let mut at = self.at;
        let mut after = None;
        // Every step reads a letter or goes to an earlier place, so this can't go round in circles.
        for _ in 0..LONGEST_NAME {
            let length = *self.message.get(at)?;
            match length {
                0 => {
                    self.at = after.unwrap_or(at + 1);
                    return Some(name);
                }
                1..64 => {
                    let label = self.message.get(at + 1..at + 1 + usize::from(length))?;
                    if !name.is_empty() {
                        name.push('.');
                    }
                    let is_plain = |&letter: &u8| letter.is_ascii_graphic() && letter != b'.';
                    if !label.iter().all(is_plain) || name.len() + label.len() > LONGEST_NAME {
                        return None;
                    }
                    name.extend(
                        label.iter().map(|&letter| char::from(letter.to_ascii_lowercase())),
                    );
                    at += 1 + label.len();
                }
                192.. => {
                    let low = *self.message.get(at + 1)?;
                    let place = usize::from(length & 63) << 8 | usize::from(low);
                    after.get_or_insert(at + 2);
                    if place >= at {
                        return None;
                    }
                    at = place;
                }
                64..192 => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer that says: `shop.example` stands for `x.tracker.example`, which is at 203.0.113.7.
    fn message() -> Vec<u8> {
        let mut message = vec![0, 0, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        message.extend(b"\x04Shop\x07example\x00\x00\x01\x00\x01");
        // The name is a pointer to byte 12, and the alias ends with the same "example".
        message.extend(b"\xc0\x0c\x00\x05\x00\x01\x00\x00\x01\x2c\x00\x0c");
        message.extend(b"\x01x\x07tracker\xc0\x11");
        // The alias is at byte 42.
        message.extend(b"\xc0\x2a\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04\xcb\x00\x71\x07");
        message
    }

    #[test]
    fn a_name_leads_to_its_alias() {
        let found = answer(&message(), "shop.example.").unwrap();
        assert_eq!(found.addresses, [IpAddr::from([203, 0, 113, 7])]);
        assert_eq!(found.aliases, ["x.tracker.example"]);
        assert_eq!(found.fresh, Duration::from_mins(1));
        // An address that belongs to another name than the one that was asked for.
        assert!(answer(&message(), "other.example").unwrap().addresses.is_empty());
    }

    #[test]
    fn nobody_can_confuse_the_browser() {
        let whole = message();
        for length in 0..whole.len() {
            assert_eq!(answer(&whole[..length], "shop.example"), None, "{length}");
        }
        // Every possible change of one byte.
        for at in 0..whole.len() {
            for value in 0..=255 {
                let mut changed = whole.clone();
                changed[at] = value;
                let _ = answer(&changed, "shop.example");
            }
        }
        // A name that leads to itself.
        let mut circle = whole;
        circle[42..44].copy_from_slice(b"\xc0\x2a");
        assert_eq!(answer(&circle, "shop.example"), None);
    }

    /// An answer about HTTPS. Each part has a place, a target, and what it says.
    fn ways(parts: &[(u8, &[u8], &[&[u8]])]) -> Vec<u8> {
        let mut message = vec![0, 0, 0x81, 0x80, 0, 1, 0, parts.len() as u8, 0, 0, 0, 0];
        message.extend(b"\x04shop\x07example\x00\x00\x41\x00\x01");
        for (place, target, says) in parts {
            let data = [&[0, *place], *target, &says.concat()].concat();
            message.extend(b"\xc0\x0c\x00\x41\x00\x01\x00\x00\x00\x3c\x00");
            message.push(data.len() as u8);
            message.extend(data);
        }
        message
    }

    #[test]
    fn a_website_can_have_a_key() {
        let key = |parts: &[(u8, &[u8], &[&[u8]])]| {
            answer(&ways(parts), "shop.example").map(|found| found.key)
        };
        let (first, second): (&[u8], &[u8]) = (b"\0\x05\0\x03one", b"\0\x05\0\x03two");
        let protocols: &[u8] = b"\0\x01\0\x03\x02h2";
        assert_eq!(key(&[(1, b"\0", &[protocols, first])]).unwrap(), b"one");
        // The target can be the name itself, and the smallest number comes first.
        assert_eq!(key(&[(2, b"\0", &[first]), (1, b"\xc0\x0c", &[second])]).unwrap(), b"two");
        assert_eq!(key(&[(1, b"\0", &[protocols]), (2, b"\0", &[first])]).unwrap(), b"");
        // It leads to another name or another port, or needs something that nobody here knows.
        assert_eq!(key(&[(0, b"\0", &[first])]).unwrap(), b"");
        assert_eq!(key(&[(1, b"\x03www\xc0\x0c", &[first])]).unwrap(), b"");
        assert_eq!(key(&[(1, b"\0", &[b"\0\x03\0\x02\x01\xbb", first])]).unwrap(), b"");
        assert_eq!(key(&[(1, b"\0", &[b"\0\0\0\x02\0\x05", first])]).unwrap(), b"one");
        for unknown in [&b"\0\0\0\x02\0\x07"[..], b"\0\0\0\x02\x01\x05", b"\0\0\0\x01\0"] {
            assert_eq!(key(&[(1, b"\0", &[unknown, first])]).unwrap(), b"", "{unknown:?}");
        }
        for (target, is_mine) in [("shop.example", true), ("example", false), ("", true)] {
            let labels = target.split('.').filter(|label| !label.is_empty());
            let target = labels.flat_map(|label| [&[label.len() as u8], label.as_bytes()].concat());
            let data = [0, 1].into_iter().chain(target).chain([0]).collect::<Vec<_>>();
            let mut reader = Reader { message: &data, at: 0 };
            let read = super::key(&mut reader, data.len(), "_1._https.shop.example").unwrap();
            assert_eq!(read.is_some(), is_mine);
        }
        // It is longer than the answer.
        assert_eq!(key(&[(1, b"\0", &[b"\0\x05\0\x04one"])]), None);
        let whole = ways(&[(1, b"\0", &[protocols, first])]);
        for length in 0..whole.len() {
            assert_eq!(answer(&whole[..length], "shop.example"), None, "{length}");
        }
        for at in 0..whole.len() {
            for value in 0..=255 {
                let mut changed = whole.clone();
                changed[at] = value;
                let _ = answer(&changed, "shop.example");
            }
        }
    }

    #[test]
    fn nobody_can_read_the_length_of_a_name() {
        let sizes = ["a.example", "a-very-long-name-of-a-website.example"]
            .map(|name| question(name, Kind::V6).unwrap().len());
        assert_eq!(sizes, [SIZE, SIZE]);
        let start = b"\0\0\x01\0\0\x01\0\0\0\0\0\x01\x01a\x07example\0\0\x1c\0\x01";
        assert!(question("a.example.", Kind::V6).unwrap().starts_with(start));
        let long = "a".repeat(64);
        for name in ["", ".", "a..example", &long, &"a.".repeat(130)] {
            assert_eq!(question(name, Kind::V4), None, "{name}");
        }
    }
}
