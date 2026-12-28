//! The wren: its shape, and which family of inks is where.
//!
//! Units: the body is about one unit long. Seen from the bird, x is its side, y is above it, and z
//! is in front of it.

use crate::inks::Family;
use crate::math::{Axes, Point, at, egg, join, mix, rod, step, turn};

/// What differs between the sizes of the icon. In a small one, what tells a wren from other birds
/// has to be larger, and what nobody could see is left out.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// How large the bird is, and where the middle of its body is in the icon.
    pub size: f64,
    pub x: f64,
    pub y: f64,
    /// How large the eye is.
    pub eye: f64,
    /// Where the light in the eye is, seen from its middle, and how large it is.
    pub light: Option<[f64; 3]>,
    /// Half the height of the stripe over the eye, and how far it is above the eye.
    pub brow: [f64; 2],
    /// How thick the beak is.
    pub beak: f64,
    /// How wide the tail is.
    pub tail: f64,
    /// Whether the tail has bars, and the wing has feathers.
    pub has_bars: bool,
    pub has_feathers: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body,
    Head,
    Wing,
    Tail,
    Beak,
}

pub struct Wren {
    pub look: Look,
    middle: Point,
    axes: Axes,
}

/// Where the head is, seen from the body, and how far it is lifted.
const HEAD: (f64, f64) = (0.265, 0.215);
const LIFTED: f64 = 0.16;
/// Where the eye is, seen from the middle of the head.
const EYE: (f64, f64) = (0.030, 0.140);

impl Wren {
    pub fn new(look: Look) -> Self {
        // It looks to the right, and a little at us.
        let axes = Axes::new(102.0, 0.30, 0.0, 1.0);
        Self { look, middle: at(look.x, look.y, 0.0), axes }
    }

    /// Where the middle of the eye is in the icon.
    pub fn eye(&self) -> (f64, f64) {
        let (y, z) = turn(EYE.0, EYE.1, -LIFTED);
        let eye = at(0.29, y + HEAD.0, z + HEAD.1);
        let place = self.middle + self.axes.outside(eye) * self.look.size;
        (place.x, place.y)
    }

    fn inside(&self, point: Point) -> Point {
        self.axes.inside(point - self.middle) * (1.0 / self.look.size)
    }

    /// How near the bird is to a point of the world, and which part of it.
    pub fn near(&self, point: Point) -> (f64, Part) {
        let point = self.inside(point);
        let in_head = in_head(point);
        let (body, head) = (body(point), head(in_head));
        let skin = join(body, head, 0.22);
        let mut near = (skin, if body < head { Part::Body } else { Part::Head });
        let mut add = |distance: f64, part| {
            if distance < near.0 {
                near = (distance, part);
            }
        };
        add(self.beak(in_head), Part::Beak);
        if point.x > 0.0 {
            add(wing(point, skin).0, Part::Wing);
        }
        add(self.tail(point).0, Part::Tail);
        (near.0 * self.look.size, near.1)
    }

    fn beak(&self, point: Point) -> f64 {
        let (long, thick) = (0.27, self.look.beak);
        let bend = at(0.0, -0.028, 0.27 + long * 0.5);
        let base = rod(point, at(0.0, -0.030, 0.25), bend, [thick, thick * 0.60]);
        base.min(rod(point, bend, at(0.0, -0.055, 0.27 + long), [thick * 0.60, 0.012]))
    }

    /// Also returns the place on it: from the back at 0 to its end at 1, and from one edge at -1 to
    /// the other at 1.
    fn tail(&self, point: Point) -> (f64, f64, f64) {
        let (z, y) = turn(point.z + 0.43, point.y - 0.06, 0.06);
        let long = 0.70;
        let along = (y / long).clamp(0.0, 1.0);
        let wide = self.look.tail * mix(0.62, 1.0, along.powf(0.8));
        // Three feathers with round ends. The outer ones are a little shorter.
        let across = z / wide;
        let feather = (across * 1.5).round().clamp(-1.0, 1.0);
        let off = across * 1.5 - feather;
        let end = long - 0.030 * feather.abs() - 0.09 * wide * (2.0 * off).powi(2);
        let out = at(
            (point.x.abs() - 0.030).max(0.0),
            ((y - end / 2.0).abs() - (end / 2.0 - 0.018)).max(0.0),
            (z.abs() - (wide - 0.018)).max(0.0),
        );
        ((out.long() - 0.018) * 0.75, y / long, across)
    }

    /// The family of inks at a point of the world, and how light the bird is there by itself.
    pub fn paint(&self, point: Point, part: Part) -> (Family, f64) {
        // The eye is a circle for us, and not on the round head.
        let (x, y) = self.eye();
        let eye = [point.x - x, point.y - y].map(|way| way / self.look.size);
        let point = self.inside(point);
        let in_head = in_head(point);
        match part {
            Part::Beak => (Family::Beak, if in_head.y > -0.036 { 0.66 } else { 1.0 }),
            Part::Tail => {
                let (_, along, across) = self.tail(point);
                let arc = along + 0.05 * across * across;
                let is_bar = arc > 0.25 && ((0.96 - arc).max(0.0) * 4.4 + 0.45).fract() < 0.26;
                (Family::Rust, if self.look.has_bars && is_bar { 0.50 } else { 0.78 })
            }
            Part::Wing => {
                let (_, along, across) = wing(point, 0.0);
                // Small feathers in front, a line, and long feathers behind it.
                let row = along - 0.05 * across;
                let is_line =
                    row > 0.42 && (row < 0.455 || (across * 1.7 + 0.55).rem_euclid(1.0) < 0.20);
                (Family::Rust, if self.look.has_feathers && is_line { 0.36 } else { 0.60 })
            }
            Part::Body | Part::Head => self.feathers(point, in_head, eye),
        }
    }

    fn feathers(&self, point: Point, in_head: Point, eye: [f64; 2]) -> (Family, f64) {
        let look = &self.look;
        if eye[0].hypot(eye[1]) < look.eye {
            let is_light =
                look.light.is_some_and(|[x, y, size]| (eye[0] - x).hypot(eye[1] - y) < size);
            return if is_light { (Family::Light, 1.0) } else { (Family::Eye, 0.0) };
        }
        let Point { y, z, .. } = in_head;
        let [brow, above] = look.brow;
        let line = EYE.0 + look.eye + above + brow - 0.20 * (z - EYE.1).abs().powf(1.5);
        // It gets thin towards the neck.
        let thin = brow * ((z + 0.24) / 0.20).clamp(0.0, 1.0).powf(0.6);
        if (y - line).abs() < thin && in_head.long() < 0.37 {
            return (Family::Cream, 1.0);
        }
        let is_throat =
            y < -0.055 - 0.10 * step(0.16, -0.12, z) && z > -0.16 && in_head.long() < 0.42;
        let is_belly = point.y < (0.80 * (point.z - 0.06) - 0.03).min(0.30) && point.z > -0.45;
        if is_throat || is_belly { (Family::Cream, 1.0) } else { (Family::Rust, 0.80) }
    }
}

/// A point that is seen from the bird, now seen from its head.
fn in_head(point: Point) -> Point {
    let (y, z) = turn(point.y - HEAD.0, point.z - HEAD.1, LIFTED);
    at(point.x, y, z)
}

fn body(Point { x, y, z }: Point) -> f64 {
    let belly = egg(at(x, y + 0.02, z), at(0.42, 0.42, 0.475));
    join(belly, egg(at(x, y - 0.02, z + 0.32), at(0.22, 0.22, 0.30)), 0.16)
}

/// Takes a point that is seen from the head.
fn head(point: Point) -> f64 {
    egg(point, at(0.315, 0.305, 0.328))
}

/// A folded wing is a drop that lies on the body: round at the shoulder, and pointed at the end.
/// `skin` is how far the body is. Also returns the place on it: along from the shoulder at 0 to the
/// end at 1, and across from the lower edge at -1 to the upper one at 1.
fn wing(point: Point, skin: f64) -> (f64, f64, f64) {
    let (y, z) = turn(point.y + 0.045, point.z - 0.005, 0.31);
    let (long, round) = (0.55, 0.196);
    let part = (-z / long).clamp(0.0, 1.0);
    // The upper edge is straighter than the lower one.
    let middle = 0.10 * part * part;
    let wide = round * (1.0 - part.powf(1.7)) + 0.012;
    let drop = ((y - middle).hypot(z + part * long) - wide) * 0.80;
    let distance = -join(0.040 * (1.0 - 0.4 * part) - skin, -drop, 0.03);
    (
        distance,
        ((round - z) / (long + round)).clamp(0.0, 1.0),
        ((y - middle) / wide).clamp(-1.0, 1.0),
    )
}
