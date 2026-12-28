//! The inks of the icons.

use crate::wren::Part;

pub struct Inks {
    /// From the middle of the sun to its edge.
    sun: [u32; 5],
    /// From the tail to the belly.
    bird: [u32; 3],
    /// From the upper edge of the wing to the lower one.
    wing: [u32; 3],
    /// From the top of the hedge down.
    hedge: [u32; 3],
    /// The eye and the stripe over it.
    eye: u32,
}

/// The green of Moss in the gold of a morning.
pub const HEDGEWREN: Inks = Inks {
    sun: [0xFF_F8DC, 0xFF_E58E, 0xFB_C24A, 0xEE_8A3C, 0xC9_502A],
    bird: [0x1F_6B49, 0x14_402F, 0x12_271F],
    wing: [0x2E_8A5C, 0x1F_6B49, 0x14_402F],
    hedge: [0x5D_B073, 0x1F_8A55, 0x14_583C],
    eye: 0xFF_F3C4,
};
/// The purple and the pink of Rosehip.
pub const DEV: Inks = Inks {
    sun: [0xFF_F6E6, 0xFF_D9B8, 0xF9_A98C, 0xE8_707A, 0xB8_487A],
    bird: [0x6C_2F72, 0x3E_1C52, 0x2A_1338],
    wing: [0x8A_3C9A, 0x6C_2F72, 0x3E_1C52],
    hedge: [0xC7_65B4, 0x8E_3F9E, 0x5A_2270],
    eye: 0xFF_E9CF,
};

impl Inks {
    /// The inks of a part, between which `print.rs` goes from the first to the last.
    pub fn of(&self, part: Part) -> &[u32] {
        match part {
            Part::Sun => &self.sun,
            Part::Bird => &self.bird,
            Part::Wing => &self.wing,
            Part::Rib => &self.bird[2..],
            Part::Stripe => std::slice::from_ref(&self.eye),
            Part::Hedge => &self.hedge,
        }
    }
}
