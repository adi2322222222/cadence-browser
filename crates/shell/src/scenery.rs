//! The pictures behind the start page. They are part of the program, so nothing is loaded for them.
//!
//! A file only says which ink each dot has, and the window has the colours. That is why every
//! picture goes with every set of colours.

use std::hash::{BuildHasher, RandomState};
use std::time::{Duration, Instant};

use egui::{
    Color32, ColorImage, Context, Painter, Rect, Shape, TextureHandle, TextureId, TextureOptions,
    Vec2, pos2, vec2,
};

use crate::dots::threshold;
use crate::inks::{Colours, Inks, TONES, contrast};
use crate::memory::{Look, Picture};

const WIDTH: usize = 640;
const HEIGHT: usize = 400;
/// The part that is behind the title. The scenes are calm there.
const CALM: Rect = Rect::from_min_max(pos2(200.0, 48.0), pos2(440.0, 88.0));
/// The size of a scene in the file with all of them.
pub const SMALL: Vec2 = vec2(84.0, 52.0);
/// The size of the view of a scene that is at the top of the sidebar, in dots.
const STRIP: Vec2 = vec2(180.0, 48.0);
/// How long one picture takes to turn into another.
const CHANGE: Duration = Duration::from_millis(320);
const STEPS: f32 = 16.0;

/// A picture that `tools/scenes/draw.py` draws.
pub struct Scene {
    /// What it is called in the settings and in the name of its file.
    id: &'static str,
    pub name: &'static str,
    /// The colours that suit it best.
    inks: Inks,
    day: &'static [u8],
    night: &'static [u8],
}

macro_rules! scene {
    ($id:literal, $name:literal, $inks:ident) => {
        Scene {
            id: $id,
            name: $name,
            inks: Inks::$inks,
            day: include_bytes!(concat!("../pictures/", $id, "-day.png")),
            night: include_bytes!(concat!("../pictures/", $id, "-night.png")),
        }
    };
}

/// In the same order as in `small.png` and `strips.png`.
pub const SCENES: [Scene; 11] = [
    scene!("clownfish", "Clownfish", Kingfisher),
    scene!("fuji", "Mount Fuji, Japan", Flint),
    scene!("giza", "Giza, Egypt", Barley),
    scene!("golden-gate", "Golden Gate Bridge, San Francisco", Sloe),
    scene!("great-wall", "Great Wall of China", Barley),
    scene!("koi", "Koi pond", Moss),
    scene!("manta-ray", "Manta rays", Sloe),
    scene!("miyajima", "Gate of Miyajima, Japan", Kingfisher),
    scene!("paris", "Paris, France", Flint),
    scene!("stonehenge", "Stonehenge, England", Moss),
    scene!("taj-mahal", "Taj Mahal, India", Rosehip),
];
const ALL_SMALL: &[u8] = include_bytes!("../pictures/small.png");
const ALL_STRIPS: &[u8] = include_bytes!("../pictures/strips.png");

/// Shows one scene. Only what is in the window is in memory.
pub struct Scenery {
    /// The scene of this start, for people who want another one every time.
    current: usize,
    /// How far down the current space is in the list of all spaces. Every space has a scene of its
    /// own, so that it looks like another place.
    pub space: usize,
    shown: Option<Shown>,
    strip: Option<(usize, Colours, TextureHandle)>,
    /// All scenes, small, while someone chooses between them.
    small: Option<(Colours, TextureHandle)>,
}

struct Shown {
    scene: usize,
    colours: Colours,
    texture: TextureHandle,
    /// The colour of a title on it.
    title: Color32,
    change: Option<Change>,
}

/// One picture turns into another, dot by dot.
struct Change {
    from: Vec<Color32>,
    to: Vec<Color32>,
    since: Instant,
    step: f32,
}

impl Default for Scenery {
    fn default() -> Self {
        let random = RandomState::new().hash_one(()) as usize;
        Self { current: random % SCENES.len(), space: 0, shown: None, strip: None, small: None }
    }
}

impl Scenery {
    /// The scene of the current space, if there is one.
    pub fn scene(&self, look: &Look) -> Option<usize> {
        let first = match &look.picture {
            Picture::Any => self.current,
            // A newer Hedgewren may have scenes that this one doesn't.
            Picture::Always(id) => {
                SCENES.iter().position(|scene| scene.id == id).unwrap_or(self.current)
            }
            Picture::Nothing => return None,
        };
        Some((first + self.space) % SCENES.len())
    }

    /// The colours for the whole window.
    pub fn inks(&self, look: &Look) -> Inks {
        let suits = || self.scene(look).map(|scene| SCENES[scene].inks).unwrap_or_default();
        look.inks.unwrap_or_else(suits)
    }

    /// Goes to the next scene. Someone who wants to keep one keeps that one from now on.
    pub fn next(&mut self, look: &Look) -> Look {
        let next = self.scene(look).map_or(self.current, |scene| (scene + 1) % SCENES.len());
        self.choose(look, next, look.picture == Picture::Any)
    }

    /// Goes to a scene, for this start or for good. The other spaces get the ones after it.
    pub fn choose(&mut self, look: &Look, scene: usize, only_now: bool) -> Look {
        self.current = (scene + SCENES.len() - self.space % SCENES.len()) % SCENES.len();
        let id = SCENES[self.current].id.to_owned();
        let picture = if only_now { Picture::Any } else { Picture::Always(id) };
        Look { picture, ..look.clone() }
    }

    /// Frees the memory while something else is in the window.
    pub fn put_away(&mut self) {
        self.shown = None;
        self.put_small_away();
    }

    pub fn put_small_away(&mut self) {
        self.small = None;
    }

    /// The colour for a title on the upper part of the scene.
    pub fn title(&self) -> Option<Color32> {
        self.shown.as_ref().map(|shown| shown.title)
    }

    /// A scene that fills the whole area. What doesn't fit is left out at the bottom and the sides,
    /// because the title needs the calm part at the top.
    pub fn show(
        &mut self,
        painter: &Painter,
        area: Rect,
        scene: usize,
        colours: Colours,
    ) -> Option<Shape> {
        let ctx = painter.ctx();
        let is_same = |shown: &Shown| shown.scene == scene && shown.colours == colours;
        if !self.shown.as_ref().is_some_and(is_same) {
            let to = pixels(scene, &colours);
            let title = title(&to, &colours);
            self.shown = Some(match self.shown.take() {
                None => {
                    let texture = ctx.load_texture("scene", image(&to), TextureOptions::NEAREST);
                    Shown { scene, colours, texture, title, change: None }
                }
                Some(Shown { scene: old, colours: before, texture, .. }) => {
                    let from = pixels(old, &before);
                    let change = Some(Change { from, to, since: Instant::now(), step: 0.0 });
                    Shown { scene, colours, texture, title, change }
                }
            });
        }
        let shown = self.shown.as_mut()?;
        shown.go_on(ctx);
        let size = vec2(WIDTH as f32, HEIGHT as f32);
        let place = cover(area, size, painter.pixels_per_point());
        Some(Shape::image(shown.texture.id(), place, WHOLE, Color32::WHITE))
    }

    /// Fills the top of the sidebar with a wide view of a scene.
    pub fn show_strip(&mut self, painter: &Painter, area: Rect, scene: usize, colours: Colours) {
        let is_same = |(old, before, _): &(usize, Colours, TextureHandle)| {
            *old == scene && *before == colours
        };
        if !self.strip.as_ref().is_some_and(is_same) {
            let (width, height) = (STRIP.x as usize, STRIP.y as usize);
            let dots = colour(ALL_STRIPS, [width, height * 2 * SCENES.len()], &colours);
            let row = scene * 2 + usize::from(colours.is_night);
            let dots = dots[row * width * height..][..width * height].to_vec();
            let image = ColorImage::new([width, height], dots);
            let texture = painter.ctx().load_texture("strip", image, TextureOptions::NEAREST);
            self.strip = Some((scene, colours, texture));
        }
        let Some((_, _, texture)) = &self.strip else { return };
        let place = cover(area, STRIP, painter.pixels_per_point());
        let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
        painter.image(texture.id(), place, WHOLE, Color32::WHITE);
    }

    /// A small picture of a scene, and where it is in the texture.
    pub fn small(&mut self, ctx: &Context, scene: usize, colours: Colours) -> (TextureId, Rect) {
        if self.small.as_ref().is_none_or(|(before, _)| *before != colours) {
            let size = [SMALL.x as usize, SMALL.y as usize * 2 * SCENES.len()];
            let image = ColorImage::new(size, colour(ALL_SMALL, size, &colours));
            let texture = ctx.load_texture("small scenes", image, TextureOptions::NEAREST);
            self.small = Some((colours, texture));
        }
        let texture = self.small.as_ref().map(|(_, texture)| texture.id()).unwrap_or_default();
        let place = |row: usize| row as f32 / (2 * SCENES.len()) as f32;
        let row = scene * 2 + usize::from(colours.is_night);
        (texture, Rect::from_min_max(pos2(0.0, place(row)), pos2(1.0, place(row + 1))))
    }
}

const WHOLE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

/// Where a picture of `size` dots covers the whole area. Its middle is in the middle of the area,
/// and its upper edge at the upper one.
fn cover(area: Rect, size: Vec2, scale: f32) -> Rect {
    // Each dot takes a whole number of pixels, or some would look bigger than others.
    let pixels = area.size() * scale;
    let dot = (pixels.x / size.x).max(pixels.y / size.y).ceil().max(1.0);
    let size = size * dot;
    let corner = vec2(((pixels.x - size.x) / 2.0).round(), 0.0);
    Rect::from_min_size(area.min + corner / scale, size / scale)
}

impl Shown {
    fn go_on(&mut self, ctx: &Context) {
        let Some(change) = &mut self.change else { return };
        let part = change.since.elapsed().as_secs_f32() / CHANGE.as_secs_f32();
        let step = (part * STEPS).floor();
        if step >= STEPS {
            self.texture.set(image(&change.to), TextureOptions::NEAREST);
            self.change = None;
            return;
        }
        if step != change.step {
            change.step = step;
            let dot = |index: usize| {
                let is_new = threshold(index % WIDTH, index / WIDTH) < step / STEPS;
                if is_new { change.to[index] } else { change.from[index] }
            };
            let mixed: Vec<_> = (0..WIDTH * HEIGHT).map(dot).collect();
            self.texture.set(image(&mixed), TextureOptions::NEAREST);
        }
        ctx.request_repaint_after(CHANGE.div_f32(STEPS));
    }
}

fn image(pixels: &[Color32]) -> ColorImage {
    ColorImage::new([WIDTH, HEIGHT], pixels.to_vec())
}

/// The scene by day or by night, in these colours.
fn pixels(scene: usize, colours: &Colours) -> Vec<Color32> {
    let Scene { day, night, .. } = SCENES[scene];
    colour(if colours.is_night { night } else { day }, [WIDTH, HEIGHT], colours)
}

fn colour(file: &[u8], size: [usize; 2], colours: &Colours) -> Vec<Color32> {
    let inks = decode(file, size).expect("the program has only pictures that it can read");
    inks.into_iter().map(|ink| colours.dots[usize::from(ink)]).collect()
}

/// The number of the ink of every dot.
fn decode(file: &[u8], [width, height]: [usize; 2]) -> Result<Vec<u8>, png::DecodingError> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info()?;
    // Two dots share a byte.
    let mut pairs = vec![0; width.div_ceil(2) * height];
    reader.next_frame(&mut pairs)?;
    Ok(pairs.into_iter().flat_map(|pair| [pair >> 4, pair & 15]).collect())
}

/// The colour that stands out most from the calm part. Where both do, light letters look better.
fn title(pixels: &[Color32], colours: &Colours) -> Color32 {
    let back = average(pixels);
    let [dark, light] = [colours.dots[0], colours.dots[TONES - 1]];
    if contrast(light, back) * 1.3 > contrast(dark, back) { light } else { dark }
}

/// The average colour of the calm part.
fn average(pixels: &[Color32]) -> Color32 {
    let mut sum = [0_usize; 3];
    let (rows, columns) = (CALM.y_range(), CALM.x_range());
    for y in rows.min as usize..rows.max as usize {
        for x in columns.min as usize..columns.max as usize {
            let color = pixels[y * WIDTH + x];
            for (sum, part) in sum.iter_mut().zip([color.r(), color.g(), color.b()]) {
                *sum += usize::from(part);
            }
        }
    }
    let [red, green, blue] = sum.map(|sum| (sum / CALM.area() as usize) as u8);
    Color32::from_rgb(red, green, blue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_can_be_read_on_every_scene_in_all_colours() {
        for (index, scene) in SCENES.iter().enumerate() {
            for (inks, is_night) in Inks::ALL.iter().flat_map(|&inks| [(inks, false), (inks, true)])
            {
                let colours = inks.colours(is_night);
                let pixels = pixels(index, &colours);
                let contrast = contrast(title(&pixels, &colours), average(&pixels));
                // WCAG asks for 3 with letters as large as these.
                assert!(contrast >= 3.5, "{} {inks:?} {is_night}: {contrast}", scene.name);
            }
        }
    }

    #[test]
    fn small_and_wide_pictures_of_all_scenes_are_there() {
        for (file, size) in [(ALL_SMALL, SMALL), (ALL_STRIPS, STRIP)] {
            let whole = [size.x as usize, size.y as usize * 2 * SCENES.len()];
            let inks = decode(file, whole).unwrap();
            assert_eq!(inks.len(), whole[0] * whole[1]);
            // None of them was forgotten.
            for scene in inks.chunks((size.x * size.y) as usize) {
                assert!(scene.iter().any(|ink| *ink != scene[0]));
            }
        }
    }

    #[test]
    fn every_space_has_a_scene_of_its_own() {
        let mut scenery = Scenery::default();
        for look in [Look::default(), scenery.choose(&Look::default(), 10, false)] {
            let scenes = [0, 1, 2].map(|space| {
                scenery.space = space;
                scenery.scene(&look).unwrap()
            });
            assert!(scenes[0] != scenes[1] && scenes[1] != scenes[2] && scenes[0] != scenes[2]);
        }
        // What someone chooses is what they see, in every space.
        scenery.space = 3;
        let look = scenery.choose(&Look::default(), 1, false);
        assert_eq!(scenery.scene(&look), Some(1));
        let look = scenery.next(&look);
        assert_eq!(scenery.scene(&look), Some(2));
    }

    #[test]
    fn a_picture_leaves_no_gap_on_any_screen() {
        for scale in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for width in [180.0, 240.0, 360.0] {
                let area = Rect::from_min_size(pos2(5.0, 0.0), vec2(width, 96.0));
                assert!(cover(area, STRIP, scale).expand(0.01).contains_rect(area));
            }
        }
    }

    #[test]
    fn a_chosen_scene_stays() {
        let mut scenery = Scenery::default();
        let any = Look::default();
        let first = scenery.scene(&any).unwrap();
        // The next one is for now only.
        assert_eq!(scenery.next(&any), any);
        let second = (first + 1) % SCENES.len();
        assert_eq!(scenery.scene(&any), Some(second));
        assert_eq!(scenery.inks(&any), SCENES[second].inks);

        let look = scenery.choose(&any, 5, false);
        assert_eq!(look.picture, Picture::Always("koi".to_owned()));
        assert_eq!(Scenery::default().scene(&look), Some(5));
        let look = scenery.next(&look);
        assert_eq!(Scenery::default().scene(&look), Some(6));

        let unknown = Look { picture: Picture::Always("moon".to_owned()), ..Look::default() };
        assert!(scenery.scene(&unknown).is_some());
        let plain = Look { picture: Picture::Nothing, ..Look::default() };
        assert_eq!((scenery.scene(&plain), scenery.inks(&plain)), (None, Inks::Moss));
    }

    #[test]
    fn one_picture_turns_into_the_next_and_then_rests() {
        let mut scenery = Scenery::default();
        let ctx = Context::default();
        let mut show = |scene| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 400.0));
                scenery.show(ui.painter(), area, scene, Inks::Moss.colours(false));
            });
            // Nobody draws here, and egui wants to hear that this is on purpose.
            output.textures_delta.clear();
            scenery.shown.as_ref().unwrap().change.is_some()
        };
        assert!(!show(0));
        assert!(show(1));
        std::thread::sleep(CHANGE);
        assert!(!show(1));
        scenery.put_away();
        assert!(scenery.shown.is_none());
    }
}
