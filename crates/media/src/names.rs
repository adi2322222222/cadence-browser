//! Which names of files and codecs we can play. Websites ask before they load anything.

use crate::mse::Container;
use crate::track::H264_AND_AAC;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    No,
    /// The file could hold something that we can't play.
    Maybe,
    Probably,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Family {
    Mp4,
    WebM,
    Ogg,
    Wave,
    Mp3,
    Flac,
    Aac,
}

/// Everything after the type, such as `codecs="vp9, opus"`.
fn parameters(rest: &str) -> impl Iterator<Item = (String, &str)> {
    let mut quoted = false;
    let split = move |letter: char| {
        quoted ^= letter == '"';
        letter == ';' && !quoted
    };
    rest.split(split).filter_map(|part| {
        let (name, value) = part.split_once('=')?;
        Some((name.trim().to_ascii_lowercase(), value.trim().trim_matches('"').trim()))
    })
}

/// More than this is too slow without help from the graphics card, so websites should send a smaller film.
const MOST_WIDE: f64 = 2560.0;
const MOST_HIGH: f64 = 1440.0;
const MOST_POINTS: f64 = 1920.0 * 1088.0 * 60.0;

/// Whether we can play one codec, by the name from RFC 6381.
fn codec(name: &str, family: Family) -> Option<bool> {
    let mut parts = name.split('.');
    let kind = parts.next()?.to_ascii_lowercase();
    let rest: Vec<&str> = parts.collect();
    let number = |index: usize| rest.get(index).and_then(|part| part.parse::<u32>().ok());
    let mp4 = family == Family::Mp4;
    let web = family == Family::WebM;
    Some(match kind.as_str() {
        "avc1" | "avc3" => {
            let profile = rest
                .first()
                .and_then(|part| u32::from_str_radix(part.get(..6)?, 16).ok())
                .map(|all| all >> 16);
            // Baseline, Main, Extended and High. The others have more than eight bits, or more colours.
            H264_AND_AAC
                && mp4
                && match profile {
                    Some(profile) => matches!(profile, 66 | 77 | 88 | 100),
                    // An old way to write it.
                    None => rest.first().is_some_and(|old| matches!(*old, "66" | "77" | "100")),
                }
        }
        "vp8" | "vp8.0" => web,
        "vp9" => web,
        "vp08" => mp4 || web,
        "vp09" => (mp4 || web) && number(0).is_some_and(|profile| profile <= 3) && rest.len() >= 3,
        "av01" => (mp4 || web) && number(0) == Some(0) && rest.len() >= 3,
        "mp4a" => {
            mp4 && match rest.first().map(|kind| kind.to_ascii_lowercase()).as_deref() {
                Some("40") => {
                    H264_AND_AAC
                        && (matches!(number(1), Some(2 | 5 | 29))
                            || rest.get(1).is_some_and(|kind| matches!(*kind, "02" | "05")))
                }
                Some("67") => H264_AND_AAC,
                Some("69" | "6b") => true,
                _ => false,
            }
        }
        "opus" => mp4 || web || family == Family::Ogg,
        "vorbis" => web || family == Family::Ogg,
        "flac" => mp4 || family == Family::Ogg || family == Family::Flac,
        "mp3" => mp4 || family == Family::Mp3,
        "1" => family == Family::Wave,
        _ => return None,
    })
}

fn family(kind: &str) -> Option<Family> {
    Some(match kind {
        "video/mp4" | "audio/mp4" | "video/x-m4v" | "audio/x-m4a" => Family::Mp4,
        "video/webm" | "audio/webm" => Family::WebM,
        "audio/ogg" | "application/ogg" => Family::Ogg,
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => Family::Wave,
        "audio/mpeg" | "audio/mp3" | "audio/x-mp3" => Family::Mp3,
        "audio/flac" | "audio/x-flac" => Family::Flac,
        "audio/aac" => Family::Aac,
        _ => return None,
    })
}

fn answer(name: &str) -> (Answer, Option<Family>) {
    let (kind, rest) = name.split_once(';').unwrap_or((name, ""));
    let Some(family) = family(kind.trim().to_ascii_lowercase().as_str()) else {
        return (Answer::No, None);
    };
    if family == Family::Aac && !H264_AND_AAC {
        return (Answer::No, None);
    }
    let mut said = None;
    let (mut width, mut height, mut speed) = (0.0, 0.0, 0.0);
    for (name, value) in parameters(rest) {
        match name.as_str() {
            "codecs" => said = Some(value),
            // YouTube asks this way whether a film is too large.
            "width" => width = value.parse().unwrap_or(0.0),
            "height" => height = value.parse().unwrap_or(0.0),
            "framerate" => speed = value.parse().unwrap_or(0.0),
            "channels" if value.parse::<f64>().is_ok_and(|channels| channels > 8.0) => {
                return (Answer::No, Some(family));
            }
            // For films in HDR, 3D and with other things that we don't have.
            "eotf" if value != "bt709" => return (Answer::No, Some(family)),
            "cryptoblockformat" => return (Answer::No, Some(family)),
            _ => {}
        }
    }
    let (long, short) = (f64::max(width, height), f64::min(width, height));
    if long > MOST_WIDE || short > MOST_HIGH || width * height * speed > MOST_POINTS * 1.05 {
        return (Answer::No, Some(family));
    }
    let Some(said) = said else {
        // These hold only one codec.
        let sure = matches!(family, Family::Mp3 | Family::Flac | Family::Aac);
        return (if sure { Answer::Probably } else { Answer::Maybe }, Some(family));
    };
    let mut codecs = said.split(',').map(str::trim).filter(|codec| !codec.is_empty()).peekable();
    if codecs.peek().is_none() {
        return (Answer::Maybe, Some(family));
    }
    let known = codecs.all(|name| codec(name, family) == Some(true));
    (if known { Answer::Probably } else { Answer::No }, Some(family))
}

/// The answer to `canPlayType`.
pub fn can_play(name: &str) -> Answer {
    answer(name).0
}

/// The answer to `MediaSource.isTypeSupported`, with the kind of file that it is.
pub fn can_play_in_pieces(name: &str) -> Option<Container> {
    match answer(name) {
        (Answer::No, _) => None,
        (_, Some(Family::Mp4)) => Some(Container::Mp4),
        (_, Some(Family::WebM)) => Some(Container::WebM),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_it_can_play() {
        use Answer::{Maybe, No, Probably};
        for (name, wanted) in [
            ("video/mp4", Maybe),
            ("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"", Probably),
            ("video/mp4; codecs=\"avc1.64001F, mp4a.40.5\"", Probably),
            ("video/mp4;codecs=avc1.640028", Probably),
            ("VIDEO/MP4; Codecs=\"avc1.4d401e\"", Probably),
            ("video/mp4; codecs=\"hvc1.1.6.L93.B0\"", No),
            ("video/mp4; codecs=\"avc1.6E0028\"", No),
            ("video/mp4; codecs=\"av01.0.08M.08\"", Probably),
            ("video/mp4; codecs=\"dvh1.05.06\"", No),
            ("audio/mp4; codecs=\"ec-3\"", No),
            ("video/webm; codecs=\"vp8, vorbis\"", Probably),
            ("video/webm; codecs=\"vp9\"", Probably),
            ("video/webm; codecs=\"vp09.00.10.08\"", Probably),
            ("video/webm; codecs=\"avc1.42E01E\"", No),
            ("audio/webm; codecs=opus", Probably),
            ("audio/ogg; codecs=\"opus\"", Probably),
            ("video/ogg; codecs=\"theora\"", No),
            ("audio/mpeg", Probably),
            ("audio/wav", Maybe),
            ("audio/wav; codecs=\"1\"", Probably),
            ("text/html", No),
            ("", No),
            ("application/vnd.apple.mpegurl", No),
        ] {
            assert_eq!(can_play(name), wanted, "{name}");
        }
        assert_eq!(
            can_play_in_pieces("video/webm; codecs=\"vp9\"; width=1920; height=1080; framerate=60"),
            Some(Container::WebM)
        );
        assert_eq!(
            can_play_in_pieces("video/webm; codecs=\"vp9\"; width=3840; height=2160; framerate=30"),
            None
        );
        assert_eq!(can_play_in_pieces("video/webm; codecs=\"vp9\"; eotf=smpte2084"), None);
        assert_eq!(can_play_in_pieces("video/webm; codecs=\"vp9\"; eotf=catavision"), None);
        assert_eq!(can_play_in_pieces("audio/mpeg"), None);
        assert_eq!(can_play_in_pieces("audio/mp4; codecs=\"mp4a.40.2\""), Some(Container::Mp4));
    }
}
