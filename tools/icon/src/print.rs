//! Prints the wren in dots, the way the birds on the start page are printed.

use resvg::usvg::Error;

use crate::inks::Inks;
use crate::wren::{BODY, DRAWN, HEAD, Part, Shape, WIDE, parts};

/// Red, green, blue and alpha of each pixel, from the upper left.
pub type Picture = Vec<[u8; 4]>;

/// Which dots of a square of four by four become lighter first.
const ORDER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// Where the light comes from.
const LAMP: [f64; 3] = [-0.42, -0.62, 0.66];
/// How many places of a dot are looked at, in each direction.
const PLACES: usize = 16;

/// What changes with the size, so that a small icon isn't just a shrunk one.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub shape: Shape,
    /// The middle of the eye, and how many dots wide it is.
    pub eye: [f64; 3],
    /// How far the light in the eye is from its middle, and how wide it is, in dots.
    pub light: Option<[f64; 2]>,
    /// Whether the line around the bird has an ink of its own. Around a small one, every part has
    /// its own darkest ink, because a single dark line would be most of what someone sees.
    pub has_line: bool,
    /// How few dots mix two inks.
    pub edge: f64,
}

#[derive(Clone, Copy, Debug)]
struct Dot {
    part: Part,
    tone: f64,
}

/// Prints it `size` dots wide.
pub fn print(inks: &Inks, look: &Look, size: usize) -> Result<Picture, Error> {
    let places = parts(&look.shape, (size * PLACES) as u32)?;
    let mut dots: Vec<_> = (0..size * size).map(|index| dot(&places, index, size)).collect();
    set_eye(&mut dots, look, size);
    set_line(&mut dots, look, size);
    let ink = |(index, dot): (usize, &Option<Dot>)| {
        let Some(Dot { part, tone }) = *dot else { return [0; 4] };
        let order = (f64::from(ORDER[index / size % 4][index % size % 4]) + 0.5) / 16.0;
        let [red, green, blue] = inks.ink(part, tone, order, look.edge);
        [red, green, blue, 255]
    };
    Ok(dots.iter().enumerate().map(ink).collect())
}

/// What most of a dot shows decides what it is, so that small things keep their edges.
fn dot(places: &[Option<Part>], index: usize, size: usize) -> Option<Dot> {
    let (left, top) = (index % size * PLACES, index / size * PLACES);
    let mut found = [(0_usize, 0.0); DRAWN.len()];
    for place in 0..PLACES * PLACES {
        let (x, y) = (left + place % PLACES, top + place / PLACES);
        if let Some(part) = places[y * size * PLACES + x] {
            let to_wren = |place: usize| (place as f64 + 0.5) * WIDE / (size * PLACES) as f64;
            let (count, sum) = &mut found[part as usize];
            *count += 1;
            *sum += tone(part, to_wren(x), to_wren(y));
        }
    }
    let all: usize = found.iter().map(|(count, _)| count).sum();
    let (part, (count, sum)) = DRAWN.into_iter().zip(found).max_by_key(|(_, (count, _))| *count)?;
    (all * 2 >= PLACES * PLACES).then(|| Dot { part, tone: sum / count as f64 })
}

/// How light the bird is at a place, from 0 to 1.
fn tone(part: Part, x: f64, y: f64) -> f64 {
    let tone = match part {
        Part::Back => {
            // From the end of the tail to the beak it gets darker.
            let along =
                ((x - 70.0) * 320.0 + (y - 30.0) * 370.0) / (320.0_f64.powi(2) + 370.0_f64.powi(2));
            let along = (1.02 - 0.95 * along).clamp(0.0, 1.0);
            let round = match (x, y) {
                (_, 250.0..) => ball(BODY, x, y),
                (190.0.., _) => ball(HEAD, x, y),
                _ => along,
            };
            0.02 + 0.55 * along + 0.45 * round
        }
        Part::Wing => 0.10 + 0.95 * ball([190.0, 300.0, 235.0], x, y),
        Part::Breast => {
            // Next to the wing is its shadow.
            let shadow = 1.0 - ((x - 190.0).hypot(y - 290.0) - 150.0) / 60.0;
            let front = ((x - 300.0) / 160.0).clamp(0.0, 1.0);
            0.42 + 0.72 * ball(BODY, x, y) - 0.42 * shadow.clamp(0.0, 1.0) + 0.10 * front
        }
        Part::Beak => 1.0 - (y - 160.0) / 75.0,
        _ => 1.0,
    };
    tone.clamp(0.0, 1.0)
}

/// How much light falls on a ball.
fn ball([middle_x, middle_y, radius]: [f64; 3], x: f64, y: f64) -> f64 {
    let (x, y) = ((x - middle_x) / radius, (y - middle_y) / radius);
    let front = (1.0 - x * x - y * y).max(0.0).sqrt();
    x * LAMP[0] + y * LAMP[1] + front * LAMP[2]
}

/// The eye sits right on the dots, or it would be a crooked spot. If it is an odd number of them
/// wide, its middle is in the middle of one.
fn set_eye(dots: &mut [Option<Dot>], look: &Look, size: usize) {
    let [x, y, wide] = look.eye;
    let odd = if wide.round() as usize % 2 == 1 { 0.5 } else { 0.0 };
    let place = |at: f64| (at * size as f64 / WIDE - odd).round() + odd;
    let (eye_x, eye_y) = (place(x), place(y));
    for (index, dot) in dots.iter_mut().enumerate() {
        let x = (index % size) as f64 + 0.5 - eye_x;
        let y = (index / size) as f64 + 0.5 - eye_y;
        if dot.is_some() && x.hypot(y) <= wide / 2.0 {
            let is_light = look.light.is_some_and(|[away, wide]| {
                (x - away).abs() <= wide / 2.0 && (y + away).abs() <= wide / 2.0
            });
            *dot = Some(Dot { part: if is_light { Part::Light } else { Part::Eye }, tone: 1.0 });
        }
    }
}

/// The outermost dots of the bird are a dark line.
fn set_line(dots: &mut [Option<Dot>], look: &Look, size: usize) {
    let is_bird: Vec<_> = dots.iter().map(Option::is_some).collect();
    let is_empty = |index: usize, x: isize, y: isize| {
        let (x, y) = ((index % size).checked_add_signed(x), (index / size).checked_add_signed(y));
        let (Some(x), Some(y)) = (x, y) else { return true };
        x >= size || y >= size || !is_bird[y * size + x]
    };
    for (index, dot) in dots.iter_mut().enumerate() {
        let Some(Dot { part, tone }) = dot else { continue };
        if ![(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(x, y)| is_empty(index, *x, *y)) {
            continue;
        }
        *part = match *part {
            _ if look.has_line => Part::Line,
            Part::Stripe => Part::Back,
            // Of the smallest beaks, nothing would be left.
            Part::Beak if size < 34 => continue,
            part => part,
        };
        *tone = 0.0;
    }
}
