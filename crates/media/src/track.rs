//! What a file says about the pictures and the sound inside of it.

use std::sync::Arc;
use std::time::Duration;

use symphonia::core::codecs::audio::{AudioCodecId, AudioCodecParameters};

/// Microseconds. Every time in this crate is one, whatever the file counts in.
pub type Micros = i64;

pub const SECOND: Micros = 1_000_000;

/// The same time always becomes the same number, so that a film ends exactly at its length.
pub fn seconds(time: Micros) -> f64 {
    let gone = Duration::from_micros(time.unsigned_abs()).as_secs_f64();
    if time < 0 { -gone } else { gone }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    Picture,
    Sound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Codec {
    H264,
    Vp8,
    Vp9,
    Av1,
    Aac,
    Opus,
    Vorbis,
    Mp3,
    Flac,
    /// Sound that isn't packed at all. The number says how to read it, in the words of `symphonia`.
    Plain(AudioCodecId),
    /// One that we can't open, such as HEVC, Dolby, or anything encrypted.
    Unknown([u8; 4]),
}

/// Whether this program unpacks H.264 and AAC. `build.rs` decides that.
pub(crate) const H264_AND_AAC: bool = cfg!(h264_and_aac);

impl Codec {
    pub fn is_known(self) -> bool {
        match self {
            Self::Unknown(_) => false,
            Self::H264 | Self::Aac => H264_AND_AAC,
            _ => true,
        }
    }

    /// Its name for people who read the log.
    pub fn name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Vp8 => "VP8",
            Self::Vp9 => "VP9",
            Self::Av1 => "AV1",
            Self::Aac => "AAC",
            Self::Opus => "Opus",
            Self::Vorbis => "Vorbis",
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::Plain(_) => "PCM",
            Self::Unknown(_) => "unknown",
        }
    }
}

/// Which formula turns the brightness and colour of a video into red, green and blue.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Matrix {
    /// The file doesn't say. Small videos then use the old formula, and large ones the one of HD.
    #[default]
    Unsaid,
    /// The numbers are green, blue and red already.
    Identity,
    Bt601,
    Bt709,
    Bt2020,
}

impl Matrix {
    /// From the number that all formats share (ISO/IEC 23091-2).
    pub(crate) fn from_number(number: u64) -> Self {
        match number {
            0 => Self::Identity,
            1 => Self::Bt709,
            5..=7 => Self::Bt601,
            9 | 10 => Self::Bt2020,
            _ => Self::Unsaid,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Colour {
    pub matrix: Matrix,
    /// Black is 0 and white 255, instead of 16 and 235.
    pub full: Option<bool>,
}

impl Colour {
    /// Uses what `other` says wherever this says nothing.
    #[must_use]
    pub(crate) fn or(self, other: Self) -> Self {
        Self {
            matrix: if self.matrix == Matrix::Unsaid { other.matrix } else { self.matrix },
            full: self.full.or(other.full),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    /// The number that the file gave it.
    pub id: u64,
    pub kind: Kind,
    pub codec: Codec,
    /// What the decoder has to know before the first packet, in the form that the codec uses.
    pub setup: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    /// How far the picture has to be turned clockwise, in quarters. Phones film sideways.
    pub quarter_turns: u8,
    pub colour: Colour,
    pub rate: u32,
    pub channels: u16,
    /// Everything about the sound, for files that `symphonia` read.
    pub(crate) params: Option<Arc<AudioCodecParameters>>,
}

impl Track {
    pub(crate) fn new(id: u64, kind: Kind, codec: Codec) -> Self {
        Self {
            id,
            kind,
            codec,
            setup: Arc::new([]),
            width: 0,
            height: 0,
            quarter_turns: 0,
            colour: Colour::default(),
            rate: 0,
            channels: 0,
            params: None,
        }
    }

    /// Whether the same decoder can go on with it.
    pub(crate) fn is_unpacked_like(&self, other: &Self) -> bool {
        self.codec == other.codec
            && self.setup == other.setup
            && (self.rate, self.channels) == (other.rate, other.channels)
    }

    /// Its size as people see it, once it is turned.
    pub fn upright(&self) -> (u32, u32) {
        if self.quarter_turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// A picture or a bit of sound, still packed.
#[derive(Clone, Debug)]
pub struct Packet {
    pub track: u64,
    /// When to show or play it.
    pub at: Micros,
    /// When to unpack it. Pictures can need a later one first.
    pub unpack_at: Micros,
    pub length: Micros,
    /// It can be unpacked without the ones before.
    pub key: bool,
    /// Every packet that follows is shown at this time or later, so earlier pictures can go out.
    pub rest_from: Micros,
    /// How much of the sound inside of it counts, if not all of it.
    pub most: Option<Micros>,
    pub data: Arc<[u8]>,
    /// The track that it belongs to, if that can change in the middle of a film.
    pub setup: Option<Arc<Track>>,
}

impl Packet {
    pub fn end(&self) -> Micros {
        self.at.saturating_add(self.length)
    }
}

/// What stands at the start of a file.
#[derive(Clone, Debug, Default)]
pub struct Head {
    pub tracks: Vec<Track>,
    /// `None` for one that never ends, or that doesn't say.
    pub length: Option<Micros>,
}

impl Head {
    /// The first track of a kind that we can play.
    pub fn first(&self, kind: Kind) -> Option<&Track> {
        self.tracks.iter().find(|track| track.kind == kind && track.codec.is_known())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Broken {
    /// The file breaks the rules of its format.
    File(&'static str),
    /// Nothing in it that we can play.
    Unknown,
    /// Someone wants another part of the file, or closed it.
    Stopped,
    /// The network gave up.
    Lost,
}

impl std::fmt::Display for Broken {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(why) => out.write_str(why),
            Self::Unknown => out.write_str("a kind of file that Hedgewren can't play"),
            Self::Stopped => out.write_str("stopped"),
            Self::Lost => out.write_str("the rest of the file didn't arrive"),
        }
    }
}

impl std::error::Error for Broken {}

/// More than a thousand years. No time gets larger, so adding a few of them can't run over.
const FOREVER: Micros = 1 << 55;

/// `count` in a clock with `scale` ticks each second, as microseconds.
pub(crate) fn micros(count: i64, scale: u32) -> Micros {
    let exact = i128::from(count) * i128::from(SECOND) / i128::from(scale.max(1));
    let forever = i128::from(FOREVER);
    // Always fits after this.
    Micros::try_from(exact.clamp(-forever, forever)).unwrap_or(0)
}
