//! The small pictures of websites in the sidebar.

use std::sync::{Arc, OnceLock};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use hedgewren_engine::ICON_SIZE;
use serde::{Deserialize, Serialize};

/// The icon of a website. Copies share one picture on the graphics card.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Icon(Arc<Picture>);

struct Picture {
    /// Red, green, blue and opacity of every pixel.
    pixels: Vec<u8>,
    texture: OnceLock<TextureHandle>,
}

impl Icon {
    pub fn new(pixels: Vec<u8>) -> Option<Self> {
        let is_right = pixels.len() == ICON_SIZE * ICON_SIZE * 4;
        is_right.then(|| Self(Arc::new(Picture { pixels, texture: OnceLock::new() })))
    }

    #[cfg(test)]
    pub fn filled(value: u8) -> Self {
        Self::new(vec![value; ICON_SIZE * ICON_SIZE * 4]).unwrap()
    }

    pub fn texture(&self, ctx: &Context) -> TextureId {
        let load = || {
            let pixels = self.0.pixels.as_chunks::<4>().0.iter();
            let pixels = pixels.map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]));
            let image = ColorImage::new([ICON_SIZE; 2], pixels.collect());
            ctx.load_texture("icon", image, TextureOptions::LINEAR)
        };
        self.0.texture.get_or_init(load).id()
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
