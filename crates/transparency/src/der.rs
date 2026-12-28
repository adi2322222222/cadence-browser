//! Just enough of DER, the format of certificates, to find the parts that this crate needs.

/// The two ways to write a time.
pub const TIMES: [u8; 2] = [0x17, 0x18];
pub const OCTETS: u8 = 0x04;
pub const SEQUENCE: u8 = 0x30;
/// The place of the extensions in a certificate.
pub const EXTENSIONS: u8 = 0xa3;

/// One value with its kind.
#[derive(Clone, Copy)]
pub struct Value<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    /// With the kind and the length in front.
    pub whole: &'a [u8],
}

/// Reads the values that stand one after the other in `bytes`. It ends with `None` in the list if
/// one of them is broken.
pub fn values(mut bytes: &[u8]) -> impl Iterator<Item = Option<Value<'_>>> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let value = read(bytes);
        bytes = value.map_or(&[], |value| &bytes[value.whole.len()..]);
        Some(value)
    })
}

/// The value at the start of `bytes`.
fn read(bytes: &[u8]) -> Option<Value<'_>> {
    let (&tag, rest) = bytes.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = match usize::from(first) {
        length @ ..=0x7f => (length, rest),
        many @ 0x81..=0x83 => {
            let (digits, rest) = rest.split_at_checked(many - 0x80)?;
            (digits.iter().fold(0, |length, digit| length << 8 | usize::from(*digit)), rest)
        }
        // No certificate has parts of 16 MB.
        _ => return None,
    };
    let content = rest.get(..length)?;
    let whole = &bytes[..bytes.len() - rest.len() + length];
    Some(Value { tag, content, whole })
}

/// The only value in `bytes`, if it is of this kind.
pub fn only(bytes: &[u8], tag: u8) -> Option<&[u8]> {
    let value = read(bytes)?;
    (value.tag == tag && value.whole.len() == bytes.len()).then_some(value.content)
}

/// Writes a value.
pub fn write(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let digits = length.to_be_bytes();
    let digits = &digits[digits.iter().position(|digit| *digit != 0).unwrap_or(digits.len())..];
    let mut value = vec![tag];
    if length < 0x80 {
        value.push(length as u8);
    } else {
        value.push(0x80 | digits.len() as u8);
        value.extend_from_slice(digits);
    }
    value.extend_from_slice(content);
    value
}

/// Seconds since 1970 of a time like `20261227193506Z`. With two digits for the year, it is between
/// 1950 and 2049.
pub fn time(text: &[u8]) -> Option<u64> {
    let digits = text.strip_suffix(b"Z")?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number =
        |digits: &[u8]| digits.iter().fold(0, |sum, digit| sum * 10 + u64::from(digit - b'0'));
    let (year, rest) = match digits.len() {
        12 => (number(&digits[..2]), &digits[2..]),
        14 => (number(&digits[..4]), &digits[4..]),
        _ => return None,
    };
    let year = match (digits.len(), year) {
        (12, 50..) => year + 1900,
        (12, _) => year + 2000,
        (_, 1970..) => year,
        _ => return None,
    };
    let [month, day, hour, minute, second] = [0, 2, 4, 6, 8].map(|at| number(&rest[at..at + 2]));
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Counting years from March puts the odd day at the end of them.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day;
    // The first of January 1970, counted the same way.
    let days = days.checked_sub(719_469)?;
    Some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_seconds_since_1970() {
        for (text, seconds) in [
            ("19700101000000Z", Some(0)),
            ("700101000000Z", Some(0)),
            ("20000229235959Z", Some(951_868_799)),
            ("261227193506Z", Some(1_798_400_106)),
            ("20270301000000Z", Some(1_803_859_200)),
            ("491231235959Z", Some(2_524_607_999)),
            ("19691231235959Z", None),
            ("500101000000Z", None),
            ("20261327193506Z", None),
            ("2026122719350Z", None),
            ("20261227193506", None),
            ("2026122719350xZ", None),
        ] {
            assert_eq!(time(text.as_bytes()), seconds, "{text}");
        }
    }

    #[test]
    fn what_is_written_can_be_read() {
        for length in [0, 1, 127, 128, 255, 256, 65_535, 65_536] {
            let content = vec![7; length];
            let value = write(OCTETS, &content);
            assert_eq!(only(&value, OCTETS), Some(&content[..]), "{length}");
            assert_eq!(only(&value, SEQUENCE), None);
            assert_eq!(only(&value[..value.len() - 1], OCTETS), None);
        }
    }
}
