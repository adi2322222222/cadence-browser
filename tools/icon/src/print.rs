//! Prints the icon in dots, the way the pictures on the start page are printed.

use resvg::usvg::Error;

use crate::inks::Inks;
use crate::wren::{Part, Shape, WIDE, parts};

/// Which dots of a square of four by four take the next ink first.
const ORDER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// How many places of a dot are looked at, in each direction.
const PLACES: usize = 8;

/// What changes with the size, so that a small icon isn't just a shrunk one.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub shape: Shape,
    /// The middle of the eye.
    pub eye: [f64; 2],
    /// How many dots wide the eye is.
    pub eye_dots: u8,
    /// How few dots mix two inks.
    pub edge: f64,
}

/// Prints it `size` dots wide: red, green and blue of each dot, from the upper left. It fills the
/// whole square, and `main.rs` cuts the disc out.
pub fn print(inks: &Inks, look: &Look, size: usize) -> Result<Vec<[u8; 3]>, Error> {
    let places = parts(look.shape, (size * PLACES) as u32)?;
    let ink = |index: usize| {
        let (x, y) = (index % size, index / size);
        let part = if is_eye(look, size, x, y) { Part::Stripe } else { part(&places, size, x, y) };
        let row = inks.of(part);
        let to_picture = |dot: usize| (dot as f64 + 0.5) * WIDE / size as f64;
        // Below 1, so that the last step is never above the last ink.
        let along = along(part, to_picture(x), to_picture(y)).clamp(0.0, 0.9999);
        let step = along * (row.len() - 1) as f64;
        let order = (f64::from(ORDER[y % 4][x % 4]) + 0.5) / 16.0;
        let is_next = (step.fract() - 0.5) * look.edge + 0.5 > order;
        let ink = row[(step as usize + usize::from(is_next)).min(row.len() - 1)];
        let [_, red, green, blue] = ink.to_be_bytes();
        [red, green, blue]
    };
    Ok((0..size * size).map(ink).collect())
}

/// What most of a dot shows decides what it is, so that small things keep their edges.
fn part(places: &[Part], size: usize, x: usize, y: usize) -> Part {
    let place = |index: usize| {
        let (across, down) = (x * PLACES + index % PLACES, y * PLACES + index / PLACES);
        places[down * size * PLACES + across]
    };
    let count = |part: &Part| (0..PLACES * PLACES).filter(|index| place(*index) == *part).count();
    let all = [Part::Hedge, Part::Stripe, Part::Rib, Part::Wing, Part::Bird, Part::Sun];
    all.into_iter().max_by_key(count).expect("a list that isn't empty")
}

/// The eye sits right on the dots, or it would be a crooked spot. If it is an odd number of them
/// wide, its middle is in the middle of one.
fn is_eye(look: &Look, size: usize, x: usize, y: usize) -> bool {
    let odd = f64::from(look.eye_dots % 2) / 2.0;
    let [eye_x, eye_y] = look.eye.map(|at| (at * size as f64 / WIDE - odd).round() + odd);
    let away = (x as f64 + 0.5 - eye_x).hypot(y as f64 + 0.5 - eye_y);
    away <= f64::from(look.eye_dots) / 2.0
}

/// How far a place is on the way from the first ink of a part to the last one.
fn along(part: Part, x: f64, y: f64) -> f64 {
    let line = |[from_x, from_y]: [f64; 2], [to_x, to_y]: [f64; 2]| {
        let (wide, high) = (to_x - from_x, to_y - from_y);
        ((x - from_x) * wide + (y - from_y) * high) / (wide * wide + high * high)
    };
    match part {
        // It shines from behind the head, so that the beak and the breast stand out.
        Part::Sun => ((x - 150.0).hypot(y - 112.0) - 20.0) / 140.0,
        Part::Bird => line([60.0, 40.0], [140.0, 190.0]),
        Part::Wing => line([70.0, 110.0], [120.0, 176.0]),
        Part::Hedge => line([0.0, 186.0], [0.0, 248.0]),
        Part::Rib | Part::Stripe => 0.0,
    }
}
