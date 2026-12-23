//! The small picture that a page has for its tab.

use servo::{Image, PixelFormat};

/// The width and height of every icon, in pixels.
pub const ICON_SIZE: usize = 32;

/// Shrinks a picture to [`ICON_SIZE`] and returns its pixels as red, green, blue and opacity.
///
/// The picture comes from the page process, which could be hacked, so nothing about it is sure.
pub(crate) fn shrink(image: &Image) -> Option<Vec<u8>> {
    shrink_pixels(image.width as usize, image.height as usize, image.format, image.data())
}

fn shrink_pixels(width: usize, height: usize, format: PixelFormat, data: &[u8]) -> Option<Vec<u8>> {
    let bytes = match format {
        PixelFormat::K8 => 1,
        PixelFormat::KA8 => 2,
        PixelFormat::RGB8 => 3,
        PixelFormat::RGBA8 | PixelFormat::BGRA8 => 4,
    };
    let needed = width.checked_mul(height)?.checked_mul(bytes)?;
    if needed == 0 || data.len() < needed {
        return None;
    }
    // The colours are already multiplied by the opacity.
    let pixel = |x: usize, y: usize| {
        let start = (y * width + x) * bytes;
        match data[start..start + bytes] {
            [k] => [k, k, k, 255],
            [k, a] => [k, k, k, a],
            [r, g, b] => [r, g, b, 255],
            [b, g, r, a] if format == PixelFormat::BGRA8 => [r, g, b, a],
            [r, g, b, a] => [r, g, b, a],
            _ => unreachable!("there are 1 to 4 bytes"),
        }
    };
    // Every new pixel is the average of the old ones in its place, and at least of one. A page can
    // send a huge picture, so not more than 8 by 8 of them count.
    let places = |index: usize, length: usize| {
        let start = index * length / ICON_SIZE;
        let end = ((index + 1) * length / ICON_SIZE).max(start + 1);
        (start..end).step_by((end - start).div_ceil(8))
    };
    let mut icon = Vec::with_capacity(ICON_SIZE * ICON_SIZE * 4);
    for row in 0..ICON_SIZE {
        for column in 0..ICON_SIZE {
            let mut sum = [0_u32; 4];
            let mut count = 0;
            for y in places(row, height) {
                for x in places(column, width) {
                    for (sum, part) in sum.iter_mut().zip(pixel(x, y)) {
                        *sum += u32::from(part);
                    }
                    count += 1;
                }
            }
            icon.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    Some(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_any_size_become_icons() {
        for (width, height) in [(1, 1), (16, 16), (32, 32), (33, 31), (250, 250), (1000, 3)] {
            let data = [10, 20, 30, 40].repeat(width * height);
            let icon = shrink_pixels(width, height, PixelFormat::BGRA8, &data).unwrap();
            assert_eq!(icon, [30, 20, 10, 40].repeat(ICON_SIZE * ICON_SIZE), "{width}x{height}");
        }
        let grey = shrink_pixels(2, 2, PixelFormat::KA8, &[7, 9].repeat(4)).unwrap();
        assert_eq!(grey[..4], [7, 7, 7, 9]);
    }

    #[test]
    fn pictures_that_lie_about_their_size_are_refused() {
        let data = [0; 64];
        for (width, height) in [(0, 0), (0, 5), (5, 4), (usize::MAX, 2), (1 << 40, 1 << 40)] {
            assert_eq!(shrink_pixels(width, height, PixelFormat::RGBA8, &data), None);
        }
        assert!(shrink_pixels(4, 4, PixelFormat::RGBA8, &data).is_some());
    }
}
