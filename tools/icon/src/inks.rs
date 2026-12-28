//! The inks of the icons.

/// A family of inks, from dark to light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// The row of the set, for the ground and the leaves.
    Row,
    Rust,
    Cream,
    Beak,
    Eye,
    /// The light in the eye.
    Light,
}

pub const FAMILIES: usize = 6;

/// The rows of Moss and Rosehip, from `crates/shell/src/inks.rs`.
pub const MOSS: [u32; 5] = [0x12_271F, 0x2C_5A47, 0x6F_A07F, 0xB7_D6AE, 0xEE_F6E1];
pub const ROSEHIP: [u32; 5] = [0x2A_1338, 0x6C_2F62, 0xC7_5F68, 0xF3_AE8C, 0xFD_EBD6];

const RUST: [u32; 5] = [0x4A_1A12, 0x8E_3820, 0xD2_622F, 0xF0_935A, 0xFB_CB9E];
const CREAM: [u32; 5] = [0x9A_6844, 0xD3_AC80, 0xEF_DBB6, 0xFB_F3DF, 0xFF_FFFF];
const BEAK: [u32; 3] = [0x6A_3A20, 0xD0_8A44, 0xFB_D48E];
const EYE: [u32; 2] = [0x14_1A1C, 0x14_1A1C];
const LIGHT: [u32; 2] = [0xFF_FFFF, 0xFF_FFFF];

/// The inks of a family, and how many of them the dots have.
fn stops(family: Family, row: &[u32; 5]) -> (&[u32], usize) {
    match family {
        Family::Row => (row, 8),
        Family::Rust => (&RUST, 5),
        Family::Cream => (&CREAM, 5),
        Family::Beak => (&BEAK, 3),
        Family::Eye => (&EYE, 2),
        Family::Light => (&LIGHT, 2),
    }
}

/// The ink for a tone from 0 to 1. `order` says where the dot is in the order in which dots become
/// lighter, from 0 to 1.
pub fn dot(family: Family, row: &[u32; 5], tone: f64, order: f64) -> [f64; 3] {
    let (stops, count) = stops(family, row);
    let steps = (count - 1) as f64;
    let step = tone.clamp(0.0, 1.0) * steps;
    let is_lighter = (step.fract() - 0.5) * 1.3 + 0.5 > order;
    between(stops, (step.floor() + f64::from(u8::from(is_lighter))) / steps)
}

/// The colour for a tone from 0 to 1, without dots.
pub fn plain(family: Family, row: &[u32; 5], tone: f64) -> [f64; 3] {
    between(stops(family, row).0, tone)
}

/// The colour at a place between the first stop, at 0, and the last one, at 1. All colours are red,
/// green and blue as light, so that they can be mixed.
fn between(stops: &[u32], place: f64) -> [f64; 3] {
    let place = place.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let index = (place as usize).min(stops.len() - 2);
    let (from, to) = (lab(stops[index]), lab(stops[index + 1]));
    let part = place - index as f64;
    light(std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part))
}

/// A colour in OKLab, where the middle of two colours also looks like their middle.
fn lab(hex: u32) -> [f64; 3] {
    let [_, r, g, b] = hex.to_be_bytes().map(|part| {
        let part = f64::from(part) / 255.0;
        if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_99 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_55 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_79 * m - 0.004_072_05 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_71 * s,
        0.025_904_04 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn light([light, a, b]: [f64; 3]) -> [f64; 3] {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_35 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_55 * b).powi(3);
    [
        4.076_741_66 * l - 3.307_711_59 * m + 0.230_969_93 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_09 * l - 0.703_418_61 * m + 1.707_614_7 * s,
    ]
    .map(|part| part.clamp(0.0, 1.0))
}

/// How a colour is written in a picture.
pub fn bytes(color: [f64; 3]) -> [u8; 3] {
    color.map(|part| {
        let part =
            if part <= 0.003_130_8 { part * 12.92 } else { 1.055 * part.powf(1.0 / 2.4) - 0.055 };
        (part * 255.0).round() as u8
    })
}
