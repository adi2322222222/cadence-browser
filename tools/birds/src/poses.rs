//! Everything that a bird does in the window, picture by picture. `crates/shell/src/birds.rs` says
//! when it does what.

use std::f64::consts::{PI, TAU};

use crate::bird::{Kind, Pose};
use crate::math::mix;

/// How many pictures of a beat of the wings there are.
const BEAT: usize = 6;
/// How many pictures the trick of a bird has.
const TRICK: usize = 12;

/// The pictures of a bird, in the order in which they are in its file.
pub fn all(kind: Kind) -> Vec<Pose> {
    let is_tit = kind == Kind::BlueTit;
    // Each one looks to the middle of the window, and a little at us.
    let turned = |yaw: f64| if is_tit { 360.0 - yaw } else { yaw };
    let still = Pose { yaw: turned(122.0), ..Pose::new(kind) };
    let mut poses = vec![still];
    // It looks at what someone types.
    let watches = |part: f64| Pose {
        nod: -0.42 * part,
        pitch: mix(still.pitch, 0.34, part),
        crouch: 0.10 * part,
        tail: 0.10 * part,
        ..still
    };
    poses.extend([watches(0.5), watches(1.0), Pose { tip: 0.34, look: 0.10, ..watches(1.0) }]);
    // It bows, or gets ready to jump.
    let bows = |part: f64| Pose {
        pitch: mix(still.pitch, -0.12, part),
        crouch: 0.62 * part,
        tail: 0.62 * part,
        droop: 0.9 * part,
        nod: -0.05 * part,
        ..still
    };
    poses.extend([0.33, 0.66, 1.0].map(bows));
    // It sings.
    let sings = |beak: f64, nod: f64| Pose { beak, nod, droop: beak * 0.25, puff: 1.03, ..still };
    poses.extend([sings(0.45, 0.04), sings(1.0, 0.10), sings(1.0, 0.24)]);
    // It flies.
    let beat = |number: usize| Some(number as f64 / BEAT as f64 * TAU);
    let flies = Pose {
        is_standing: false,
        y: 0.62,
        yaw: turned(112.0),
        pitch: 0.16,
        nod: -0.05,
        curl: 1.2,
        ..still
    };
    poses.extend((0..BEAT).map(|number| Pose { flap: beat(number), ..flies }));
    // It slows down with its feet in front, and lands.
    let lands =
        Pose { yaw: turned(120.0), pitch: 0.62, nod: -0.25, fan: 0.9, tail: -0.35, ..flies };
    poses.extend((0..BEAT).map(|number| Pose { flap: beat(number), strong: 0.8, ..lands }));
    // The blue tit turns over in the air, and the bluebird turns around.
    poses.extend((0..TRICK).map(|number| {
        let part = (number as f64 + 0.5) / TRICK as f64;
        let flap = Some(0.5 + part * 2.0 * TAU);
        if is_tit {
            let roll = -part * TAU;
            Pose { roll, flap, strong: 0.7, fan: 0.4, yaw: turned(118.0), pitch: 0.15, ..flies }
        } else {
            let yaw = turned(122.0) + part * 360.0;
            Pose { yaw, flap, strong: 0.8, fan: 0.6, pitch: 0.45, nod: -0.1, ..flies }
        }
    }));
    debug_assert!(poses.iter().all(|pose| pose.roll.abs() <= 2.0 * PI));
    poses
}
