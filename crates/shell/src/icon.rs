//! The small pictures of websites in the sidebar.

use std::sync::{Arc, OnceLock};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use hedgewren_engine::ICON_SIZE;
use serde::{Deserialize, Serialize};

use crate::inks;

/// The icon of a website. Copies share one picture on the graphics card.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Icon(Arc<Picture>);

struct Picture {
    /// Red, green, blue and opacity of every pixel.
    pixels: Vec<u8>,
    /// A dark and a light colour of the icon, each with a thirtieth of the picture beyond it.
    tones: [Color32; 2],
    texture: OnceLock<TextureHandle>,
}

impl Icon {
    pub fn new(pixels: Vec<u8>) -> Option<Self> {
        let is_right = pixels.len() == ICON_SIZE * ICON_SIZE * 4;
        is_right.then(|| {
            let tones = tones(&pixels);
            Self(Arc::new(Picture { pixels, tones, texture: OnceLock::new() }))
        })
    }

    #[cfg(test)]
    pub fn filled(value: u8) -> Self {
        Self::new(vec![value; ICON_SIZE * ICON_SIZE * 4]).unwrap()
    }

    pub fn texture(&self, ctx: &Context) -> TextureId {
        let load = || {
            let image = ColorImage::new([ICON_SIZE; 2], colours(&self.0.pixels).collect());
            ctx.load_texture("icon", image, TextureOptions::LINEAR)
        };
        self.0.texture.get_or_init(load).id()
    }

    /// Whether someone can see the icon on this ground. A black one gets lost in the dark.
    pub fn stands_out(&self, ground: Color32) -> bool {
        self.0.tones.iter().any(|tone| inks::stands_out(*tone, ground))
    }
}

impl PartialEq for Icon {
    fn eq(&self, other: &Self) -> bool {
        self.0.pixels == other.0.pixels
    }
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Icon")
    }
}

impl From<Icon> for String {
    fn from(icon: Icon) -> Self {
        STANDARD.encode(&icon.0.pixels)
    }
}

impl TryFrom<String> for Icon {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let pixels = STANDARD.decode(text).map_err(|_| "an icon isn't base64")?;
        Self::new(pixels).ok_or("an icon has the wrong size")
    }
}

fn colours(pixels: &[u8]) -> impl Iterator<Item = Color32> {
    let pixels = pixels.as_chunks::<4>().0.iter();
    pixels.map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]))
}

fn tones(pixels: &[u8]) -> [Color32; 2] {
    let seen = colours(pixels).filter(|colour| colour.a() > 127);
    let mut seen: Vec<Color32> = seen.map(|colour| colour.to_opaque()).collect();
    seen.sort_by(|one, other| inks::light(*one).total_cmp(&inks::light(*other)));
    // Thin letters on white, such as the one of Wikipedia, cover only a few pixels.
    [1, 29].map(|part| seen.get(seen.len() * part / 30).copied().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_black_icon_gets_lost_only_in_the_dark() {
        let night = Color32::from_rgb(72, 44, 62);
        let day = Color32::from_rgb(203, 234, 223);
        // A black sign without a ground of its own, such as the one of X.
        let icon = |sign: [u8; 4], rest: [u8; 4]| {
            let pixel = |i: usize| if i % 5 < 2 { sign } else { rest };
            Icon::new((0..ICON_SIZE * ICON_SIZE).flat_map(pixel).collect()).unwrap()
        };
        let black = icon([0, 0, 0, 255], [0; 4]);
        assert!(!black.stands_out(night));
        assert!(black.stands_out(day));
        let white = icon([255; 4], [0; 4]);
        assert!(white.stands_out(night));
        assert!(!white.stands_out(day));
        // A white sign on black shows everywhere.
        let both = icon([255; 4], [0, 0, 0, 255]);
        assert!(both.stands_out(night) && both.stands_out(day));
        let thin = |i: usize| if i.is_multiple_of(20) { [0, 0, 0, 255] } else { [255; 4] };
        let thin = Icon::new((0..ICON_SIZE * ICON_SIZE).flat_map(thin).collect()).unwrap();
        assert!(thin.stands_out(day));
        // A green one of the same lightness shows too, because the ground has another colour.
        assert!(icon([30, 215, 96, 255], [0; 4]).stands_out(day));
    }
}
