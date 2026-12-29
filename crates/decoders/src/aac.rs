use std::sync::OnceLock;

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Media::MediaFoundation::{
    CMSAACDecMFT, IMFTransform, MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_USER_DATA, MFAudioFormat_AAC, MFAudioFormat_Float,
    MFMediaType_Audio,
};
use windows::core::{Result, w};

use crate::machine::{Machine, find, media_type};

/// A bit of sound.
pub struct Block {
    /// The number that came with its packed bytes.
    pub at: i64,
    /// One for each channel, and then the next ones.
    pub samples: Vec<f32>,
    /// Left, right, centre, bass, back left, back right.
    pub channels: usize,
    pub rate: u32,
}

pub struct Aac(Machine);

fn transform() -> Result<IMFTransform> {
    find(w!("msauddecmft.dll"), &CMSAACDecMFT)
}

/// Whether this Windows has the decoder. The first question takes a few milliseconds.
pub fn has_aac() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| transform().is_ok())
}

/// The rates that have a number of their own (ISO/IEC 14496-3, table 1.18).
const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8000,
    7350,
];

/// The rate and the number of channels in the head of an AAC track (ISO/IEC 14496-3, 1.6.2.1).
fn read_setup(setup: &[u8]) -> Option<(u32, u32)> {
    let bits = setup.iter().take(8).fold(0_u64, |bits, byte| (bits << 8) | u64::from(*byte));
    let bits = bits << (8 * (8 - setup.len().min(8)));
    let mut at = 0;
    let mut take = |count: u32| {
        at += count;
        (bits >> (64 - at)) & ((1 << count) - 1)
    };
    if take(5) == 31 {
        take(6);
    }
    let rate = match take(4) {
        15 => take(24) as u32,
        index => *RATES.get(index as usize)?,
    };
    let channels = match take(4) as u32 {
        channels @ 1..=6 => channels,
        7 => 8,
        _ => return None,
    };
    (setup.len() >= 2 && rate > 0).then_some((rate, channels))
}

impl Aac {
    /// `setup` is what stands in the head of the file, the `AudioSpecificConfig`.
    pub fn new(setup: &[u8]) -> Result<Self> {
        let (rate, channels) = read_setup(setup).ok_or(E_INVALIDARG)?;
        let input = media_type(&MFMediaType_Audio, &MFAudioFormat_AAC)?;
        // The end of the structure `HEAACWAVEINFO`: the packets have no heads of their own, and nothing is
        // known about the profile. After it comes the setup.
        let data = [&[0, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0], setup].concat();
        // SAFETY: these only copy numbers.
        unsafe {
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
            input.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            input.SetBlob(&MF_MT_USER_DATA, &data)?;
        }
        Ok(Self(Machine::new(transform()?, &input, MFAudioFormat_Float)?))
    }

    /// Unpacks one packet. What is ready then can be from an earlier one.
    pub fn unpack(&mut self, data: &[u8], at: i64) -> Result<Vec<Block>> {
        self.0.push(data, at)?;
        let mut blocks = Vec::new();
        while let Some(block) = self.0.pull(|kind, bytes, at| {
            // SAFETY: these only read numbers.
            let (channels, rate) = unsafe {
                (
                    kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
                    kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
                )
            };
            let samples =
                bytes.as_chunks().0.iter().map(|four| f32::from_le_bytes(*four)).collect();
            Ok(Block { at, samples, channels: channels as usize, rate })
        })? {
            blocks.push(block);
        }
        Ok(blocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_head_of_a_track() {
        // AAC-LC with 44,100 and two channels, HE-AAC with 24,000, and a rate without a number.
        assert_eq!(read_setup(&[0x12, 0x10]), Some((44_100, 2)));
        assert_eq!(read_setup(&[0x2b, 0x11, 0x88, 0x00]), Some((24_000, 2)));
        assert_eq!(read_setup(&[0x17, 0x80, 0x5d, 0xc0, 0x10]), Some((48_000, 2)));
        assert_eq!(read_setup(&[0x12]), None);
        assert_eq!(read_setup(&[]), None);
        assert_eq!(read_setup(&[0x17, 0xff]), None);
    }
}
