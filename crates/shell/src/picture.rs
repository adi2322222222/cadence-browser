//! The pixel art on the start page. It is part of the program, so nothing is loaded for it.

use std::hash::{BuildHasher, RandomState};

use egui::{
    Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions, TextureWrapMode,
    pos2, vec2,
};

use crate::look::MINT;

const WIDTH: usize = 384;
const HEIGHT: usize = 208;
/// How many rows it takes for a picture to turn into the green of the window.
const FADE: usize = 64;

/// A photo that `tools/redraw.py` drew again with 16 colours.
struct Picture {
    name: &'static str,
    /// Who took the photo. The licence asks for this.
    author: &'static str,
    file: &'static [u8],
}

const PICTURES: [Picture; 17] = [
    Picture { name: "Clownfish", author: "lix", file: include_bytes!("../pictures/clownfish.png") },
    Picture {
        name: "The Sphinx and the pyramids of Giza, Egypt",
        author: "Roderick Eime",
        file: include_bytes!("../pictures/giza.png"),
    },
    Picture {
        name: "Manta ray",
        author: "Justin Henry",
        file: include_bytes!("../pictures/manta-ray.png"),
    },
    Picture {
        name: "Mount Fuji, Japan",
        author: "Yoshikazu TAKADA",
        file: include_bytes!("../pictures/fuji.png"),
    },
    Picture {
        name: "Machu Picchu, Peru",
        author: "Eric Hossinger",
        file: include_bytes!("../pictures/machu-picchu.png"),
    },
    Picture { name: "Koi", author: "LASZLO ILYES", file: include_bytes!("../pictures/koi.png") },
    Picture {
        name: "Golden Gate Bridge, San Francisco",
        author: "Dimitry B.",
        file: include_bytes!("../pictures/golden-gate.png"),
    },
    Picture {
        name: "Chichen Itza, Mexico",
        author: "Kyle Simourd",
        file: include_bytes!("../pictures/chichen-itza.png"),
    },
    Picture {
        name: "Yellow striped fish",
        author: "Chris Williamson",
        file: include_bytes!("../pictures/striped-fish.png"),
    },
    Picture {
        name: "The Grand Canal in Venice, Italy",
        author: "Mark Hintsa",
        file: include_bytes!("../pictures/venice.png"),
    },
    Picture {
        name: "The Great Wall of China",
        author: "dailyjoke23",
        file: include_bytes!("../pictures/great-wall.png"),
    },
    Picture {
        name: "Yellow tang",
        author: "Diana",
        file: include_bytes!("../pictures/yellow-tang.png"),
    },
    Picture {
        name: "Stonehenge, England",
        author: "Nelo Hotsuma",
        file: include_bytes!("../pictures/stonehenge.png"),
    },
    Picture {
        name: "Matterhorn, Switzerland",
        author: "paula le dieu",
        file: include_bytes!("../pictures/matterhorn.png"),
    },
    Picture {
        name: "Copperband butterflyfish",
        author: "Kathy",
        file: include_bytes!("../pictures/butterflyfish.png"),
    },
    Picture {
        name: "The Colosseum in Rome, Italy",
        author: "Joy",
        file: include_bytes!("../pictures/colosseum.png"),
    },
    Picture {
        name: "The gate of Miyajima, Japan",
        author: "SuperTaiyaki",
        file: include_bytes!("../pictures/miyajima.png"),
    },
];

/// Shows one picture after another. Only the one in the window is in memory.
pub struct Gallery {
    current: usize,
    loaded: Option<Loaded>,
}

struct Loaded {
    picture: TextureHandle,
    fade: TextureHandle,
}

impl Default for Gallery {
    fn default() -> Self {
        // Every start begins somewhere else.
        let random = RandomState::new().hash_one(()) as usize;
        Self { current: random % PICTURES.len(), loaded: None }
    }
}

impl Gallery {
    pub fn next(&mut self) {
        self.current = (self.current + 1) % PICTURES.len();
        self.loaded = None;
    }

    /// Frees the memory while something else is in the window. Then it is the next one's turn.
    pub fn put_away(&mut self) {
        if self.loaded.is_some() {
            self.next();
        }
    }

    pub fn name(&self) -> &'static str {
        PICTURES[self.current].name
    }

    pub fn author(&self) -> &'static str {
        PICTURES[self.current].author
    }

    /// Fills the area with the picture, and lets it fall apart into the green at the bottom.
    pub fn show(&mut self, painter: &Painter, area: Rect) {
        let loaded = self.loaded.get_or_insert_with(|| Loaded {
            picture: load(painter.ctx(), &PICTURES[self.current]),
            fade: fade(painter.ctx()),
        });
        // Each dot takes a whole number of pixels, or some would look bigger than others.
        let scale = painter.pixels_per_point();
        let (width, height) = (area.width() * scale, area.height() * scale);
        let dot = (width / WIDTH as f32).max(height / HEIGHT as f32).ceil().max(1.0);
        let left = ((width - WIDTH as f32 * dot) / 2.0).round();
        let rows = (height / dot).floor();
        // What matters is mostly in the upper half, and the lower part turns green anyway.
        let hidden = ((HEIGHT as f32 - rows) * 0.3).round();

        let place = |row: f32, rows: usize| {
            let corner = pos2(left, (row * dot).round()) / scale + area.min.to_vec2();
            Rect::from_min_size(corner, vec2(WIDTH as f32, rows as f32) * dot / scale)
        };
        let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(loaded.picture.id(), place(-hidden, HEIGHT), whole, Color32::WHITE);
        let across = Rect::from_min_max(pos2(0.0, 0.0), pos2((WIDTH / 8) as f32, 1.0));
        painter.image(loaded.fade.id(), place(rows - FADE as f32, FADE), across, Color32::WHITE);
        // What is left below the last whole row.
        let rest = area.with_min_y(area.min.y + rows * dot / scale);
        painter.rect_filled(rest, 0.0, MINT);
    }
}

/// Everyone who took one of the photos.
pub fn credits() -> String {
    let credits = PICTURES.iter().map(|picture| format!("{} ({})", picture.name, picture.author));
    credits.collect::<Vec<_>>().join(", ")
}

fn load(ctx: &Context, picture: &Picture) -> TextureHandle {
    let pixels = decode(picture.file).expect("the program has only pictures that it can read");
    let image = ColorImage::from_rgb([WIDTH, HEIGHT], &pixels);
    ctx.load_texture("start picture", image, TextureOptions::NEAREST)
}

/// The red, green and blue of every pixel.
fn decode(file: &[u8]) -> Result<Vec<u8>, png::DecodingError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let mut pixels = vec![0; WIDTH * HEIGHT * 3];
    reader.next_frame(&mut pixels)?;
    Ok(pixels)
}

/// Dots of green that get closer to each other further down. It repeats every eight pixels.
fn fade(ctx: &Context) -> TextureHandle {
    let dots = (0..FADE * 8).map(|index| {
        let (x, y) = (index % 8, index / 8);
        let share = (y as f32 + 0.5) / (FADE as f32 * 0.9);
        let share = share * share * (3.0 - 2.0 * share.min(1.0));
        if share > threshold(x, y) { MINT } else { Color32::TRANSPARENT }
    });
    let image = ColorImage::new([8, FADE], dots.collect());
    let options = TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST };
    ctx.load_texture("start picture fade", image, options)
}

/// When a dot turns green, from 0 to 1. This is the Bayer pattern, which spreads dots evenly.
fn threshold(x: usize, y: usize) -> f32 {
    let mut order = 0;
    for bit in 0..3 {
        let (x, y) = (x >> bit & 1, y >> bit & 1);
        order = order << 2 | (x ^ y) << 1 | y;
    }
    (order as f32 + 0.5) / 64.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_can_be_read_and_has_its_credit() {
        let credits = include_str!("../pictures/README.md");
        for picture in &PICTURES {
            let pixels = decode(picture.file).unwrap();
            assert!(pixels.iter().any(|value| *value > 128), "{} is dark", picture.name);
            assert!(credits.contains(&format!("| {} |", picture.author)), "{}", picture.author);
        }
        assert_eq!(credits.matches(".png` |").count(), PICTURES.len());
    }

    #[test]
    fn the_dots_are_spread_evenly() {
        let mut order: Vec<_> = (0..64).map(|i| (threshold(i % 8, i / 8) * 64.0) as u32).collect();
        assert_eq!(
            [threshold(0, 0), threshold(1, 1), threshold(1, 0)].map(|t| (t * 4.0) as u32),
            [0, 1, 2]
        );
        order.sort_unstable();
        assert_eq!(order, (0..64).collect::<Vec<_>>());
    }

    #[test]
    fn a_picture_that_was_shown_makes_room_for_the_next() {
        let ctx = Context::default();
        let mut gallery = Gallery::default();
        let first = gallery.name();
        gallery.put_away();
        assert_eq!(gallery.name(), first);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            gallery.show(ui.painter(), Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 400.0)));
        });
        gallery.put_away();
        assert_ne!(gallery.name(), first);
        assert!(gallery.loaded.is_none());
    }
}
