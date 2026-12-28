/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 2: reads the dates that scripts write into cookies.
//!
//! The `cookie` crate knows only the format that servers use, but many websites write what
//! `new Date(0).toString()` says when they delete a cookie. That cookie stayed then.

use cookie::Cookie;
use time::{Date, Month, OffsetDateTime, Time};

/// Adds the date to a cookie if the `cookie` crate couldn't read it.
pub(crate) fn add_date(cookie: &mut Cookie, text: &str) {
    if cookie.expires_datetime().is_some() {
        return;
    }
    let date = text
        .split(';')
        .skip(1)
        .filter_map(|attribute| attribute.split_once('='))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("expires"))
        .filter_map(|(_, date)| read(date))
        .last();
    if let Some(date) = date {
        cookie.set_expires(date);
    }
}

/// <https://www.ietf.org/archive/id/draft-ietf-httpbis-rfc6265bis-20.html#name-dates>
fn read(text: &str) -> Option<OffsetDateTime> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    let is_delimiter =
        |byte: &u8| matches!(byte, 0x09 | 0x20..=0x2F | 0x3B..=0x40 | 0x5B..=0x60 | 0x7B..=0x7E);
    for token in text.as_bytes().split(is_delimiter) {
        if time.is_none() && let Some(found) = read_time(token) {
            time = Some(found);
        } else if day.is_none() && let Some(found) = read_number(token, 1, 2) {
            day = Some(found);
        } else if month.is_none() && let Some(found) = read_month(token) {
            month = Some(found);
        } else if year.is_none() && let Some(found) = read_number(token, 2, 4) {
            year = Some(found);
        }
    }
    let (hour, minute, second) = time?;
    let year = match year? {
        year @ 0..=69 => year + 2000,
        year @ 70..=99 => year + 1900,
        year => year,
    };
    if year < 1601 {
        return None;
    }
    let date = Date::from_calendar_date(year.into(), month?, day?.try_into().ok()?).ok()?;
    let [hour, minute, second] = [hour, minute, second].map(|part| part.try_into().unwrap_or(99));
    Some(date.with_time(Time::from_hms(hour, minute, second).ok()?).assume_utc())
}

/// Reads a number with this many digits, after which something else may follow.
fn read_number(token: &[u8], fewest: usize, most: usize) -> Option<u16> {
    let digits = token.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if !(fewest..=most).contains(&digits) {
        return None;
    }
    std::str::from_utf8(&token[..digits]).ok()?.parse().ok()
}

fn read_time(token: &[u8]) -> Option<(u16, u16, u16)> {
    let mut parts = token.splitn(3, |byte| *byte == b':');
    let (hour, minute, second) = (parts.next()?, parts.next()?, parts.next()?);
    let is_whole = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
    if !is_whole(hour) || !is_whole(minute) {
        return None;
    }
    Some((read_number(hour, 1, 2)?, read_number(minute, 1, 2)?, read_number(second, 1, 2)?))
}

fn read_month(token: &[u8]) -> Option<Month> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let start = token.get(..3)?;
    let place = MONTHS.iter().position(|name| start.eq_ignore_ascii_case(name.as_bytes()))?;
    Month::try_from(place as u8 + 1).ok()
}
