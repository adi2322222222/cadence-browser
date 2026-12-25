//! Prints a bird in dots.
//!
//! A ray goes out for each dot, or a few of them for a finer picture. All rays are parallel and go
//! a little downwards.

use std::thread;

use crate::bird::{Bird, Part};
use crate::math::{Point, at};
use crate::paint::{FAMILIES, Family, paint};

/// The inks that a dot can have: none, the line around the bird, and five for each family.
pub const PALETTE: [[u8; 3]; 2 + 5 * FAMILIES] = [
    ink(0),
    ink(0x11_142E),
    // Blue
    ink(0x16_265E),
    ink(0x24_489A),
    ink(0x3B_6FC8),
    ink(0x5F_95E4),
    ink(0x9A_C2F4),
    // Orange
    ink(0x6E_2A14),
    ink(0xA8_481E),
    ink(0xD9_702C),
    ink(0xF2_9A4C),
    ink(0xFC_C88C),
    // White
    ink(0x6D_7795),
    ink(0xA0_A9BF),
    ink(0xCB_D1DC),
    ink(0xEE_F0F2),
    ink(0xFF_FFFF),
    // Yellow
    ink(0x7C_5A12),
    ink(0xB4_8A18),
    ink(0xE3_BC26),
    ink(0xF8_DE4C),
    ink(0xFF_F3A0),
    // Green
    ink(0x2B_4426),
    ink(0x45_692F),
    ink(0x6B_8F42),
    ink(0x98_B762),
    ink(0xC6_D993),
    // Navy
    ink(0x0C_1236),
    ink(0x14_1E50),
    ink(0x20_306F),
    ink(0x32_488F),
    ink(0x4C_66AE),
    // Grey: beak and legs
    ink(0x21_1C24),
    ink(0x3E_3942),
    ink(0x69_6672),
    ink(0x9F_A0A8),
    ink(0xD3_D4D6),
    // Mouth
    ink(0x5C_1616),
    ink(0x8E_2A22),
    ink(0xC4_503A),
    ink(0xE8_8A6A),
    ink(0xF6_B79A),
    // Eye
    ink(0x0B_0D1C),
    ink(0x0B_0D1C),
    ink(0x0B_0D1C),
    ink(0x0B_0D1C),
    ink(0x0B_0D1C),
    // Light in the eye
    ink(0xFF_FFFF),
    ink(0xFF_FFFF),
    ink(0xFF_FFFF),
    ink(0xFF_FFFF),
    ink(0xFF_FFFF),
    // Lower side of the wings
    ink(0x4C_4B5E),
    ink(0x77_788C),
    ink(0xA0_A2B1),
    ink(0xC6_C8D0),
    ink(0xE8_E9EC),
];
const LINE: u8 = 1;
/// How far the rays go down.
const TILT: f64 = 0.20;
/// Where the light comes from.
const LAMP: Point = at(-0.42, 0.66, -0.62);
/// Which dots of a square of four by four become lighter first.
const ORDER: [[f64; 4]; 4] =
    [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];

const fn ink(hex: u32) -> [u8; 3] {
    let [_, red, green, blue] = hex.to_be_bytes();
    [red, green, blue]
}

/// The part of the world that a picture shows.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub width: usize,
    pub height: usize,
    /// Where its upper left corner is.
    pub left: f64,
    pub top: f64,
    /// How large a dot is.
    pub dot: f64,
    /// How many rays each dot has, in both directions.
    pub rays: usize,
}

#[derive(Clone, Copy)]
struct Hit {
    family: Family,
    tone: f64,
    part: Part,
    far: f64,
}

/// What is in the place of a dot.
#[derive(Clone, Copy)]
struct Dot {
    tone: f64,
    family: usize,
    part: Part,
    far: f64,
}

/// Returns the number of the ink of every dot.
pub fn print(bird: &Bird, sheet: &Sheet) -> Vec<u8> {
    let Sheet { width, height, .. } = *sheet;
    let dots = dots(bird, sheet);
    let get = |x: usize, y: usize, dx: isize, dy: isize| {
        let (x, y) = (x.checked_add_signed(dx)?, y.checked_add_signed(dy)?);
        if x < width && y < height { dots[y * width + x] } else { None }
    };
    let around = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let mut inks = vec![0; width * height];
    for (index, ink) in inks.iter_mut().enumerate() {
        let (x, y) = (index % width, index / width);
        let mut others = around.iter().filter_map(|(dx, dy)| get(x, y, *dx, *dy));
        *ink = match dots[index] {
            None if others.next().is_some() => LINE,
            None => 0,
            Some(dot) => {
                // Lines where one part lies in front of another.
                let is_edge = others.any(|other| {
                    let is_neck = matches!(
                        (dot.part, other.part),
                        (Part::Body, Part::Head) | (Part::Head, Part::Body)
                    );
                    other.part != dot.part && !is_neck && other.far - dot.far > 0.035
                });
                let tone = if is_edge { dot.tone - 0.34 } else { dot.tone };
                let step = tone.clamp(0.0, 0.9999) * 4.0;
                let order = (ORDER[y % 4][x % 4] + 0.5) / 16.0;
                let is_lighter = (step.fract() - 0.5) * 1.4 + 0.5 > order;
                (2 + dot.family * 5 + step as usize + usize::from(is_lighter)) as u8
            }
        };
    }
    inks
}

/// How light every dot is, and what it shows.
fn dots(bird: &Bird, sheet: &Sheet) -> Vec<Option<Dot>> {
    let mut dots = vec![None; sheet.width * sheet.height];
    let rows = thread::available_parallelism().map_or(1, |count| count.get() * 4);
    let part = sheet.height.div_ceil(rows).max(1);
    thread::scope(|scope| {
        for (number, rows) in dots.chunks_mut(part * sheet.width).enumerate() {
            scope.spawn(move || {
                for (index, dot) in rows.iter_mut().enumerate() {
                    let row = number * part + index / sheet.width;
                    *dot = self::dot(bird, sheet, index % sheet.width, row);
                }
            });
        }
    });
    dots
}

fn dot(bird: &Bird, sheet: &Sheet, column: usize, row: usize) -> Option<Dot> {
    let rays = sheet.rays;
    let hits = (0..rays * rays).filter_map(|ray| {
        let place = |number: usize| (number as f64 + 0.5) / rays as f64;
        let x = sheet.left + (column as f64 + place(ray % rays)) * sheet.dot;
        let y = sheet.top - (row as f64 + place(ray / rays)) * sheet.dot;
        hit(bird, x, y, sheet.dot)
    });
    let hits: Vec<_> = hits.collect();
    if hits.len() * 2 < rays * rays {
        return None;
    }
    let mut votes = [(0.0_f64, 0.0); FAMILIES];
    for hit in &hits {
        let vote = &mut votes[hit.family as usize];
        *vote = (vote.0 + 1.0, vote.1 + hit.tone);
    }
    let family = (0..FAMILIES).max_by(|one, other| votes[*one].0.total_cmp(&votes[*other].0))?;
    let nearest = hits.iter().min_by(|one, other| one.far.total_cmp(&other.far))?;
    let (count, tone) = votes[family];
    Some(Dot { tone: tone / count, family, part: nearest.part, far: nearest.far })
}

/// What a ray meets first.
fn hit(bird: &Bird, x: f64, y: f64, dot: f64) -> Option<Hit> {
    let (sin, cos) = TILT.sin_cos();
    let (start, way) = (at(x, y * cos + 4.0 * sin, y * sin - 4.0 * cos), at(0.0, -sin, cos));
    let mut far = 0.0;
    let part = (0..140).find_map(|_| {
        if far > 8.0 {
            return None;
        }
        let (distance, part) = bird.near(start + way * far);
        if distance < 0.0016 {
            return Some(part);
        }
        far += distance * 0.85;
        None
    })?;
    let point = start + way * far;
    let normal = normal(bird, point);
    let (family, own) = paint(bird, point, part, dot);
    let tone = match family {
        Family::Eye => 0.0,
        Family::Light => 1.0,
        _ => {
            let (lamp, front) = (normal.dot(LAMP).max(0.0), (-normal.dot(way)).max(0.0));
            let light = own * (0.40 + 0.12 * normal.y + 0.42 * lamp + 0.24 * front)
                + 0.07 * (1.0 - front).powi(3);
            // Where the wing or the head shades the body.
            let shade: f64 = [0.05, 0.11, 0.19]
                .iter()
                .map(|away| {
                    let near = bird.near(point + LAMP * *away + normal * 0.01).0;
                    (away - near).max(0.0) / away
                })
                .sum();
            let light = light * (1.0 - 0.16 * shade.min(2.2));
            if matches!(family, Family::White | Family::Lining) { light + 0.10 } else { light }
        }
    };
    Some(Hit { family, tone, part, far })
}

/// Which way the surface looks.
fn normal(bird: &Bird, point: Point) -> Point {
    let corners = [(1.0, -1.0, -1.0), (-1.0, -1.0, 1.0), (-1.0, 1.0, -1.0), (1.0, 1.0, 1.0)];
    let ways = corners.map(|(x, y, z)| {
        let way = at(x, y, z);
        way * bird.near(point + way * 0.004).0
    });
    (ways[0] + ways[1] + ways[2] + ways[3]).unit()
}
