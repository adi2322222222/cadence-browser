use std::sync::OnceLock;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    CMSH264DecoderMFT, CODECAPI_AVLowLatencyMode, IMFMediaType, IMFTransform, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MINIMUM_DISPLAY_APERTURE, MFMediaType_Video, MFVideoFormat_H264,
    MFVideoFormat_NV12,
};
use windows::core::{Result, w};

use crate::machine::{Machine, find, media_type};

/// A picture. The two colours have half as many rows and columns.
pub struct Frame {
    /// The number that came with its packed bytes.
    pub at: i64,
    pub width: usize,
    pub height: usize,
    /// Brightness, blue and red, without room between the rows.
    pub planes: [Vec<u8>; 3],
}

pub struct H264(Machine);

fn transform() -> Result<IMFTransform> {
    find(w!("msmpeg2vdec.dll"), &CMSH264DecoderMFT)
}

/// Whether this Windows has the decoder. The first question takes a few milliseconds.
pub fn has_h264() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| transform().is_ok())
}

impl H264 {
    pub fn new() -> Result<Self> {
        let transform = transform()?;
        // Pictures come out as soon as they are ready. Old versions don't know this and work without.
        // SAFETY: this only sets a number.
        unsafe {
            if let Ok(wishes) = transform.GetAttributes() {
                let _ = wishes.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
        }
        let input = media_type(&MFMediaType_Video, &MFVideoFormat_H264)?;
        Ok(Self(Machine::new(transform, &input, MFVideoFormat_NV12)?))
    }

    /// Unpacks the parts of one picture, each with a mark (0, 0, 1) in front. The pictures that are ready
    /// then can be older ones.
    pub fn unpack(&mut self, data: &[u8], at: i64) -> Result<Vec<Frame>> {
        self.0.push(data, at)?;
        self.ready()
    }

    /// All pictures that are still inside.
    pub fn finish(&mut self) -> Result<Vec<Frame>> {
        self.0.drain()?;
        self.ready()
    }

    fn ready(&mut self) -> Result<Vec<Frame>> {
        let mut frames = Vec::new();
        while let Some(frame) = self.0.pull(frame)? {
            frames.push(frame);
        }
        Ok(frames)
    }
}

/// Which part of the picture is there to be seen: left, top, width and height. The rest only fills up
/// the last blocks.
fn visible(kind: &IMFMediaType) -> Option<[usize; 4]> {
    // `MFVideoArea`: two numbers with a fraction in front, and two larger ones.
    let mut area = [0; 16];
    // SAFETY: the function gets the size of the place together with it.
    unsafe { kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None) }.ok()?;
    let small = |at: usize| usize::try_from(i16::from_le_bytes([area[at], area[at + 1]])).ok();
    let large = |at: usize| {
        let bytes = [area[at], area[at + 1], area[at + 2], area[at + 3]];
        usize::try_from(i32::from_le_bytes(bytes)).ok()
    };
    Some([small(2)?, small(6)?, large(8)?, large(12)?])
}

fn frame(kind: &IMFMediaType, bytes: &[u8], at: i64) -> Result<Frame> {
    // SAFETY: these only read numbers.
    let (size, stride) =
        unsafe { (kind.GetUINT64(&MF_MT_FRAME_SIZE)?, kind.GetUINT32(&MF_MT_DEFAULT_STRIDE)) };
    let (wide, high) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
    let stride = stride.map_or(wide, |stride| stride as usize);
    let [left, top, width, height] = visible(kind).unwrap_or([0, 0, wide, high]);
    cut(bytes, stride, high, [left, top, width, height])
        .filter(|_| left + width <= wide && top + height <= high && wide <= stride)
        .map(|planes| Frame { at, width, height, planes })
        .ok_or_else(|| E_FAIL.into())
}

/// Cuts the visible part out of a picture in the form NV12: all of the brightness, and then rows in which
/// blue and red take turns.
fn cut(
    bytes: &[u8],
    stride: usize,
    high: usize,
    [left, top, width, height]: [usize; 4],
) -> Option<[Vec<u8>; 3]> {
    let (bright, colours) = bytes.split_at_checked(stride.checked_mul(high)?)?;
    let mut light = Vec::with_capacity(width.checked_mul(height)?);
    for row in bright.chunks_exact(stride.max(1)).skip(top).take(height) {
        light.extend(row.get(left..left.checked_add(width)?)?);
    }
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    let mut blue = Vec::with_capacity(half_width * half_height);
    let mut red = Vec::with_capacity(half_width * half_height);
    for row in colours.chunks(stride.max(1)).skip(top / 2).take(half_height) {
        let start = left / 2 * 2;
        let (pairs, _) = row.get(start..start + half_width * 2)?.as_chunks::<2>();
        blue.extend(pairs.iter().map(|pair| pair[0]));
        red.extend(pairs.iter().map(|pair| pair[1]));
    }
    let whole = light.len() == width * height && red.len() == half_width * half_height;
    whole.then_some([light, blue, red])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_out_what_is_there_to_be_seen() {
        // Four rows of brightness with six bytes each, and two rows of colours.
        let bytes: Vec<u8> = (0..36).collect();
        let [light, blue, red] = cut(&bytes, 6, 4, [2, 0, 2, 3]).unwrap();
        assert_eq!(light, [2, 3, 8, 9, 14, 15]);
        assert_eq!((blue, red), (vec![26, 32], vec![27, 33]));
        assert!(cut(&bytes, 6, 4, [5, 0, 2, 3]).is_none());
        assert!(cut(&bytes, 6, 4, [0, 2, 2, 3]).is_none());
        assert!(cut(&bytes[..30], 6, 4, [0, 0, 2, 4]).is_none());
        assert!(cut(&bytes, 0, 4, [0, 0, 2, 4]).is_none());
        assert!(cut(&bytes, usize::MAX, 4, [0, 0, 2, 4]).is_none());
    }
}
