//! The inks of the icons, each row from dark to light.

use crate::wren::Part;

pub struct Inks {
    back: [u32; 5],
    wing: [u32; 4],
    line: u32,
}

/// The green of Moss, but as strong as the colours of the birds on the start page.
pub const HEDGEWREN: Inks = Inks {
    back: [0x14_583C, 0x1F_8A55, 0x44_B96A, 0x86_DB7C, 0xCB_F39B],
    wing: [0x12_271F, 0x14_483A, 0x1C_7154, 0x35_A071],
    line: 0x12_271F,
};
/// The purple of Rosehip.
pub const DEV: Inks = Inks {
    back: [0x5A_2270, 0x8E_3F9E, 0xC7_65B4, 0xEE_98BE, 0xFF_D0CE],
    wing: [0x2A_1338, 0x44_205E, 0x6A_3390, 0x94_52B8],
    line: 0x2A_1338,
};

/// The same in both: gold like the blue tit, and a beak in the orange of the bluebird.
const BREAST: [u32; 5] = [0xB4_741A, 0xE3_A52E, 0xF8_CC4E, 0xFC_E48C, 0xFF_F6CF];
const BEAK: [u32; 3] = [0xA8_481E, 0xE8_832C, 0xF9_B24C];
const WHITE: [u32; 1] = [0xFF_FFFF];
const EYE: [u32; 1] = [0x10_1820];

impl Inks {
    /// The ink for a tone from 0 to 1. `order` says where the dot is in the order in which dots
    /// become lighter, from 0 to 1. With a larger `edge`, fewer dots mix two inks.
    pub fn ink(&self, part: Part, tone: f64, order: f64, edge: f64) -> [u8; 3] {
        let row: &[u32] = match part {
            Part::Back => &self.back,
            Part::Wing => &self.wing,
            Part::Line => std::slice::from_ref(&self.line),
            Part::Breast => &BREAST,
            Part::Beak => &BEAK,
            Part::Stripe | Part::Light => &WHITE,
            Part::Eye => &EYE,
        };
        let step = tone.clamp(0.0, 1.0) * (row.len() - 1) as f64;
        let is_lighter = (step.fract() - 0.5) * edge + 0.5 > order;
        let index = step as usize + usize::from(is_lighter);
        let [_, red, green, blue] = row[index.min(row.len() - 1)].to_be_bytes();
        [red, green, blue]
    }
}
