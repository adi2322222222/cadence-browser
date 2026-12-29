//! Unpacks sound and makes it ready to play: two channels, 48,000 samples each second, without gaps.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, well_known as known,
};

use crate::resample::{Frame, RATE, Resampler};
use crate::track::{Broken, Codec, Micros, Packet, SECOND, Track};

/// A clock in a file can be this wrong before we do something about it.
const NEAR: Micros = 40_000;
/// The longest silence that we play. After that, the sound goes on earlier than the file says.
const LONGEST_GAP: Micros = 10 * SECOND;
const MOST_BROKEN: u32 = 200;

enum Decoder {
    #[cfg(h264_and_aac)]
    Aac(Box<rusty_aac::AacDecoder>),
    Opus {
        decoder: Box<opus_decoder::OpusMultistreamDecoder>,
        channels: usize,
        louder: f32,
    },
    Other(Box<dyn AudioDecoder>),
}

/// Who speaks where, in files with more than two channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Order {
    /// Left, right, centre, bass, back left, back right.
    Wave,
    /// Left, centre, right, back left, back right, bass.
    Xiph,
    /// Centre, left, right, back left, back right, bass.
    Aac,
}

impl Order {
    /// How much a channel counts on the left and on the right.
    fn share(self, channel: usize, count: usize) -> [f32; 2] {
        const LEFT: Frame = [1.0, 0.0];
        const RIGHT: Frame = [0.0, 1.0];
        const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
        const BOTH: Frame = [HALF, HALF];
        const BACK_LEFT: Frame = [HALF, 0.0];
        const BACK_RIGHT: Frame = [0.0, HALF];
        const BACK: Frame = [0.5, 0.5];
        const BASS: Frame = [0.0, 0.0];
        let places: &[Frame] = match (count, self) {
            (4, Self::Aac) => &[BOTH, LEFT, RIGHT, BOTH],
            (4, _) => &[LEFT, RIGHT, BACK_LEFT, BACK_RIGHT],
            (3 | 5, Self::Wave) => &[LEFT, RIGHT, BOTH, BACK_LEFT, BACK_RIGHT],
            (7, Self::Wave) => &[LEFT, RIGHT, BOTH, BASS, BACK, BACK_LEFT, BACK_RIGHT],
            (_, Self::Wave) => {
                &[LEFT, RIGHT, BOTH, BASS, BACK_LEFT, BACK_RIGHT, BACK_LEFT, BACK_RIGHT]
            }
            (7, Self::Xiph) => &[LEFT, BOTH, RIGHT, BACK_LEFT, BACK_RIGHT, BACK, BASS],
            (8, Self::Xiph) => {
                &[LEFT, BOTH, RIGHT, BACK_LEFT, BACK_RIGHT, BACK_LEFT, BACK_RIGHT, BASS]
            }
            (_, Self::Xiph) => &[LEFT, BOTH, RIGHT, BACK_LEFT, BACK_RIGHT, BASS],
            _ => &[BOTH, LEFT, RIGHT, BACK_LEFT, BACK_RIGHT, BASS],
        };
        places.get(channel).copied().unwrap_or(BASS)
    }
}

/// Puts any number of channels onto two.
fn mix(samples: &[f32], channels: usize, order: Order, out: &mut Vec<Frame>) {
    match channels {
        0 => {}
        1 => out.extend(samples.iter().map(|sample| [*sample; 2])),
        2 => out.extend(samples.as_chunks::<2>().0),
        _ => {
            let shares: Vec<Frame> =
                (0..channels).map(|channel| order.share(channel, channels)).collect();
            // Quieter by as much as all of them together could be too loud.
            let most = shares.iter().map(|share| share[0]).sum::<f32>().max(1.0);
            out.extend(samples.chunks_exact(channels).map(|frame| {
                let mut both = [0.0; 2];
                for (sample, share) in frame.iter().zip(&shares) {
                    both[0] += sample * share[0] / most;
                    both[1] += sample * share[1] / most;
                }
                both
            }));
        }
    }
}

fn opus(setup: &[u8], channels: u16) -> Option<Decoder> {
    let wrong = |_| ();
    if setup.len() < 19 {
        let channels = usize::from(channels.clamp(1, 2));
        let decoder = opus_decoder::OpusMultistreamDecoder::new(
            RATE,
            channels,
            1,
            channels - 1,
            &[0, 1][..channels],
        );
        return Some(Decoder::Opus {
            decoder: Box::new(decoder.map_err(wrong).ok()?),
            channels,
            louder: 1.0,
        });
    }
    let channels = usize::from(setup[9]);
    let louder = i16::from_le_bytes([setup[16], setup[17]]);
    let louder = 10_f32.powf(f32::from(louder) / 256.0 / 20.0);
    let decoder = if setup[18] == 0 {
        let channels = channels.clamp(1, 2);
        opus_decoder::OpusMultistreamDecoder::new(
            RATE,
            channels,
            1,
            channels - 1,
            &[0, 1][..channels],
        )
    } else {
        let (streams, pairs) = (*setup.get(19)?, *setup.get(20)?);
        let places = setup.get(21..21 + channels).filter(|_| channels <= 8)?;
        opus_decoder::OpusMultistreamDecoder::new(
            RATE,
            channels,
            streams.into(),
            pairs.into(),
            places,
        )
    };
    Some(Decoder::Opus { decoder: Box::new(decoder.map_err(wrong).ok()?), channels, louder })
}

fn decoder(track: &Track) -> Option<Decoder> {
    let codec = match track.codec {
        #[cfg(h264_and_aac)]
        Codec::Aac if track.setup.is_empty() => return Some(Decoder::Aac(Box::default())),
        #[cfg(h264_and_aac)]
        Codec::Aac => {
            return Some(Decoder::Aac(Box::new(
                rusty_aac::AacDecoder::with_config_bytes(&track.setup).ok()?,
            )));
        }
        Codec::Opus => return opus(&track.setup, track.channels),
        Codec::Vorbis => known::CODEC_ID_VORBIS,
        Codec::Mp3 => known::CODEC_ID_MP3,
        Codec::Flac => known::CODEC_ID_FLAC,
        Codec::Plain(id) => id,
        _ => return None,
    };
    let params = match &track.params {
        Some(params) => params.as_ref().clone(),
        None => {
            let mut params = AudioCodecParameters::new();
            params.for_codec(codec).with_sample_rate(track.rate);
            if !track.setup.is_empty() {
                params.with_extra_data(track.setup.as_ref().into());
            }
            params
        }
    };
    let options = AudioDecoderOptions::default().gapless(false);
    symphonia::default::get_codecs().make_audio_decoder(&params, &options).ok().map(Decoder::Other)
}

pub(crate) struct Sound {
    track: Track,
    decoder: Decoder,
    order: Order,
    resampler: Resampler,
    rate: u32,
    /// When the next sample is due, if anything was unpacked since the start.
    due: Option<Micros>,
    /// Nothing before this time is played.
    from: Micros,
    broken: u32,
    any: bool,
}

/// A bit of sound that is ready.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ready {
    pub at: Micros,
    pub frames: Vec<Frame>,
}

/// How long some samples take.
pub(crate) fn length(frames: usize) -> Micros {
    frames as Micros * SECOND / Micros::from(RATE)
}

fn frames(length: Micros) -> usize {
    usize::try_from(length.max(0) * Micros::from(RATE) / SECOND).unwrap_or(0)
}

impl Sound {
    pub fn new(track: &Track) -> Result<Self, Broken> {
        Ok(Self {
            decoder: decoder(track).ok_or(Broken::File("a broken head of the sound"))?,
            order: match track.codec {
                Codec::Aac => Order::Aac,
                Codec::Opus | Codec::Vorbis => Order::Xiph,
                _ => Order::Wave,
            },
            track: track.clone(),
            resampler: Resampler::new(RATE),
            rate: RATE,
            due: None,
            from: Micros::MIN,
            broken: 0,
            any: false,
        })
    }

    /// The next packet comes from another place, and nothing before `from` is played.
    pub fn reset(&mut self, from: Micros) {
        match &mut self.decoder {
            Decoder::Other(decoder) => decoder.reset(),
            // These have no other way to forget.
            _ => {
                if let Some(new) = decoder(&self.track) {
                    self.decoder = new;
                }
            }
        }
        self.resampler.reset();
        self.due = None;
        self.from = from;
    }

    pub fn track(&self) -> &Track {
        &self.track
    }

    /// Goes on with another track, without a gap.
    pub fn change(&mut self, track: &Track) -> Result<(), Broken> {
        let (due, from) = (self.due, self.from);
        *self = Self::new(track)?;
        (self.due, self.from) = (due, from);
        Ok(())
    }

    /// Unpacks a packet. What comes out follows what came out before without a gap.
    pub fn unpack(&mut self, packet: &Packet) -> Result<Ready, Broken> {
        let decoder = &mut self.decoder;
        // As with videos: a broken file must not end the page.
        let unpacked = catch_unwind(AssertUnwindSafe(|| unpack(decoder, packet)));
        let (samples, channels, rate) = match unpacked {
            Ok(Ok(unpacked)) => unpacked,
            result => {
                if let Ok(Err(why)) = &result {
                    log::debug!(
                        "A packet of {} at {} can't be unpacked: {why}",
                        self.track.codec.name(),
                        packet.at
                    );
                }
                self.broken += 1;
                if self.broken > MOST_BROKEN || (!self.any && self.broken > 20) {
                    return Err(Broken::File("sound that can't be unpacked"));
                }
                if result.is_err() {
                    self.reset(self.from);
                }
                return Ok(Ready::default());
            }
        };
        self.broken = 0;
        if channels == 0 || rate == 0 || samples.is_empty() {
            return Ok(Ready::default());
        }
        self.any = true;
        if rate != self.rate {
            self.rate = rate;
            self.resampler = Resampler::new(rate);
        }
        let mut both = Vec::with_capacity(samples.len() / channels);
        mix(&samples, channels, self.order, &mut both);
        if let Some(most) = packet.most {
            both.truncate(usize::try_from(most.max(0) * Micros::from(rate) / SECOND).unwrap_or(0));
        }
        for frame in both.iter_mut().flatten() {
            // Some files hold numbers that aren't any.
            if !frame.is_finite() {
                *frame = 0.0;
            }
        }
        let mut ready = Vec::new();
        self.resampler.push(&both, &mut ready);
        Ok(self.line_up(packet.at, ready))
    }

    /// Fills gaps with silence and leaves out what comes twice.
    fn line_up(&mut self, at: Micros, mut ready: Vec<Frame>) -> Ready {
        let mut at = match self.due {
            None => at,
            Some(due) => {
                let gap = at - due;
                if gap > NEAR && gap <= LONGEST_GAP {
                    ready.splice(..0, std::iter::repeat_n([0.0; 2], frames(gap)));
                } else if gap < -NEAR {
                    ready.drain(..frames(-gap).min(ready.len()));
                }
                if gap > LONGEST_GAP { at } else { due }
            }
        };
        self.due = Some(at + length(ready.len()));
        if at < self.from {
            let early = frames(self.from.saturating_sub(at)).min(ready.len());
            ready.drain(..early);
            at += length(early);
        }
        Ready { at, frames: ready }
    }
}

fn unpack(decoder: &mut Decoder, packet: &Packet) -> Result<(Vec<f32>, usize, u32), String> {
    match decoder {
        #[cfg(h264_and_aac)]
        Decoder::Aac(decoder) => match decoder.decode(&packet.data, None) {
            Ok(audio) => Ok((audio.samples, audio.channels.into(), audio.sample_rate)),
            Err(rusty_aac::Error::Again) => Ok((Vec::new(), 0, 0)),
            Err(error) => Err(error.to_string()),
        },
        Decoder::Opus { decoder, channels, louder } => {
            // 120 ms, the longest that a packet can be.
            let mut samples = vec![0.0; 5760 * *channels];
            let count = decoder
                .decode_float(&packet.data, &mut samples, false)
                .map_err(|error| error.to_string())?;
            samples.truncate(count * *channels);
            if (*louder - 1.0).abs() > 1e-6 {
                samples.iter_mut().for_each(|sample| *sample *= *louder);
            }
            Ok((samples, *channels, RATE))
        }
        Decoder::Other(decoder) => {
            let packet = symphonia::core::packet::Packet::new(
                0,
                0.into(),
                0_u64.into(),
                packet.data.as_ref(),
            );
            let audio = decoder.decode(&packet).map_err(|error| error.to_string())?;
            let (channels, rate) = (audio.spec().channels().count(), audio.spec().rate());
            let mut samples = Vec::new();
            audio.copy_to_vec_interleaved(&mut samples);
            Ok((samples, channels, rate))
        }
    }
}

/// What Vorbis needs to start: three heads. WebM packs all of them into one, and the second one, with
/// the title, is of no use.
pub(crate) fn vorbis_heads(packed: &[u8]) -> Option<Arc<[u8]>> {
    let (&count, mut rest) = packed.split_first()?;
    if count != 2 {
        return None;
    }
    let mut size = || {
        let mut size = 0;
        loop {
            let (&byte, next) = rest.split_first()?;
            rest = next;
            size += usize::from(byte);
            if byte != 255 {
                return Some(size);
            }
        }
    };
    let (first, second) = (size()?, size()?);
    let (one, rest) = rest.split_at_checked(first)?;
    let (_, three) = rest.split_at_checked(second)?;
    Some([one, three].concat().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Kind;

    fn plain() -> Sound {
        let mut track = Track::new(1, Kind::Sound, Codec::Opus);
        track.channels = 2;
        Sound::new(&track).unwrap()
    }

    #[test]
    fn silence_fills_a_gap() {
        let mut sound = plain();
        let first = sound.line_up(0, vec![[1.0; 2]; 4800]);
        assert_eq!((first.at, first.frames.len()), (0, 4800));
        // Half a second is missing.
        let second = sound.line_up(600_000, vec![[1.0; 2]; 4800]);
        assert_eq!((second.at, second.frames.len()), (100_000, 24_000 + 4800));
        assert_eq!((second.frames[0], second.frames[24_000]), ([0.0; 2], [1.0; 2]));
        // A clock that is a bit off changes nothing.
        let third = sound.line_up(710_000, vec![[1.0; 2]; 4800]);
        assert_eq!((third.at, third.frames.len()), (700_000, 4800));
        // And what comes twice is played once.
        let fourth = sound.line_up(750_000, vec![[1.0; 2]; 4800]);
        assert_eq!((fourth.at, fourth.frames.len()), (800_000, 2400));
    }

    #[test]
    fn nothing_before_the_start_is_played() {
        let mut sound = plain();
        sound.reset(50_000);
        let ready = sound.line_up(-10_000, vec![[1.0; 2]; 4800]);
        assert_eq!((ready.at, ready.frames.len()), (50_000, 1920));
    }

    #[test]
    fn every_channel_is_heard() {
        for order in [Order::Wave, Order::Xiph, Order::Aac] {
            for channels in 1..=8 {
                let mut out = Vec::new();
                mix(&vec![1.0; channels], channels, order, &mut out);
                let [left, right] = out[0];
                assert!(
                    (left - right).abs() < 1e-6 && (0.99..=1.01).contains(&left),
                    "{order:?} {channels}: {left} {right}"
                );
            }
        }
    }
}
