//! The shape of a bird, and how to pose it.
//!
//! Units: the body of a bird is about one unit long. x is to the right, y goes up, and z goes into
//! the picture. Seen from the bird, x is its side, y is above it, and z is in front of it.

use std::f64::consts::PI;

use crate::math::{Axes, Point, at, egg, feather, join, rod, step, turn};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bluebird,
    BlueTit,
}

/// How a bird holds itself. Angles are in radians, apart from `yaw`.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub kind: Kind,
    /// Where it stands, or where the middle of its body is while it flies.
    pub x: f64,
    pub y: f64,
    /// 90 looks to the right, 180 at us, and 270 to the left, in degrees.
    pub yaw: f64,
    /// How far its front is up.
    pub pitch: f64,
    pub roll: f64,
    pub is_standing: bool,
    /// From 0 to 1.
    pub crouch: f64,
    /// Where open wings are in their beat: 0 is up, and pi is down. Without it, they are folded.
    pub flap: Option<f64>,
    pub strong: f64,
    pub shut: f64,
    pub tail: f64,
    pub fan: f64,
    /// These turn the head to the side, lift it, and tilt it.
    pub look: f64,
    pub nod: f64,
    pub tip: f64,
    /// How far the beak is open, from 0 to 1.
    pub beak: f64,
    pub blink: f64,
    pub puff: f64,
    /// How far folded wings hang down.
    pub droop: f64,
    /// How far the toes are bent while it flies.
    pub curl: f64,
    pub is_upside_down: bool,
}

impl Pose {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            x: 0.0,
            y: 0.0,
            yaw: 125.0,
            pitch: 0.50,
            roll: 0.0,
            is_standing: true,
            crouch: 0.0,
            flap: None,
            strong: 1.0,
            shut: 0.0,
            tail: 0.0,
            fan: 0.15,
            look: 0.0,
            nod: 0.0,
            tip: 0.0,
            beak: 0.0,
            blink: 0.0,
            puff: 1.0,
            droop: 0.0,
            curl: 1.0,
            is_upside_down: false,
        }
    }
}

/// Which part of the bird something belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body,
    Head,
    Wing,
    OtherWing,
    Tail,
    Leg,
    Beak,
}

/// The parts of an open wing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Arm,
    ArmFeathers,
    HandFeathers,
}

/// A place on a feather.
#[derive(Clone, Copy, Debug)]
pub struct Quill {
    pub row: Row,
    /// From its root at 0 to its end at 1.
    pub along: f64,
    /// From one edge at -1 to the other at 1.
    pub across: f64,
    /// Above 0 on the upper side.
    pub side: f64,
}

/// A piece of a leg.
#[derive(Clone, Copy, Debug)]
pub struct Bone {
    pub what: Limb,
    from: Point,
    to: Point,
    thick: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limb {
    Thigh,
    Shank,
    Toe,
    Claw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jaw {
    Upper,
    Lower,
    Mouth,
}

/// A posed bird, ready to be drawn.
pub struct Bird {
    pub pose: Pose,
    pub middle: Point,
    pub axes: Axes,
    legs: Vec<Bone>,
    raise: f64,
    twist: f64,
    hand: f64,
    shut: f64,
    nod: f64,
}

impl Bird {
    pub fn new(pose: Pose) -> Self {
        let up = if pose.is_upside_down { -1.0 } else { 1.0 };
        let axes = Axes::new(pose.yaw, pose.pitch, pose.roll, up);
        let above = at(0.0, up, 0.0);
        let yaw = pose.yaw.to_radians();
        let ahead = at(yaw.sin(), 0.0, yaw.cos());
        let mut middle = at(pose.x, pose.y, 0.0);
        if pose.is_standing {
            middle =
                middle + above * (0.62 - 0.25 * pose.crouch) - ahead * (0.03 - 0.08 * pose.crouch);
        }
        let beat = pose.flap.map_or(0.0, |flap| flap - 0.30 * flap.sin());
        let folds = (-(beat - 0.25).sin()).clamp(0.0, 1.0).powf(1.3) * 0.85;
        Self {
            middle,
            axes,
            legs: legs(&pose, middle, &axes, above, ahead),
            raise: 0.12 + pose.strong * 0.72 * beat.cos(),
            twist: pose.strong * 0.42 * beat.sin() - 0.05,
            hand: pose.strong * (0.18 + 0.62 * (beat - 1.05).cos()) * 0.9 - 0.10,
            shut: pose.shut.max(pose.strong * folds),
            nod: pose.pitch * if pose.is_standing { 0.88 } else { 0.6 } - pose.nod,
            pose,
        }
    }

    pub fn is_tit(&self) -> bool {
        self.pose.kind == Kind::BlueTit
    }

    /// A point of the world, seen from the bird.
    pub fn inside(&self, point: Point) -> Point {
        self.axes.inside(point - self.middle)
    }

    /// How near the bird is to a point of the world, and which part of it.
    pub fn near(&self, point: Point) -> (f64, Part) {
        let point = self.inside(point);
        let far = point.long();
        if far > 1.95 {
            return (far - 1.7, Part::Body);
        }
        let in_head = self.in_head(point);
        let (body, head) = (self.body(point), head(in_head) * HEAD_SIZE);
        let mut near = (join(body, head, 0.17), if body < head { Part::Body } else { Part::Head });
        let mut add = |distance: f64, part| {
            if distance < near.0 {
                near = (distance, part);
            }
        };
        add(self.beak(in_head).0, Part::Beak);
        let wing = if self.pose.flap.is_none() { self.folded(point).0 } else { self.wing(point).0 };
        add(wing, if point.x > 0.0 { Part::Wing } else { Part::OtherWing });
        add(self.tail(point).0, Part::Tail);
        if far < 1.2 {
            add(self.leg(point).0, Part::Leg);
        }
        near
    }

    /// A point that is seen from the bird, now seen from its head.
    pub fn in_head(&self, point: Point) -> Point {
        let (y, z) = (point.y - NECK.0, point.z - NECK.1);
        let (x, z) = turn(point.x, z, -self.pose.look);
        let (y, z) = turn(y, z, self.nod);
        let (x, y) = turn(x, y, self.pose.tip);
        at(x, y - HEAD.0, z - HEAD.1) * (1.0 / HEAD_SIZE)
    }

    /// An open wing.
    pub fn wing(&self, point: Point) -> (f64, Quill) {
        let (x, y, z) = (point.x.abs() - 0.17, point.y - 0.13, point.z - 0.10);
        let (u, v) = turn(x, y, self.raise);
        let (v, w) = turn(v, z, self.twist);
        let arm = egg(at(u - 0.24, v + 0.004, w - 0.015 - u * 0.16), at(0.31, 0.042, 0.11));
        let mut best = (arm, Quill { row: Row::Arm, along: 0.0, across: 0.0, side: v });
        // The feathers of the arm lie next to each other.
        let number = ((u - 0.03) / 0.078).round().clamp(0.0, 6.0);
        let (across, along) = turn(u - 0.03 - number * 0.078, 0.06 + u * 0.10 - w, -0.10);
        let long = 0.49 + 0.012 * number;
        let side = v + 0.05 * along * along - across * 0.30;
        let flat = side.abs() - 0.011;
        let distance = feather(along, across, long, 0.052).max(flat);
        if distance < best.0 {
            let (along, across) = (along / long, across / 0.052);
            best = (distance, Quill { row: Row::ArmFeathers, along, across, side });
        }
        // Those of the hand spread out from the wrist. It bends later than the arm, and folds back
        // on the way up.
        let (u, v) = turn(u - 0.50, v, self.hand);
        let w = w - 0.095;
        let (far, way) = (u.hypot(w), (-w).atan2(u) - (0.10 + self.shut * 0.75));
        let apart = 0.188 * (1.0 - 0.50 * self.shut);
        let number = (way / apart).round().clamp(0.0, 8.0);
        let off = way - number * apart;
        let part = number / 8.0;
        let long = (0.92 - 0.40 * part.powf(1.15))
            * if number == 0.0 { 0.93 } else { 1.0 }
            * (1.0 - 0.10 * self.shut);
        let (along, across) =
            if off.abs() > 1.2 { (-far, 0.0) } else { (far * off.cos(), far * off.sin()) };
        // They get narrow, so that they end apart like fingers.
        let wide = (0.050 + 0.016 * part)
            * (1.0 - 0.42 * step(0.45, 1.0, along / long) * (1.0 - part * 0.8));
        let side = v + 0.07 * along * along - across * 0.30;
        let flat = side.abs() - 0.011;
        let distance = feather(along, across, long, wide).max(flat);
        if distance < best.0 {
            let (along, across) = (along / long, across / wide);
            best = (distance, Quill { row: Row::HandFeathers, along, across, side });
        }
        let distance = egg(at(u - 0.17, v, w + 0.035 + u * 0.2), at(0.17, 0.032, 0.060));
        if distance < best.0 {
            best = (distance, Quill { row: Row::Arm, along: 0.0, across: 0.0, side: v });
        }
        (best.0 * 0.72, best.1)
    }

    /// A wing at rest. Also returns the place on it: along from the shoulder at 0 to the end at 1,
    /// and across from the lower edge at 0 to the upper one at 1.
    pub fn folded(&self, point: Point) -> (f64, f64, f64) {
        let droop = self.pose.droop;
        let (x, y, z) =
            (point.x.abs() - 0.262 - 0.05 * droop, point.y - 0.075 + 0.05 * droop, point.z - 0.10);
        let (y, z) = turn(y, z, 0.10 + 0.22 * droop);
        let (x, z) = turn(x, z, -0.16);
        let front = egg(at(x, y, z + 0.12), at(0.080, 0.205, 0.36));
        let end = egg(at(x + 0.004, y - 0.035, z + 0.54), at(0.030, 0.095, 0.42));
        let along = ((0.20 - z) / 1.14).clamp(0.0, 1.0);
        (join(front, end, 0.06), along, ((y + 0.205) / 0.41).clamp(0.0, 1.0))
    }

    /// Seven feathers in a fan. Also returns the place along the feather and across it.
    pub fn tail(&self, point: Point) -> (f64, f64, f64) {
        let (y, z) = turn(point.y - 0.075, -(point.z + 0.56), -self.pose.tail);
        let (far, way) = (point.x.hypot(z), point.x.atan2(z));
        let apart = 0.045 + 0.13 * self.pose.fan;
        let number = (way / apart).round().clamp(-3.0, 3.0);
        let off = way - number * apart;
        let (along, across) =
            if off.abs() > 1.2 { (-far, 0.0) } else { (far * off.cos(), far * off.sin()) };
        let long = 0.66 - 0.012 * number * number;
        let flat = y + 0.02 * number.abs() - 0.03 * along * along - across * 0.25;
        let distance = feather(along, across, long, 0.046).max(flat.abs() - 0.013);
        (distance * 0.72, along / long, across / 0.046)
    }

    fn body(&self, Point { x, y, z }: Point) -> f64 {
        let puff = self.pose.puff;
        let belly = egg(at(x, y + 0.01, z - 0.02), at(0.325 * puff, 0.325 * puff, 0.46));
        let breast = egg(at(x, y + 0.045, z - 0.15), at(0.325 * puff, 0.31 * puff, 0.31 * puff));
        let back = egg(at(x, y - 0.055, z + 0.42), at(0.165, 0.140, 0.30));
        join(join(belly, breast, 0.10), back, 0.17)
    }

    /// Takes a point that is seen from the head.
    pub fn beak(&self, point: Point) -> (f64, Jaw) {
        let open = self.pose.beak;
        let (long, high) = if self.is_tit() { (0.185, 0.062) } else { (0.255, 0.058) };
        let upper = rod(
            point,
            at(0.0, -0.012, 0.225),
            at(0.0, -0.045 + 0.080 * open, 0.25 + long),
            [high, 0.007],
        );
        let lower = rod(
            point,
            at(0.0, -0.040, 0.225),
            at(0.0, -0.058 - 0.120 * open, 0.24 + long * (0.86 - 0.04 * open)),
            [high * 0.80, 0.007],
        );
        let mut best = if lower < upper { (lower, Jaw::Lower) } else { (upper, Jaw::Upper) };
        if open > 0.08 {
            // A thin wedge between the two parts.
            let corners = [
                (-0.040, 0.20),
                (-0.045 + 0.060 * open, 0.25 + long * 0.66),
                (-0.058 - 0.092 * open, 0.24 + long * 0.58),
            ];
            let mouth = wedge((point.y, point.z), corners).max(point.x.abs() - 0.030);
            if mouth < best.0 {
                best = (mouth, Jaw::Mouth);
            }
        }
        (best.0 * HEAD_SIZE, best.1)
    }

    pub fn leg(&self, point: Point) -> (f64, Limb) {
        let distances =
            self.legs.iter().map(|bone| (rod(point, bone.from, bone.to, bone.thick), bone.what));
        distances.min_by(|one, other| one.0.total_cmp(&other.0)).unwrap_or((1e9, Limb::Thigh))
    }
}

/// How far up and in front the neck is, seen from the bird, and the head, seen from the neck.
const NECK: (f64, f64) = (0.15, 0.25);
const HEAD: (f64, f64) = (0.135, 0.115);
/// How large the head is.
const HEAD_SIZE: f64 = 0.95;

fn head(Point { x, y, z }: Point) -> f64 {
    let crown = egg(at(x, y, z), at(0.268, 0.256, 0.285));
    join(crown, egg(at(x, y + 0.045, z - 0.05), at(0.235, 0.20, 0.25)), 0.05)
}

/// How far a point is from a flat shape with three corners.
fn wedge(point: (f64, f64), corners: [(f64, f64); 3]) -> f64 {
    let sides = (0..3).map(|number| {
        let (from, to) = (corners[number], corners[(number + 1) % 3]);
        let way = (to.0 - from.0, to.1 - from.1);
        let far = (point.0 - from.0) * way.1 - (point.1 - from.1) * way.0;
        far / (way.0.hypot(way.1) + 1e-9)
    });
    sides.fold(f64::NEG_INFINITY, f64::max)
}

/// The legs, seen from the bird.
fn legs(pose: &Pose, middle: Point, axes: &Axes, above: Point, ahead: Point) -> Vec<Bone> {
    let aside = above.cross(ahead);
    let mut bones = Vec::new();
    for side in [-1.0, 1.0] {
        let hip = middle + axes.outside(at(side * 0.115, -0.22, -0.03));
        let (knee, foot, front, up);
        if pose.is_standing {
            let ground = at(pose.x, pose.y, 0.0);
            // The foot that is nearer to us is further back, so that both can be seen.
            let is_near = side * aside.z < 0.0;
            let step = if is_near { 0.015 } else { 0.165 };
            let place = ground + aside * (side * 0.135) + ahead * step;
            let way = place + above * 0.02 - hip;
            let (thigh, shank) = (0.24, 0.30);
            let long = way.long().min(thigh + shank - 1e-3);
            // Where the knee is, if both parts keep their length.
            let part = (thigh * thigh - shank * shank + long * long) / (2.0 * long);
            let bend = (thigh * thigh - part * part).max(0.0).sqrt();
            let way = way.unit();
            let back = (-ahead - way * (-ahead).dot(way)).unit();
            knee = hip + way * part + back * bend;
            foot = hip + way * long;
            (front, up) = (ahead, above);
        } else {
            knee = hip + axes.outside(at(side * 0.02, -0.10, -0.13));
            foot = knee + axes.outside(at(side * 0.03, -0.22, 0.11 + 0.05 * side));
            front = axes.outside(at(0.0, -0.35, 0.94));
            up = axes.outside(at(0.0, 0.94, 0.35));
        }
        let mut add = |what, from: Point, to: Point, thick| {
            let [from, to] = [from, to].map(|end| axes.inside(end - middle));
            bones.push(Bone { what, from, to, thick });
        };
        add(Limb::Thigh, hip, knee, [0.058, 0.030]);
        add(Limb::Shank, knee, foot, [0.024, 0.019]);
        let aside = up.cross(front);
        for (way, long) in [(-0.50, 0.140), (0.0, 0.140), (0.50, 0.140), (PI, 0.105)] {
            let way = front * f64::cos(way) + aside * f64::sin(way);
            let (joint, end);
            if pose.is_standing {
                joint = foot + way * long - up * 0.012;
                end = joint + way * 0.050 - up * 0.040;
            } else {
                joint = foot + way * (long * 0.62) - up * (0.055 * pose.curl);
                end = joint + way * 0.004 - up * (0.075 * pose.curl);
            }
            let thick = if pose.is_standing { 0.0 } else { 0.003 };
            add(Limb::Toe, foot, joint, [0.018 - thick, 0.016 - thick]);
            add(Limb::Claw, joint, end, [0.014 - thick, 0.004]);
        }
    }
    bones
}
