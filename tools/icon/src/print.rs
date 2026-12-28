//! Prints an icon: the wren, the leaves in front of it, and the ground behind it.
//!
//! x and y go from -1 to 1 across the icon, and y goes up.

use std::f64::consts::PI;
use std::thread;

use crate::inks::{FAMILIES, Family, bytes, dot, plain};
use crate::math::{Point, at, mix, step};
use crate::wren::{Part, Wren};

/// Where the light comes from.
const LAMP: Point = at(-0.38, 0.70, -0.60);
/// Which dots of a square of four by four become lighter first.
const ORDER: [[f64; 4]; 4] =
    [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];
/// How large the corners of the icon are.
const CORNER: f64 = 0.44;
/// Where a leaf starts, its direction in degrees, its length, half its width, how much it is bent,
/// and how light it is. The first ones are in front.
const LEAVES: [[f64; 7]; 7] = [
    [-0.02, -1.12, 152.0, 0.86, 0.20, 0.5, 0.50],
    [0.02, -1.12, 28.0, 0.86, 0.20, -0.5, 0.44],
    [-0.10, -1.10, 122.0, 0.62, 0.17, 0.2, 0.40],
    [0.10, -1.10, 58.0, 0.62, 0.17, -0.2, 0.36],
    [0.0, -1.20, 90.0, 0.44, 0.14, 0.0, 0.36],
    [-0.52, -1.16, 118.0, 0.72, 0.19, 0.5, 0.34],
    [0.52, -1.16, 62.0, 0.72, 0.19, -0.5, 0.30],
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Thing {
    Ground,
    Leaf,
    Bird(Part),
}

/// What is at one place of the icon.
#[derive(Clone, Copy, Debug)]
struct Hit {
    thing: Thing,
    family: Family,
    tone: f64,
    far: f64,
}

/// Red, green, blue and alpha of every pixel.
pub type Picture = Vec<[u8; 4]>;

/// Prints it in dots. Each dot has one ink.
pub fn in_dots(wren: &Wren, row: &[u32; 5], dots: usize) -> Picture {
    let hits = each(dots, |x, y| {
        let hits: Vec<_> = rays(x, y, dots, 4).filter_map(|(x, y)| look(wren, x, y)).collect();
        if hits.len() < 8 {
            return None;
        }
        // What most rays meet decides, so that small things keep their edges.
        let mut votes = [(0.0_f64, 0.0); FAMILIES];
        for hit in &hits {
            let vote = &mut votes[hit.family as usize];
            *vote = (vote.0 + 1.0, vote.1 + hit.tone);
        }
        let most = (0..FAMILIES).max_by(|one, other| votes[*one].0.total_cmp(&votes[*other].0))?;
        let mut ours = hits.iter().filter(|hit| hit.family as usize == most);
        let nearest = ours.clone().min_by(|one, other| one.far.total_cmp(&other.far))?;
        let count = ours.clone().count() as f64;
        Some(Hit { tone: ours.by_ref().map(|hit| hit.tone).sum::<f64>() / count, ..*nearest })
    });
    let get = |x: usize, y: usize, dx: isize, dy: isize| {
        let (x, y) = (x.checked_add_signed(dx)?, y.checked_add_signed(dy)?);
        if x < dots && y < dots { hits[y * dots + x] } else { None }
    };
    let pixels = (0..dots * dots).map(|index| {
        let (x, y) = (index % dots, index / dots);
        let Some(hit) = hits[index] else { return [0; 4] };
        // Lines where one part of the bird lies in front of another.
        let is_edge = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .any(|(dx, dy)| get(x, y, *dx, *dy).is_some_and(|other| lies_before(&hit, &other)));
        let tone = if is_edge { hit.tone - 0.22 } else { hit.tone };
        let order = (ORDER[y % 4][x % 4] + 0.5) / 16.0;
        let [r, g, b] = bytes(dot(hit.family, row, tone, order));
        [r, g, b, 255]
    });
    pixels.collect()
}

/// Prints it without dots, for sizes in which they would be too small to see.
pub fn smooth(wren: &Wren, row: &[u32; 5], pixels: usize) -> Picture {
    const RAYS: usize = 12;
    each(pixels, |x, y| {
        let (mut sum, mut count) = ([0.0; 3], 0.0);
        for hit in rays(x, y, pixels, RAYS).filter_map(|(x, y)| look(wren, x, y)) {
            let color = plain(hit.family, row, hit.tone);
            sum = std::array::from_fn(|i| sum[i] + color[i]);
            count += 1.0;
        }
        if count == 0.0 {
            return [0; 4];
        }
        let [r, g, b] = bytes(sum.map(|part| part / count));
        [r, g, b, (count / (RAYS * RAYS) as f64 * 255.0).round() as u8]
    })
}

fn lies_before(one: &Hit, other: &Hit) -> bool {
    match (one.thing, other.thing) {
        (Thing::Bird(Part::Body | Part::Head), Thing::Bird(Part::Body | Part::Head)) => false,
        (Thing::Bird(part), Thing::Bird(behind)) => part != behind && other.far - one.far > 0.05,
        _ => false,
    }
}

/// Calls something for every pixel, row by row.
fn each<T: Clone + Default + Send>(size: usize, get: impl Fn(usize, usize) -> T + Sync) -> Vec<T> {
    let mut all = vec![T::default(); size * size];
    let threads = thread::available_parallelism().map_or(1, usize::from);
    let rows = size.div_ceil(threads * 4);
    thread::scope(|scope| {
        for (number, part) in all.chunks_mut(rows * size).enumerate() {
            let get = &get;
            scope.spawn(move || {
                for (index, pixel) in part.iter_mut().enumerate() {
                    *pixel = get(index % size, number * rows + index / size);
                }
            });
        }
    });
    all
}

/// The places in a pixel that are looked at.
fn rays(x: usize, y: usize, size: usize, count: usize) -> impl Iterator<Item = (f64, f64)> {
    let place = move |pixel: usize, ray: usize| {
        (pixel as f64 + (ray as f64 + 0.5) / count as f64) / size as f64 * 2.0 - 1.0
    };
    (0..count * count).map(move |ray| (place(x, ray % count), -place(y, ray / count)))
}

/// What is at a place, or nothing outside the corners.
fn look(wren: &Wren, x: f64, y: f64) -> Option<Hit> {
    let round = |way: f64| ((way.abs() - 1.0 + CORNER).max(0.0) / CORNER).powf(2.4);
    if round(x) + round(y) > 1.0 {
        return None;
    }
    let row = |thing, tone, far| Hit { thing, family: Family::Row, tone, far };
    let leaf = LEAVES.iter().find_map(|leaf| self::leaf(leaf, x, y));
    leaf.map(|tone| row(Thing::Leaf, tone, 0.0)).or_else(|| bird(wren, x, y)).or_else(|| {
        // Light falls through the hedge behind the bird.
        let far = (x * 0.9 - 0.10).hypot(y * 0.95 - 0.18);
        Some(row(Thing::Ground, mix(0.50, 0.18, step(0.10, 1.25, far)), 9.0))
    })
}

/// How light a leaf is at a place, if it is there.
fn leaf(leaf: &[f64; 7], x: f64, y: f64) -> Option<f64> {
    let [from_x, from_y, way, long, wide, bend, tone] = *leaf;
    let (sin, cos) = way.to_radians().sin_cos();
    let (x, y) = (x - from_x, y - from_y);
    let along = (x * cos + y * sin) / long;
    if !(0.0..=1.0).contains(&along) {
        return None;
    }
    let across = y * cos - x * sin - bend * along * (1.0 - along) * long;
    let half = wide * (PI * along.powf(0.80)).sin().max(0.0).powf(0.80);
    // One side of it looks to the light.
    let is_light = (across > 0.0) != (way > 90.0);
    let rib = if (across / wide).abs() < 0.07 && along < 0.9 { 0.10 } else { 0.0 };
    let side = if is_light { 0.12 } else { -0.05 };
    (across.abs() < half).then_some(tone + side + rib + 0.06 * along)
}

/// What a ray meets first of the bird.
fn bird(wren: &Wren, x: f64, y: f64) -> Option<Hit> {
    let start = at(x, y, -3.0);
    let way = at(0.0, 0.0, 1.0);
    let mut far = 0.0;
    let part = (0..160).find_map(|_| {
        if far > 6.0 {
            return None;
        }
        let (distance, part) = wren.near(start + way * far);
        far += distance * 0.85;
        (distance < 0.0012).then_some(part)
    })?;
    let point = start + way * far;
    let (family, own) = wren.paint(point, part);
    let tone = match family {
        Family::Eye => 0.0,
        Family::Light => 1.0,
        _ => {
            let normal = normal(wren, point);
            let (lamp, front) = (normal.dot(LAMP).max(0.0), (-normal.dot(way)).max(0.0));
            // Where the wing or the tail shades the body.
            let shade: f64 = [0.05, 0.11, 0.19]
                .iter()
                .map(|away| {
                    let near = wren.near(point + LAMP * *away + normal * 0.01).0;
                    (away - near).max(0.0) / away
                })
                .sum();
            let light = 0.38 + 0.12 * normal.y + 0.46 * lamp + 0.22 * front;
            // Light comes back from the leaves, so nothing is dark that is pale.
            (own * light * (1.0 - 0.16 * shade.min(2.2))).max(own - 0.75)
        }
    };
    Some(Hit { thing: Thing::Bird(part), family, tone, far })
}

/// Which way the surface looks.
fn normal(wren: &Wren, point: Point) -> Point {
    let corners = [(1.0, -1.0, -1.0), (-1.0, -1.0, 1.0), (-1.0, 1.0, -1.0), (1.0, 1.0, 1.0)];
    let ways = corners.map(|(x, y, z)| {
        let way = at(x, y, z);
        way * wren.near(point + way * 0.003).0
    });
    (ways[0] + ways[1] + ways[2] + ways[3]).unit()
}
