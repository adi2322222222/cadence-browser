//! Decoded pictures, and how they turn into the colours of a screen.

use crate::track::{Colour, Matrix, Micros};

/// The brightness, or one of the two colours, of every point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Samples {
    Bytes(Vec<u8>),
    /// For videos with 10 or 12 bits for each number.
    Words(Vec<u16>),
}

impl Samples {
    fn len(&self) -> usize {
        match self {
            Self::Bytes(samples) => samples.len(),
            Self::Words(samples) => samples.len(),
        }
    }

    /// One row, eight bits for each number. `room` is only for videos that have more.
    fn row<'a>(&'a self, from: usize, width: usize, depth: u8, room: &'a mut Vec<u8>) -> &'a [u8] {
        match self {
            Self::Bytes(samples) => samples.get(from..from + width).unwrap_or(&[]),
            Self::Words(samples) => {
                let shift = depth.saturating_sub(8);
                room.clear();
                room.extend(
                    samples
                        .get(from..from + width)
                        .unwrap_or(&[])
                        .iter()
                        .map(|word| (word >> shift) as u8),
                );
                room
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picture {
    pub at: Micros,
    pub length: Micros,
    pub width: usize,
    pub height: usize,
    /// Brightness, blue and red, without room between the rows. Without colours, only the first.
    pub planes: Vec<Samples>,
    /// Two points share one colour next to each other, and on top of each other.
    pub halved: (bool, bool),
    pub depth: u8,
    pub colour: Colour,
}

/// How much of each number goes into red, green and blue, ready for sixteen bits.
struct Mix {
    black: i16,
    light: i16,
    red: i16,
    green: (i16, i16),
    blue: i16,
}

impl Mix {
    fn new(matrix: Matrix, full: bool) -> Self {
        // How bright pure red and pure blue are, from the standard of each formula.
        let (red, blue) = match matrix {
            Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Bt2020 => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        let green = 1.0 - red - blue;
        let (light, tint) = if full { (1.0, 1.0) } else { (255.0 / 219.0, 255.0 / 224.0) };
        let tint = |factor: f64| (factor * tint * 8192.0).round() as i16;
        Self {
            black: if full { 0 } else { 16 },
            light: f64::round(light * 16384.0) as i16,
            red: tint(2.0 * (1.0 - red)),
            green: (
                tint(-2.0 * blue * (1.0 - blue) / green),
                tint(-2.0 * red * (1.0 - red) / green),
            ),
            blue: tint(2.0 * (1.0 - blue)),
        }
    }
}

// The next three run for every point of every picture. None of their sums can leave sixteen bits, and
// checking that each time would keep the compiler from doing sixteen points at once.

/// The upper half of a product.
#[inline(always)]
fn upper(a: i16, b: i16) -> i16 {
    (i32::from(a).wrapping_mul(i32::from(b)) >> 16) as i16
}

#[inline(always)]
fn byte(value: i16) -> u8 {
    (value.wrapping_add(16) >> 5).clamp(0, 255) as u8
}

#[inline(always)]
fn point(out: &mut [u8; 4], light: u8, blue: u8, red: u8, mix: &Mix) {
    let light = upper(i16::from(light).wrapping_sub(mix.black) << 7, mix.light);
    // From -128 to 127, times 256.
    let blue = i16::from(blue).wrapping_sub(128) << 8;
    let red = i16::from(red).wrapping_sub(128) << 8;
    let green = upper(blue, mix.green.0).wrapping_add(upper(red, mix.green.1));
    *out = [
        byte(light.wrapping_add(upper(blue, mix.blue))),
        byte(light.wrapping_add(green)),
        byte(light.wrapping_add(upper(red, mix.red))),
        255,
    ];
}

/// Rows with half as many colours as points.
fn half_row(out: &mut [u8], light: &[u8], blue: &[u8], red: &[u8], mix: &Mix) {
    let (out, _) = out.as_chunks_mut::<4>();
    let (pairs, last) = out.as_chunks_mut::<2>();
    let (lights, last_light) = light.as_chunks::<2>();
    for (((pair, light), blue), red) in pairs.iter_mut().zip(lights).zip(blue).zip(red) {
        point(&mut pair[0], light[0], *blue, *red, mix);
        point(&mut pair[1], light[1], *blue, *red, mix);
    }
    if let ([out], [light], Some(blue), Some(red)) = (last, last_light, blue.last(), red.last()) {
        point(out, *light, *blue, *red, mix);
    }
}

fn full_row(out: &mut [u8], light: &[u8], blue: &[u8], red: &[u8], mix: &Mix) {
    let (out, _) = out.as_chunks_mut::<4>();
    for (((out, light), blue), red) in out.iter_mut().zip(light).zip(blue).zip(red) {
        point(out, *light, *blue, *red, mix);
    }
}

impl Picture {
    /// The size of a colour plane.
    fn tint_size(&self) -> (usize, usize) {
        let halve = |size: usize, halved: bool| if halved { size.div_ceil(2) } else { size };
        (halve(self.width, self.halved.0), halve(self.height, self.halved.1))
    }

    /// Whether every plane is as large as the size says.
    pub(crate) fn is_whole(&self) -> bool {
        let (wide, high) = self.tint_size();
        let sizes = [self.width * self.height, wide * high, wide * high];
        self.width > 0
            && self.height > 0
            && matches!(self.planes.len(), 1 | 3)
            && self.planes.iter().zip(sizes).all(|(plane, size)| plane.len() >= size)
    }

    /// Blue, green, red and 255 for every point, turned upright. Returns the size with it.
    pub fn to_screen(&self, quarter_turns: u8) -> (Vec<u8>, usize, usize) {
        let (width, height) = (self.width, self.height);
        if !self.is_whole() {
            return (Vec::new(), 0, 0);
        }
        let matrix = match self.colour.matrix {
            Matrix::Unsaid if height >= 720 => Matrix::Bt709,
            said => said,
        };
        let mix = Mix::new(matrix, self.colour.full.unwrap_or(false));
        let mut screen = vec![0; width * height * 4];
        let (wide, _) = self.tint_size();
        let grey = vec![128; wide];
        let (mut first, mut second, mut third) = (Vec::new(), Vec::new(), Vec::new());
        for (row, out) in screen.chunks_exact_mut(width * 4).enumerate() {
            let light = self.planes[0].row(row * width, width, self.depth, &mut first);
            let from = if self.halved.1 { row / 2 } else { row } * wide;
            let (blue, red) = match &self.planes[..] {
                [_, blue, red] => (
                    blue.row(from, wide, self.depth, &mut second),
                    red.row(from, wide, self.depth, &mut third),
                ),
                _ => (&grey[..], &grey[..]),
            };
            if matrix == Matrix::Identity && !self.halved.0 {
                for (((out, green), blue), red) in
                    out.as_chunks_mut::<4>().0.iter_mut().zip(light).zip(blue).zip(red)
                {
                    *out = [*blue, *green, *red, 255];
                }
            } else if self.halved.0 {
                half_row(out, light, blue, red, &mix);
            } else {
                full_row(out, light, blue, red, &mix);
            }
        }
        turn(screen, width, height, quarter_turns)
    }
}

fn turn(
    screen: Vec<u8>,
    width: usize,
    height: usize,
    quarter_turns: u8,
) -> (Vec<u8>, usize, usize) {
    let (points, _) = screen.as_chunks::<4>();
    match quarter_turns % 4 {
        0 => (screen, width, height),
        2 => (points.iter().rev().flatten().copied().collect(), width, height),
        turns => {
            let mut turned = vec![0; screen.len()];
            for (index, out) in turned.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (row, column) = (index / height, index % height);
                let (from_row, from_column) =
                    if turns == 1 { (height - 1 - column, row) } else { (column, width - 1 - row) };
                *out = points[from_row * width + from_column];
            }
            (turned, height, width)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(light: u8, blue: u8, red: u8, colour: Colour) -> Picture {
        Picture {
            at: 0,
            length: 0,
            width: 3,
            height: 3,
            planes: vec![
                Samples::Bytes(vec![light; 9]),
                Samples::Bytes(vec![blue; 4]),
                Samples::Bytes(vec![red; 4]),
            ],
            halved: (true, true),
            depth: 8,
            colour,
        }
    }

    fn near(picture: &Picture, wanted: [u8; 3]) {
        let (screen, width, height) = picture.to_screen(0);
        assert_eq!((width, height, screen.len()), (3, 3, 36));
        for point in screen.chunks(4) {
            assert_eq!(point[3], 255);
            for (is, wanted) in point.iter().zip(wanted) {
                assert!(is.abs_diff(wanted) <= 2, "{point:?} is not {wanted:?}");
            }
        }
    }

    #[test]
    fn colours_come_out_right() {
        let hd = Colour { matrix: Matrix::Bt709, full: Some(false) };
        let old = Colour { matrix: Matrix::Bt601, full: Some(false) };
        let photo = Colour { matrix: Matrix::Bt601, full: Some(true) };
        near(&flat(16, 128, 128, hd), [0, 0, 0]);
        near(&flat(235, 128, 128, hd), [255, 255, 255]);
        // Pure red, green and blue, in blue, green, red.
        near(&flat(63, 102, 240, hd), [0, 0, 255]);
        near(&flat(173, 42, 26, hd), [0, 255, 0]);
        near(&flat(32, 240, 118, hd), [255, 0, 0]);
        near(&flat(81, 90, 240, old), [0, 0, 255]);
        near(&flat(76, 85, 255, photo), [0, 0, 254]);
        near(&flat(0, 128, 128, photo), [0, 0, 0]);
        // Numbers that no camera makes must not wrap around.
        near(&flat(255, 128, 128, hd), [255, 255, 255]);
        near(&flat(0, 128, 128, hd), [0, 0, 0]);
    }

    #[test]
    fn many_bits_look_the_same() {
        let mut picture = flat(173, 42, 26, Colour { matrix: Matrix::Bt709, full: None });
        picture.depth = 10;
        for plane in &mut picture.planes {
            let Samples::Bytes(bytes) = plane else { unreachable!() };
            *plane = Samples::Words(bytes.iter().map(|byte| u16::from(*byte) << 2).collect());
        }
        near(&picture, [0, 255, 0]);
    }

    #[test]
    fn a_broken_picture_is_empty() {
        let mut picture = flat(1, 2, 3, Colour::default());
        picture.planes[1] = Samples::Bytes(vec![0; 3]);
        assert_eq!(picture.to_screen(0), (Vec::new(), 0, 0));
    }

    #[test]
    fn turns_films_of_phones() {
        // 1 2 3
        // 4 5 6
        let screen: Vec<u8> = (1..=6).flat_map(|number| [number; 4]).collect();
        let first = |(screen, width, height): (Vec<u8>, usize, usize)| {
            (screen.iter().step_by(4).copied().collect::<Vec<_>>(), width, height)
        };
        assert_eq!(first(turn(screen.clone(), 3, 2, 1)), (vec![4, 1, 5, 2, 6, 3], 2, 3));
        assert_eq!(first(turn(screen.clone(), 3, 2, 2)), (vec![6, 5, 4, 3, 2, 1], 3, 2));
        assert_eq!(first(turn(screen, 3, 2, 3)), (vec![3, 6, 2, 5, 1, 4], 2, 3));
    }
}
