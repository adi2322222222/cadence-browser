//! The colours that the pictures and the window share.
//!
//! A set has one row of inks from dark to light, and one accent. The window takes all of its
//! colours from the same row as the picture, so they always go together. In the window's own parts,
//! the accent means one thing only: blocked.

use egui::{Color32, Rgba};
use serde::{Deserialize, Serialize};

/// How many inks a picture has: first the row from dark to light, then the accent.
pub const TONES: usize = 8;
pub const ACCENTS: usize = 4;

/// The sets are named after what grows and lives in a hedge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Inks {
    #[default]
    Moss,
    Sloe,
    Rosehip,
    Kingfisher,
    Barley,
    Flint,
}

/// Everything that one set looks like by day or by night.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub is_night: bool,
    /// Behind everything that isn't a page.
    pub ground: Color32,
    /// Bookmarks, buttons, and what is under the pointer.
    pub shade: Color32,
    /// Fields, menus and the tab in front.
    pub paper: Color32,
    /// Text.
    pub ink: Color32,
    /// Quiet text, and requests that went out.
    pub faded: Color32,
    /// Behind selected text.
    pub picked: Color32,
    /// Requests that were blocked.
    pub accent: Color32,
    /// What the dots of a picture can be.
    pub dots: [Color32; TONES + ACCENTS],
}

impl Colours {
    /// Quieter than `faded`, but still easy to see as a drawing of thin lines.
    pub fn resting(&self) -> Color32 {
        self.faded.gamma_multiply(0.7)
    }
}

impl Inks {
    pub const ALL: [Self; 6] =
        [Self::Moss, Self::Sloe, Self::Rosehip, Self::Kingfisher, Self::Barley, Self::Flint];

    pub fn name(self) -> &'static str {
        match self {
            Self::Moss => "Moss",
            Self::Sloe => "Sloe",
            Self::Rosehip => "Rosehip",
            Self::Kingfisher => "Kingfisher",
            Self::Barley => "Barley",
            Self::Flint => "Flint",
        }
    }

    /// The row and the accent, each from dark to light.
    fn stops(self) -> ([u32; 5], [u32; 3]) {
        match self {
            Self::Moss => {
                ([0x12271F, 0x2C5A47, 0x6FA07F, 0xB7D6AE, 0xEEF6E1], [0x7A2F1C, 0xDB6A3F, 0xF8C39A])
            }
            Self::Sloe => {
                ([0x14163A, 0x353E82, 0x747FC4, 0xB6BEE8, 0xF0F2FC], [0x7D3A1E, 0xEE8F4C, 0xFCD9A8])
            }
            Self::Rosehip => {
                ([0x2A1338, 0x6C2F62, 0xC75F68, 0xF3AE8C, 0xFDEBD6], [0x17424F, 0x2F8A8C, 0xA5DCCB])
            }
            Self::Kingfisher => {
                ([0x06252F, 0x0E5763, 0x3E9C9E, 0x9AD6C8, 0xE9F8EF], [0x8A2F1E, 0xEF7A45, 0xFFCF9E])
            }
            Self::Barley => {
                ([0x2E1F33, 0x6E4650, 0xBF8658, 0xEBC67E, 0xFBF2D3], [0x6E1F2A, 0xCF4A3C, 0xF6A988])
            }
            Self::Flint => {
                ([0x191C21, 0x454C55, 0x87919A, 0xC4CBCE, 0xF3F5F3], [0x6B2433, 0xC8485A, 0xF2B0AE])
            }
        }
    }

    pub fn colours(self, is_night: bool) -> Colours {
        let (row, accent) = self.stops();
        // Both go from 0, which is dark, to 1.
        let tone = |place: f32| between(&row, place);
        let accent = |place: f32| between(&accent, place);
        let dots = std::array::from_fn(|index| match index.checked_sub(TONES) {
            None => tone(index as f32 / (TONES - 1) as f32),
            Some(index) => accent(index as f32 / (ACCENTS - 1) as f32),
        });
        if is_night {
            Colours {
                is_night,
                ground: tone(0.107),
                shade: tone(0.207),
                paper: tone(0.021),
                ink: tone(0.986),
                faded: tone(0.714),
                picked: tone(0.329),
                accent: accent(0.82),
                dots,
            }
        } else {
            Colours {
                is_night,
                ground: tone(0.907),
                shade: tone(0.793),
                paper: between(&[row[4], 0xFF_FFFF], 0.55),
                ink: tone(0.021),
                faded: tone(0.25),
                picked: tone(0.70),
                accent: accent(0.13),
                dots,
            }
        }
    }
}

/// A colour in OKLab, where the middle of two colours also looks like their middle.
#[derive(Clone, Copy)]
struct Lab([f32; 3]);

fn lab(color: Color32) -> Lab {
    let color = Rgba::from(color);
    let [r, g, b] = [color.r(), color.g(), color.b()];
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    Lab([
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ])
}

impl From<Lab> for Color32 {
    fn from(Lab([light, a, b]): Lab) -> Self {
        let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        Rgba::from_rgb(
            (4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s).clamp(0.0, 1.0),
            (-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s).clamp(0.0, 1.0),
            (-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s).clamp(0.0, 1.0),
        )
        .into()
    }
}

/// The colour at a place between the first stop, at 0, and the last one, at 1.
fn between(stops: &[u32], place: f32) -> Color32 {
    let color = |stop: u32| {
        let [_, r, g, b] = stop.to_be_bytes();
        lab(Color32::from_rgb(r, g, b)).0
    };
    let place = place * (stops.len() - 1) as f32;
    let index = (place as usize).min(stops.len() - 2);
    let (from, to, part) = (color(stops[index]), color(stops[index + 1]), place - index as f32);
    Lab(std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)).into()
}

/// How well one colour can be read on another one, from 1 to 21, as WCAG 2 measures it.
pub fn contrast(one: Color32, other: Color32) -> f32 {
    let light = |color: Color32| {
        let color = Rgba::from(color);
        0.2126 * color.r() + 0.7152 * color.g() + 0.0722 * color.b() + 0.05
    };
    let (one, other) = (light(one), light(other));
    one.max(other) / one.min(other)
}

/// How light a colour looks, from 0 to 1.
pub fn light(color: Color32) -> f32 {
    lab(color).0[0]
}

/// Whether a drawing in one colour can be seen on another one: it is lighter, darker or has
/// another colour. Texts need more than that.
pub fn stands_out(one: Color32, other: Color32) -> bool {
    let (Lab([_, a, b]), Lab([_, other_a, other_b])) = (lab(one), lab(other));
    contrast(one, other) >= 2.0 || (a - other_a).hypot(b - other_b) >= 0.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_can_be_read_with_every_set() {
        for inks in Inks::ALL {
            for is_night in [false, true] {
                let colours = inks.colours(is_night);
                let Colours { ground, shade, paper, ink, faded, picked, accent, .. } = colours;
                for back in [ground, shade, paper, picked] {
                    assert!(contrast(ink, back) >= 5.0, "text: {inks:?} {is_night}");
                }
                for back in [ground, shade, paper] {
                    assert!(contrast(faded, back) >= 5.0, "quiet text: {inks:?} {is_night}");
                }
                // WCAG 2 asks for this between a drawing and what is behind it. It must also look
                // different from a button that works.
                let resting = ground.blend(colours.resting());
                assert!(contrast(resting, ground) >= 3.0, "resting: {inks:?} {is_night}");
                assert!(contrast(ink, resting) >= 2.0, "resting: {inks:?} {is_night}");
                let blocked = contrast(accent, ground);
                assert!(blocked >= 4.5, "blocked: {inks:?} {is_night} {blocked}");
            }
        }
    }

    /// The setup program and the icon take their colours from there.
    #[test]
    fn the_design_page_has_the_same_colours() {
        let page = include_str!("../../../docs/DESIGN.md");
        for inks in Inks::ALL {
            for is_night in [false, true] {
                let colours = inks.colours(is_night);
                let Colours { ground, shade, paper, ink, faded, picked, accent, .. } = colours;
                let time = if is_night { "night" } else { "day" };
                let mut row = format!("| {}, {time} |", inks.name());
                for color in [ground, shade, paper, ink, faded, picked, accent] {
                    let [red, green, blue, _] = color.to_array();
                    row += &format!(" `#{red:02X}{green:02X}{blue:02X}` |");
                }
                assert!(page.contains(&row), "docs/DESIGN.md should have this row:\n{row}");
            }
        }
    }

    #[test]
    fn a_row_begins_and_ends_with_its_stops() {
        let dots = Inks::Moss.colours(false).dots;
        assert_eq!(dots[0], Color32::from_rgb(0x12, 0x27, 0x1F));
        assert_eq!(dots[TONES - 1], Color32::from_rgb(0xEE, 0xF6, 0xE1));
        assert_eq!(dots[TONES], Color32::from_rgb(0x7A, 0x2F, 0x1C));
    }

    #[test]
    fn contrast_is_measured_like_in_wcag() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        let gray = Color32::from_rgb(0x76, 0x76, 0x76);
        assert!((contrast(gray, Color32::WHITE) - 4.54).abs() < 0.01);
    }
}
