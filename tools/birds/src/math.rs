//! Points, turns, shapes and noise.

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn at(x: f64, y: f64, z: f64) -> Point {
    Point { x, y, z }
}

impl Add for Point {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        at(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Point {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        at(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for Point {
    type Output = Self;
    fn mul(self, by: f64) -> Self {
        at(self.x * by, self.y * by, self.z * by)
    }
}

impl Neg for Point {
    type Output = Self;
    fn neg(self) -> Self {
        self * -1.0
    }
}

impl Point {
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        at(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn long(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn unit(self) -> Self {
        self * (1.0 / self.long().max(1e-9))
    }
}

/// Where the right side, the upper side and the front of a bird point.
#[derive(Clone, Copy, Debug)]
pub struct Axes {
    pub right: Point,
    pub up: Point,
    pub front: Point,
}

impl Axes {
    /// `yaw` is 0 for a bird that looks away from us, 90 to the right, 180 at us, and 270 to the
    /// left, in degrees. `pitch` lifts its front, and `roll` lets it lean. With `up` at -1, it hangs
    /// upside down.
    pub fn new(yaw: f64, pitch: f64, roll: f64, up: f64) -> Self {
        let yaw = yaw.to_radians();
        let front = at(yaw.sin() * pitch.cos(), pitch.sin() * up, yaw.cos() * pitch.cos());
        let right = at(0.0, up, 0.0).cross(front).unit();
        let above = front.cross(right);
        let (sin, cos) = roll.sin_cos();
        Self { right: right * cos + above * sin, up: above * cos - right * sin, front }
    }

    /// A direction in the world, seen from the bird.
    pub fn inside(&self, way: Point) -> Point {
        at(way.dot(self.right), way.dot(self.up), way.dot(self.front))
    }

    /// A direction seen from the bird, in the world.
    pub fn outside(&self, way: Point) -> Point {
        self.right * way.x + self.up * way.y + self.front * way.z
    }
}

/// Turns two of the three directions.
pub fn turn(a: f64, b: f64, turn: f64) -> (f64, f64) {
    let (sin, cos) = turn.sin_cos();
    (a * cos + b * sin, b * cos - a * sin)
}

pub fn mix(a: f64, b: f64, part: f64) -> f64 {
    a + (b - a) * part
}

/// 0 at `from`, 1 at `to`, and soft in between. The two can be the other way round.
pub fn step(from: f64, to: f64, value: f64) -> f64 {
    let part = ((value - from) / (to - from)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// The smaller distance, with a soft crease of the width `soft`.
pub fn join(a: f64, b: f64, soft: f64) -> f64 {
    let part = (0.5 + 0.5 * (b - a) / soft).clamp(0.0, 1.0);
    mix(b, a, part) - soft * part * (1.0 - part)
}

/// How far a point is from an egg around the origin.
pub fn egg(point: Point, size: Point) -> f64 {
    let near = at(point.x / size.x, point.y / size.y, point.z / size.z);
    let far = at(near.x / size.x, near.y / size.y, near.z / size.z).long() + 1e-9;
    let near = near.long();
    near * (near - 1.0) / far
}

/// How far a point is from a rod that is `thick[0]` wide at one end and `thick[1]` at the other.
pub fn rod(point: Point, from: Point, to: Point, thick: [f64; 2]) -> f64 {
    let (way, along) = (to - from, point - from);
    let part = (along.dot(way) / (way.dot(way) + 1e-9)).clamp(0.0, 1.0);
    (along - way * part).long() - mix(thick[0], thick[1], part)
}

/// How far a point is from a feather that lies flat. It begins at the origin and ends round.
pub fn feather(along: f64, across: f64, long: f64, wide: f64) -> f64 {
    let end = along.clamp(0.0, long - wide);
    (along - end).hypot(across) - wide
}

fn grain(x: i64, y: i64) -> f64 {
    let mut number = (x * 374_761_393 + y * 668_265_263) & 0xFFFF_FFFF;
    number = ((number ^ (number >> 13)) * 1_274_126_177) & 0xFFFF_FFFF;
    ((number ^ (number >> 16)) & 0xFF_FFFF) as f64 / 0xFF_FFFF as f64
}

/// Soft noise from 0 to 1, with one bump in each unit.
pub fn noise(x: f64, y: f64) -> f64 {
    let (column, row) = (x.floor(), y.floor());
    let soft = |part: f64| part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
    let (part, lower) = (soft(x - column), soft(y - row));
    let (column, row) = (column as i64, row as i64);
    let upper = mix(grain(column, row), grain(column + 1, row), part);
    mix(upper, mix(grain(column, row + 1), grain(column + 1, row + 1), part), lower)
}
