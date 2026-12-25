//! What a bird looks like: which family of inks is where, and how light it is there.

use crate::bird::{Bird, Jaw, Limb, Part, Row};
use crate::math::{Point, at, noise, step};

/// A family of five inks, from dark to light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Blue,
    Orange,
    White,
    Yellow,
    Green,
    Navy,
    Grey,
    Mouth,
    Eye,
    /// The light in the eye.
    Light,
    /// The lower side of the wings.
    Lining,
}

pub const FAMILIES: usize = 11;

/// How large an eye is.
const EYE: f64 = 0.071;

/// The feathers don't end in a straight line.
fn ragged(Point { x, y, z }: Point) -> f64 {
    0.050 * (noise(x * 17.0 + 5.0, (y + z) * 13.0) - 0.5)
        + 0.030 * (noise((x - y) * 41.0, z * 31.0) - 0.5)
}

/// The family of inks at a point of the world, and how light the bird is there by itself. `dot` is
/// how large a dot is, because the eye needs its light in a small picture too.
pub fn paint(bird: &Bird, point: Point, part: Part, dot: f64) -> (Family, f64) {
    let point = bird.inside(point);
    let is_tit = bird.is_tit();
    let Point { x, y, z } = point;
    let aside = x.abs();
    let fine = 0.10 * (noise(aside * 46.0 + y * 20.0, (z - y * 0.6) * 15.0) - 0.5);
    let edge = ragged(at(aside, y, z));
    let in_head = bird.in_head(point);
    match part {
        Part::Leg => match bird.leg(point).1 {
            Limb::Thigh => (if is_tit { Family::Yellow } else { Family::White }, 0.70),
            Limb::Claw => (Family::Grey, 0.34),
            _ => (Family::Grey, 0.62 + 0.10 * (y * 90.0).sin()),
        },
        Part::Beak => match bird.beak(in_head).1 {
            Jaw::Mouth => (Family::Mouth, 0.30 + 0.55 * step(0.24, 0.40, in_head.z)),
            Jaw::Upper => (Family::Grey, 0.52),
            Jaw::Lower => (Family::Grey, 0.40),
        },
        Part::Tail => {
            let (_, along, across) = bird.tail(point);
            let across = across.abs();
            let line = if across < 0.10 { 0.10 } else { 0.0 };
            let edges = 0.30 * step(0.55, 1.0, across) + 0.10 * step(0.7, 1.0, along);
            (Family::Blue, 0.62 - edges + line)
        }
        Part::Wing | Part::OtherWing if bird.pose.flap.is_none() => folded(bird, point),
        Part::Wing | Part::OtherWing => open(bird, point),
        _ if part == Part::Head
            || in_head.y > -0.12 && in_head.z > -0.18 && in_head.long() < 0.31 =>
        {
            head(bird, in_head, edge, fine, dot)
        }
        _ if is_tit => {
            if in_head.long() < 0.335 + edge * 0.25 && in_head.y < 0.06 {
                if in_head.z < -0.22 && in_head.x.abs() < 0.09 {
                    (Family::White, 0.85 + fine)
                } else {
                    (Family::Navy, 0.58 + fine)
                }
            } else if y + edge > 0.120 && z < 0.34 {
                (Family::Green, 0.78 + fine)
            } else if aside < 0.062 + edge * 0.6 && -0.16 < z && z < 0.31 && y < 0.0 {
                (Family::Navy, 0.62 + fine)
            } else if aside < 0.150 + edge && -0.42 < z && z < 0.20 && y < -0.05 {
                (Family::White, 1.0 + fine)
            } else {
                (Family::Yellow, 0.94 + fine * 1.2 - 0.10 * step(-0.05, -0.25, y))
            }
        }
        _ => {
            let front = (z - 0.10).max(0.0);
            let is_throat = in_head.long() < 0.42 && in_head.y < -0.05 && in_head.z > -0.17;
            let back = 0.115 - 0.30 * front - 0.15 * step(-0.30, -0.55, z);
            let belly =
                -0.130 + 0.42 * (-0.06 - z).max(0.0) - 0.20 * front - 1.6 * (z - 0.30).max(0.0);
            if y + edge > back && z < 0.34 && !is_throat {
                (Family::Blue, 0.80 + fine)
            } else if y + edge * 1.7 < belly {
                (Family::White, 1.06 + fine)
            } else {
                let flank = 0.26 * step(0.02, -0.16, y) * step(0.16, -0.16, z);
                (Family::Orange, 0.86 + fine * 1.3 + flank)
            }
        }
    }
}

fn folded(bird: &Bird, point: Point) -> (Family, f64) {
    let is_tit = bird.is_tit();
    let (_, along, across) = bird.folded(point);
    if along < 0.40 {
        // Small feathers like tiles, each with a dark rim.
        let row = (along * 15.0).floor();
        let tile = (across * 5.0 + 0.5 * row.rem_euclid(2.0)).rem_euclid(1.0) - 0.5;
        let rim = step(0.62, 0.95, along * 15.0 - row + 1.3 * tile * tile);
        let own = 0.80 - 0.34 * rim;
        let bar = along - 0.03 * (across * 6.0).sin();
        return if is_tit && along < 0.20 + 0.10 * across {
            (Family::Green, own)
        } else if is_tit && 0.335 < bar && bar < 0.40 {
            (Family::White, 0.95)
        } else {
            (Family::Blue, own)
        };
    }
    let line = ((across + 0.16 * (along - 0.4)) * 7.5).rem_euclid(1.0);
    let end = 0.26 * step(0.62, 1.0, along) * (1.0 - across * 0.3);
    let own = 0.56 + 0.18 * step(0.55, 0.95, line) - 0.36 * step(0.30, 0.0, line) - end;
    if is_tit && along < 0.72 && line > 0.62 {
        (Family::Green, own + 0.05)
    } else {
        (Family::Blue, own)
    }
}

fn open(bird: &Bird, point: Point) -> (Family, f64) {
    let quill = bird.wing(point).1;
    let (along, across, aside) = (quill.along, quill.across.abs(), point.x.abs());
    let is_arm = quill.row == Row::Arm;
    if quill.side < 0.0 {
        let edges = 0.40 * step(0.45, 1.0, across) + 0.10 * step(0.75, 1.0, along);
        let own = match quill.row {
            Row::Arm => 1.05,
            Row::ArmFeathers => 1.02 - edges,
            Row::HandFeathers => 0.92 - edges,
        };
        return (Family::Lining, own);
    }
    if is_arm {
        let family = if bird.is_tit() && aside < 0.42 { Family::Green } else { Family::Blue };
        return (family, 0.74 + 0.22 * (noise(aside * 24.0, point.z * 24.0) - 0.5));
    }
    let is_inner = quill.row == Row::ArmFeathers;
    if bird.is_tit() && is_inner && 0.24 < along && along < 0.36 {
        return (Family::White, 0.92);
    }
    let edges = 0.30 * step(0.45, 1.0, across) + 0.16 * step(0.70, 1.0, along);
    (Family::Blue, if is_inner { 0.66 } else { 0.58 } - edges)
}

fn head(bird: &Bird, Point { x, y, z }: Point, edge: f64, fine: f64, dot: f64) -> (Family, f64) {
    let is_tit = bird.is_tit();
    let aside = x.abs();
    let eye = at(aside - 0.222, y - 0.030, z - 0.150);
    let far = eye.long();
    let lid = bird.pose.blink;
    if far < EYE {
        let light = (y - 0.055).hypot(z - 0.172);
        let shine = (y - 0.002).hypot(z - 0.120);
        return if eye.y > EYE - 2.0 * EYE * lid && lid > 0.02 {
            (if is_tit { Family::Navy } else { Family::Blue }, 0.42)
        } else if light < (dot * 0.70).max(0.021) {
            (Family::Light, 1.0)
        } else if dot < 0.014 && shine < 0.0126 {
            (Family::Grey, 0.7)
        } else {
            (Family::Eye, 0.0)
        };
    }
    if far < EYE + 0.014 {
        return (Family::Grey, if is_tit { 0.55 } else { 0.95 });
    }
    if !is_tit {
        // The orange has a hook behind the cheek.
        let hook = 0.17 * (-((z + 0.10) / 0.050).powi(2)).exp();
        let low = -0.120 + 0.10 * step(0.16, 0.28, z) + hook;
        return if y + edge * 0.7 < low && (z < 0.20 || y < -0.10) {
            (Family::Orange, 0.84 + fine)
        } else if z > 0.17 && y < 0.03 && aside < 0.12 {
            (Family::Blue, 0.42 + fine)
        } else {
            (Family::Blue, 0.84 + fine - 0.16 * step(0.05, -0.12, y))
        };
    }
    let edge = edge * 0.40;
    let line = 0.034 - 0.10 * (-z).max(0.0);
    let wide = (dot * 0.95).max(0.024) + 0.020 * step(0.10, -0.15, z);
    let chin = 0.13 * step(0.13, 0.23, z) * step(0.11, 0.05, aside);
    if y + edge > 0.138 + 1.3 * (z - 0.07).max(0.0) {
        (Family::Blue, 0.88 + fine)
    } else if (y - line + edge * 0.5).abs() < wide {
        (Family::Navy, 0.55 + fine)
    } else if z < -0.135 + 0.30 * y.max(0.0) + edge && y < 0.085 {
        if z < -0.20 && aside < 0.10 && y < 0.03 {
            (Family::White, 0.80 + fine)
        } else {
            (Family::Navy, 0.60 + fine)
        }
    } else if y < -0.158 + edge + chin {
        (Family::Navy, 0.58 + fine)
    } else {
        (Family::White, 1.0 + fine * 0.6)
    }
}
