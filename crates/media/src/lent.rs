//! H.264 and AAC. Who gives a decoder for these two to others can need a licence for patents, so on Windows
//! we use the ones that come with it. The program that people download has no other. Everywhere else, for
//! development, there are decoders in Rust.

use crate::track::Micros;

/// A picture as it comes out of the decoder: the brightness, blue and red, without room between the rows.
pub(crate) struct Frame {
    pub at: Micros,
    pub width: usize,
    pub height: usize,
    pub planes: [Vec<u8>; 3],
}

/// Sound as it comes out of the decoder.
#[derive(Default)]
pub(crate) struct Block {
    pub at: Option<Micros>,
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
}

/// Packets in files that end in `.aac` start with a head of their own (ISO/IEC 13818-7, 6.2). Turns it
/// into the setup that other files have only once, and gives back the rest.
#[cfg(any(windows, test))]
fn split_head(data: &[u8]) -> Option<([u8; 2], &[u8])> {
    let [0xff, second, third, fourth, ..] = *data else { return None };
    let (kind, rate) = ((third >> 6) + 1, third >> 2 & 15);
    let channels = (third & 1) << 2 | fourth >> 6;
    let setup = [kind << 3 | rate >> 1, rate << 7 | channels << 3];
    // Two more bytes if there is a sum to check.
    Some((setup, data.get(if second & 1 == 1 { 7 } else { 9 }..)?))
}

#[cfg(windows)]
pub(crate) use windows::*;

#[cfg(windows)]
mod windows {
    use hedgewren_decoders as theirs;

    use super::{Block, Frame};
    use crate::track::Micros;

    pub(crate) use theirs::{has_aac, has_h264};

    /// Windows counts in steps of 100 nanoseconds.
    const STEPS: i64 = 10;

    pub(crate) struct H264(theirs::H264);

    impl H264 {
        pub fn new() -> Result<Self, String> {
            theirs::H264::new().map(Self).map_err(|error| error.to_string())
        }

        /// What comes out can be from earlier packets.
        pub fn unpack(&mut self, data: &[u8], at: Micros) -> Result<Vec<Frame>, String> {
            frames(self.0.unpack(data, at.saturating_mul(STEPS)))
        }

        pub fn finish(&mut self) -> Result<Vec<Frame>, String> {
            frames(self.0.finish())
        }
    }

    fn frames(found: Result<Vec<theirs::Frame>, theirs::Error>) -> Result<Vec<Frame>, String> {
        let found = found.map_err(|error| error.to_string())?;
        let ours = |frame: theirs::Frame| {
            let theirs::Frame { at, width, height, planes } = frame;
            Frame { at: at / STEPS, width, height, planes }
        };
        Ok(found.into_iter().map(ours).collect())
    }

    pub(crate) struct Aac {
        decoder: Option<theirs::Aac>,
        /// What the head of the last packet said, if they have heads.
        said: Option<[u8; 2]>,
        with_heads: bool,
    }

    impl Aac {
        /// Without a setup, each packet has a head of its own.
        pub fn new(setup: &[u8]) -> Option<Self> {
            let with_heads = setup.is_empty();
            let decoder = if with_heads { None } else { Some(theirs::Aac::new(setup).ok()?) };
            Some(Self { decoder, said: None, with_heads })
        }

        pub fn unpack(&mut self, mut data: &[u8], at: Micros) -> Result<Block, String> {
            if self.with_heads {
                let (setup, rest) = super::split_head(data).ok_or("a packet without a head")?;
                if self.said != Some(setup) {
                    self.decoder = theirs::Aac::new(&setup).ok();
                    self.said = Some(setup);
                }
                data = rest;
            }
            let decoder = self.decoder.as_mut().ok_or("a kind that Windows can't unpack")?;
            let blocks = decoder.unpack(data, at.saturating_mul(STEPS));
            let mut all = Block::default();
            for block in blocks.map_err(|error| error.to_string())? {
                if (block.channels, block.rate) != (all.channels, all.rate) {
                    // The rest of the old kind is a few milliseconds long.
                    all.samples.clear();
                    (all.channels, all.rate) = (block.channels, block.rate);
                    all.at = Some(block.at / STEPS);
                }
                all.samples.extend(block.samples);
            }
            Ok(all)
        }
    }
}

#[cfg(not(windows))]
pub(crate) use ours::*;

#[cfg(not(windows))]
mod ours {
    use super::{Block, Frame};
    use crate::track::Micros;

    pub(crate) fn has_h264() -> bool {
        true
    }

    pub(crate) fn has_aac() -> bool {
        true
    }

    #[derive(Default)]
    pub(crate) struct H264(rusty_h264_decoder::Decoder);

    impl H264 {
        pub fn new() -> Result<Self, String> {
            Ok(Self::default())
        }

        pub fn unpack(&mut self, data: &[u8], at: Micros) -> Result<Vec<Frame>, String> {
            let frame = self.0.decode(data).map_err(|error| error.to_string())?;
            let frame = frame.map(|frame| Frame {
                at,
                width: frame.width,
                height: frame.height,
                planes: [frame.y, frame.u, frame.v],
            });
            Ok(frame.into_iter().collect())
        }

        pub fn finish(&mut self) -> Result<Vec<Frame>, String> {
            Ok(Vec::new())
        }
    }

    #[derive(Default)]
    pub(crate) struct Aac(rusty_aac::AacDecoder);

    impl Aac {
        pub fn new(setup: &[u8]) -> Option<Self> {
            if setup.is_empty() {
                return Some(Self::default());
            }
            rusty_aac::AacDecoder::with_config_bytes(setup).ok().map(Self)
        }

        pub fn unpack(&mut self, data: &[u8], _: Micros) -> Result<Block, String> {
            match self.0.decode(data, None) {
                Ok(audio) => Ok(Block {
                    at: None,
                    samples: audio.samples,
                    channels: audio.channels.into(),
                    rate: audio.sample_rate,
                }),
                Err(rusty_aac::Error::Again) => Ok(Block::default()),
                Err(error) => Err(error.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_the_head_of_a_packet_into_a_setup() {
        // AAC-LC with 44,100 and two channels, without and with a sum.
        let mut packet = [0xff, 0xf1, 0x50, 0x80, 0x01, 0x7f, 0xfc, 1, 2, 3];
        assert_eq!(split_head(&packet), Some(([0x12, 0x10], &[1, 2, 3][..])));
        packet[1] = 0xf0;
        assert_eq!(split_head(&packet), Some(([0x12, 0x10], &[3][..])));
        assert_eq!(split_head(&packet[..8]), None);
        assert_eq!(split_head(&[]), None);
    }
}
