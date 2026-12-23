//! The pixel art behind the start page. It is part of the program, so nothing is loaded for it.

use std::hash::{BuildHasher, RandomState};

use egui::{
    Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions, pos2, vec2,
};

use crate::look::{INK, PAPER};

const WIDTH: usize = 420;
const HEIGHT: usize = 256;
/// The rows that the name of the browser can be on. The scenes are calm there.
const CALM: std::ops::Range<usize> = 24..72;

/// A picture that `tools/scenes/draw.py` draws.
struct Scene {
    name: &'static str,
    file: &'static [u8],
}

const SCENES: [Scene; 12] = [
    Scene { name: "Clownfish", file: include_bytes!("../pictures/clownfish.png") },
    Scene { name: "Mount Fuji, Japan", file: include_bytes!("../pictures/fuji.png") },
    Scene { name: "Manta ray", file: include_bytes!("../pictures/manta-ray.png") },
    Scene { name: "Giza, Egypt", file: include_bytes!("../pictures/giza.png") },
    Scene {
        name: "Golden Gate Bridge, San Francisco",
        file: include_bytes!("../pictures/golden-gate.png"),
    },
    Scene { name: "Koi pond", file: include_bytes!("../pictures/koi.png") },
    Scene { name: "Gate of Miyajima, Japan", file: include_bytes!("../pictures/miyajima.png") },
    Scene { name: "Paris, France", file: include_bytes!("../pictures/paris.png") },
    Scene { name: "Coral reef", file: include_bytes!("../pictures/reef.png") },
    Scene { name: "Great Wall of China", file: include_bytes!("../pictures/great-wall.png") },
    Scene { name: "Stonehenge, England", file: include_bytes!("../pictures/stonehenge.png") },
    Scene { name: "Taj Mahal, India", file: include_bytes!("../pictures/taj-mahal.png") },
];

/// Shows one scene after another. Only the one in the window is in memory.
pub struct Scenery {
    current: usize,
    loaded: Option<Loaded>,
}

struct Loaded {
    picture: TextureHandle,
    text: Color32,
}

impl Default for Scenery {
    fn default() -> Self {
        // Every start begins somewhere else.
        let random = RandomState::new().hash_one(()) as usize;
        Self { current: random % SCENES.len(), loaded: None }
    }
}

impl Scenery {
    pub fn next(&mut self) {
        self.current = (self.current + 1) % SCENES.len();
        self.loaded = None;
    }

    /// Frees the memory while something else is in the window. Then it is the next one's turn.
    pub fn put_away(&mut self) {
        if self.loaded.is_some() {
            self.next();
        }
    }

    pub fn name(&self) -> &'static str {
        SCENES[self.current].name
    }

    /// The colour for text on the upper part of the scene.
    pub fn text(&self) -> Color32 {
        self.loaded.as_ref().map_or(INK, |loaded| loaded.text)
    }

    /// Fills the whole area with the scene. What doesn't fit is left out at the top and the sides.
    pub fn show(&mut self, painter: &Painter, area: Rect) {
        let loaded = self.loaded.get_or_insert_with(|| load(painter.ctx(), &SCENES[self.current]));
        // Each dot takes a whole number of pixels, or some would look bigger than others.
        let scale = painter.pixels_per_point();
        let pixels = area.size() * scale;
        let dot = (pixels.x / WIDTH as f32).max(pixels.y / HEIGHT as f32).ceil().max(1.0);
        let size = vec2(WIDTH as f32, HEIGHT as f32) * dot;
        let corner = vec2(((pixels.x - size.x) / 2.0).round(), (pixels.y - size.y).round());
        let place = Rect::from_min_size(area.min + corner / scale, size / scale);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
        painter.image(loaded.picture.id(), place, whole, Color32::WHITE);
    }
}

fn load(ctx: &Context, scene: &Scene) -> Loaded {
    let pixels = decode(scene.file).expect("the program has only pictures that it can read");
    let image = ColorImage::from_rgb([WIDTH, HEIGHT], &pixels);
    let back = average(&pixels);
    let text = if contrast(PAPER, back) > contrast(INK, back) { PAPER } else { INK };
    Loaded { picture: ctx.load_texture("scene", image, TextureOptions::NEAREST), text }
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

/// The average colour of the calm part.
fn average(pixels: &[u8]) -> Color32 {
    let calm = pixels[CALM.start * WIDTH * 3..CALM.end * WIDTH * 3].as_chunks::<3>().0;
    let sum = |part: usize| calm.iter().map(|pixel| usize::from(pixel[part])).sum::<usize>();
    let [red, green, blue] = [0, 1, 2].map(|part| (sum(part) / calm.len()) as u8);
    Color32::from_rgb(red, green, blue)
}

/// How well one colour can be read on another one, from 1 to 21, as WCAG 2 measures it.
fn contrast(one: Color32, other: Color32) -> f32 {
    let light = |colour: Color32| {
        let colour = egui::Rgba::from(colour);
        0.2126 * colour.r() + 0.7152 * colour.g() + 0.0722 * colour.b() + 0.05
    };
    let (one, other) = (light(one), light(other));
    one.max(other) / one.min(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_can_be_read_on_every_scene() {
        let ctx = Context::default();
        for scene in &SCENES {
            let back = average(&decode(scene.file).unwrap());
            let contrast = contrast(load(&ctx, scene).text, back);
            assert!(contrast >= 4.5, "{}: {contrast}", scene.name);
        }
    }

    #[test]
    fn contrast_is_measured_like_in_wcag() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!(
            (contrast(Color32::from_rgb(0x76, 0x76, 0x76), Color32::WHITE) - 4.54).abs() < 0.01
        );
    }

    #[test]
    fn a_scene_that_was_shown_makes_room_for_the_next() {
        let mut scenery = Scenery::default();
        let first = scenery.name();
        scenery.put_away();
        assert_eq!(scenery.name(), first);
        let _ = Context::default().run_ui(egui::RawInput::default(), |ui| {
            scenery.show(ui.painter(), Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 400.0)));
        });
        scenery.put_away();
        assert_ne!(scenery.name(), first);
        assert!(scenery.loaded.is_none());
    }
}
