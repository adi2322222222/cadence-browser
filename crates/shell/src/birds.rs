//! The birds on the start page. `tools/birds` draws them, and this decides what they do.
//!
//! Like everything in the window, they only answer someone. They fly in when the start page opens,
//! look at what someone types, bow to the pointer, and sing or do a trick after a click. In between
//! they sit still and need nothing.

use egui::{
    Color32, ColorImage, Context, Id, Painter, Pos2, Rect, RectAlign, Response, Sense,
    TextureHandle, TextureOptions, Tooltip, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

use crate::dots;
use crate::memory::Flock;

/// The size of every picture in a file, and where the bird stands in it, in dots.
const SIZE: [usize; 2] = [120, 128];
const PLACE: Vec2 = vec2(60.0, 88.0);
const COLUMNS: usize = 8;
/// Where the pictures of each movement begin. This is the order in `tools/birds/src/poses.rs`.
const STANDS: usize = 0;
const WATCHES: usize = 1;
const TILTS: usize = 3;
const BOWS: usize = 4;
const SINGS: usize = 7;
const FLIES: usize = 10;
const LANDS: usize = 16;
const TRICK: usize = 22;
const COUNT: usize = 34;
/// How many pictures one beat of the wings has.
const BEAT: usize = 6;

/// How long each picture stays, in seconds.
const TICK: f64 = 1.0 / 30.0;
/// On a slow computer, a bird rather takes longer than that nobody sees it.
const LONGEST: f64 = 0.05;
/// How many pictures the way to the start page takes, and how many of them the bird lands in.
const ARRIVAL: usize = 32;
const LANDING: usize = 10;
/// The second bird comes a little later.
const LATER: usize = 6;
/// How high above its place a bird comes in, and how high it jumps, in dots.
const FALL: f32 = 40.0;
const JUMP: f32 = 30.0;
/// The beak while a bird sings, picture by picture, and how often it sings that.
const SONG: [usize; 14] = [7, 8, 9, 9, 8, 9, 9, 8, 9, 8, 7, 0, 0, 0];
const VERSES: usize = 3;
/// How many pictures a note is there for.
const NOTE: usize = 18;
/// Before a jump, a bird crouches this long.
const CROUCH: usize = 5;
/// How many times each picture of the trick is shown.
const SLOW: usize = 2;

/// The part of the left bird at rest that answers the pointer, seen from where it stands, in units.
const BODY: Rect = Rect::from_min_max(pos2(-74.0, -98.0), pos2(46.0, 4.0));
/// The names of the bluebird and the blue tit.
pub const NAMES: [&str; 2] = ["Rusty", "Dot"];
const KINDS: [&str; 2] = ["bluebird", "blue tit"];
/// How far from the end of the address a bird stands.
pub const EDGE: f32 = 16.0;
/// How much room it needs between the end of the address and the name, above the address, and to
/// each side.
pub const REACH: f32 = 76.0;
pub const HEIGHT: f32 = 90.0;
pub const HALF: f32 = 70.0;

/// Where the birds are, and what is going on there.
pub struct Stage<'a> {
    pub painter: &'a Painter,
    /// Where the left one and the right one stand.
    pub places: [Pos2; 2],
    pub flock: Flock,
    /// How many letters someone typed.
    pub letters: usize,
    /// The colour of the notes they sing.
    pub ink: Color32,
    /// Whether nothing may move.
    pub is_still: bool,
}

/// Both birds. While the start page isn't shown, there are none.
#[derive(Default)]
pub struct Birds {
    birds: [Option<Bird>; 2],
    /// When they were drawn the last time, and how much of a picture's time is left over since.
    last: Option<f64>,
    rest: f64,
    letters: usize,
}

struct Bird {
    pictures: Pictures,
    /// The picture that the graphics card has.
    texture: Option<(usize, TextureHandle)>,
    act: Act,
    /// How many pictures of the act were there already.
    tick: usize,
    pose: Pose,
    /// How far it is in the pose, up to [`Pose::most`].
    level: usize,
    /// How often someone clicked it.
    clicks: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// It sits, in one of the poses.
    Rests,
    Arrives,
    Sings,
    /// The bluebird turns around in the air, and the blue tit turns over.
    Jumps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pose {
    Stands,
    /// It looks down at what someone types.
    Watches,
    Bows,
}

impl Pose {
    /// How many pictures it takes to get there.
    fn most(self) -> usize {
        match self {
            Self::Stands => 0,
            Self::Watches => 2,
            Self::Bows => 3,
        }
    }
}

impl Birds {
    /// Frees the memory. They come back when they are shown again.
    pub fn put_away(&mut self) {
        *self = Self::default();
    }

    /// Shows the birds that someone wants to have. Returns whether someone clicked on one.
    pub fn show(&mut self, ui: &Ui, stage: &Stage) -> bool {
        let now = ui.input(|input| input.time);
        self.rest += self.last.replace(now).map_or(0.0, |last| (now - last).clamp(0.0, LONGEST));
        let ticks = (self.rest / TICK) as usize;
        self.rest -= ticks as f64 * TICK;
        let old = std::mem::replace(&mut self.letters, stage.letters);
        let (mut is_moving, mut is_clicked) = (false, false);
        for (number, bird) in self.birds.iter_mut().enumerate() {
            if !stage.flock.has(number) {
                *bird = None;
                continue;
            }
            let wait = if stage.flock == Flock::Both { number * LATER } else { 0 };
            let bird = bird.get_or_insert_with(|| Bird::new(number, wait, stage.is_still));
            let response = bird.show(ui, stage, number, ticks);
            is_moving |= bird.is_moving(stage, &response);
            is_clicked |= response.clicked();
        }
        // Once more after each letter, because the birds look at it one drawing later.
        if is_moving || old != stage.letters {
            let next = std::time::Duration::from_secs_f64((TICK - self.rest).max(0.001));
            ui.ctx().request_repaint_after(next);
        }
        is_clicked
    }
}

impl Bird {
    fn new(number: usize, wait: usize, is_still: bool) -> Self {
        Self {
            pictures: Pictures::load(number),
            texture: None,
            act: if is_still { Act::Rests } else { Act::Arrives },
            // It begins only when the time to wait is over.
            tick: 0_usize.wrapping_sub(wait),
            pose: Pose::Stands,
            level: 0,
            clicks: 0,
        }
    }

    fn show(&mut self, ui: &Ui, stage: &Stage, number: usize, ticks: usize) -> Response {
        let place = stage.places[number];
        let (name, kind) = (NAMES[number], KINDS[number]);
        // It isn't one of the stops of the Tab key, because nobody needs it.
        let response = ui.interact(body(place, number), Id::new(name), Sense::CLICK);
        let about = format!("{name} the {kind}");
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, &about));
        // Above the bird, because the address is below it.
        let mut tip = Tooltip::for_enabled(&response);
        tip.popup = tip.popup.align(RectAlign::TOP);
        tip.show(|ui| ui.label(&about));
        let wish = wish(stage, &response);
        if stage.is_still {
            (self.act, self.pose, self.level) = (Act::Rests, wish, wish.most());
        }
        for _ in 0..ticks {
            self.go_on(wish);
        }
        if response.clicked() && self.act == Act::Rests && !stage.is_still {
            self.act = if self.clicks.is_multiple_of(2) { Act::Sings } else { Act::Jumps };
            self.clicks += 1;
            self.tick = 0;
        }
        // With each letter, the two take turns.
        let is_turn = stage.letters.is_multiple_of(2) == (number == 0);
        let picture = if stage.is_still && response.is_pointer_button_down_on() {
            Some((SINGS + 2, Vec2::ZERO))
        } else {
            let way = self.way(stage.painter, place, number);
            self.picture(way, is_turn)
        };
        if let Some((picture, off)) = picture {
            self.paint(stage.painter, place, picture, off);
        }
        if self.act == Act::Sings {
            self.notes(stage, place, number);
        }
        response
    }

    fn is_moving(&self, stage: &Stage, response: &Response) -> bool {
        let wish = wish(stage, response);
        self.act != Act::Rests || self.pose != wish || self.level != wish.most()
    }

    /// Goes on to the next picture.
    fn go_on(&mut self, wish: Pose) {
        if self.act != Act::Rests {
            self.tick = self.tick.wrapping_add(1);
            let (last, pose) = match self.act {
                Act::Sings => (SONG.len() * VERSES, Pose::Stands),
                Act::Jumps => (CROUCH + (COUNT - TRICK) * SLOW, Pose::Bows),
                _ => (ARRIVAL, Pose::Bows),
            };
            if self.tick == last {
                // After it landed, it gets up.
                (self.act, self.pose, self.level) = (Act::Rests, pose, pose.most());
            }
        } else if self.pose == wish {
            self.level = (self.level + 1).min(wish.most());
        } else if self.level > 0 {
            self.level -= 1;
        } else {
            self.pose = wish;
        }
    }

    /// How far it is from its place to the edge of the window that it comes from, in dots.
    fn way(&self, painter: &Painter, place: Pos2, number: usize) -> f32 {
        let area = painter.clip_rect();
        let far = if number == 0 { area.left() - place.x } else { area.right() - place.x };
        let dot = dots::dot(painter.pixels_per_point()) / painter.pixels_per_point();
        far / dot + far.signum() * PLACE.x
    }

    /// The picture that it shows now, and how far that is from its place, in dots. Nothing if it
    /// isn't there yet.
    fn picture(&self, way: f32, is_turn: bool) -> Option<(usize, Vec2)> {
        let tick = self.tick;
        Some(match self.act {
            Act::Rests => {
                let picture = match (self.pose, self.level) {
                    (Pose::Stands, _) | (_, 0) => STANDS,
                    (Pose::Watches, 1) => WATCHES,
                    (Pose::Watches, _) => {
                        if is_turn {
                            TILTS
                        } else {
                            WATCHES + 1
                        }
                    }
                    (Pose::Bows, level) => BOWS + level - 1,
                };
                (picture, Vec2::ZERO)
            }
            Act::Arrives if tick >= ARRIVAL => return None,
            Act::Arrives => {
                let left = 1.0 - tick as f32 / ARRIVAL as f32;
                let first = if tick + LANDING >= ARRIVAL { LANDS } else { FLIES };
                // It is a little higher after each beat.
                let beat = (tick % BEAT) as f32 / BEAT as f32;
                let up = FALL * left.powf(1.4) + 2.0 * (beat * std::f32::consts::TAU).sin() * left;
                (first + tick % BEAT, vec2(way * left.powf(1.5), -up))
            }
            Act::Sings => (SONG[tick % SONG.len()], Vec2::ZERO),
            Act::Jumps if tick < CROUCH => (BOWS + tick.min(2), Vec2::ZERO),
            Act::Jumps => {
                let gone = tick - CROUCH;
                let part = gone as f32 / ((COUNT - TRICK) * SLOW) as f32;
                (TRICK + gone / SLOW, vec2(0.0, -JUMP * 4.0 * part * (1.0 - part)))
            }
        })
    }

    fn paint(&mut self, painter: &Painter, place: Pos2, picture: usize, off: Vec2) {
        let scale = painter.pixels_per_point();
        let dot = dots::dot(scale);
        let picture = picture.min(self.pictures.all.len() - 1);
        let texture = match &mut self.texture {
            Some((old, texture)) => {
                if std::mem::replace(old, picture) != picture {
                    texture.set(self.pictures.image(picture), TextureOptions::NEAREST);
                }
                texture
            }
            None => {
                let texture = load(painter.ctx(), self.pictures.image(picture));
                &mut self.texture.insert((picture, texture)).1
            }
        };
        // Every dot is on the pixels of the screen.
        let Picture { corner, size, .. } = &self.pictures.all[picture];
        let to = |[x, y]: [usize; 2]| vec2(x as f32, y as f32);
        let corner = (place.to_vec2() * scale).round() + (off.round() - PLACE + to(*corner)) * dot;
        let area = Rect::from_min_size(corner.to_pos2() / scale, to(*size) * dot / scale);
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.image(texture.id(), area, whole, Color32::WHITE);
    }

    /// The notes that come out of its beak. They rise and sway.
    fn notes(&self, stage: &Stage, place: Pos2, number: usize) {
        let side = if number == 0 { 1.0 } else { -1.0 };
        for verse in 0..VERSES {
            let born = verse * SONG.len() + 2;
            let Some(age) = self.tick.checked_sub(born).filter(|age| *age < NOTE) else { continue };
            let age = age as f32;
            let sway = [0.0, 1.0, 2.0, 1.0][(age / 3.0) as usize % 4];
            let x = side * (30.0 + verse as f32 * 3.0 + sway);
            let at = place + vec2(x, -44.0 - age * 0.8).round() * 2.0;
            dots::draw(stage.painter, at, stage.ink, dots::NOTE);
        }
    }
}

/// How it sits because of what someone does.
fn wish(stage: &Stage, response: &Response) -> Pose {
    if response.hovered() {
        Pose::Bows
    } else if stage.letters > 0 {
        Pose::Watches
    } else {
        Pose::Stands
    }
}

/// The part of a bird that answers the pointer. The two look at each other.
fn body(place: Pos2, number: usize) -> Rect {
    let (left, right) =
        if number == 0 { (BODY.left(), BODY.right()) } else { (-BODY.right(), -BODY.left()) };
    BODY.with_min_x(left).with_max_x(right).translate(place.to_vec2())
}

fn load(ctx: &Context, image: ColorImage) -> TextureHandle {
    ctx.load_texture("bird", image, TextureOptions::NEAREST)
}

/// All pictures of one bird.
struct Pictures {
    /// Birds have colours of their own, whatever the window has.
    inks: Vec<Color32>,
    all: Vec<Picture>,
}

/// One of them, without the empty dots around it.
struct Picture {
    corner: [usize; 2],
    size: [usize; 2],
    dots: Vec<u8>,
}

const FILES: [&[u8]; 2] = [
    include_bytes!("../pictures/birds/bluebird.png"),
    include_bytes!("../pictures/birds/blue-tit.png"),
];

impl Pictures {
    fn load(number: usize) -> Self {
        Self::decode(FILES[number]).expect("the program has only pictures that it can read")
    }

    fn decode(file: &[u8]) -> Result<Self, png::DecodingError> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info()?;
        let mut dots = vec![0; SIZE[0] * COLUMNS * SIZE[1] * COUNT.div_ceil(COLUMNS)];
        reader.next_frame(&mut dots)?;
        let palette = reader.info().palette.as_deref().unwrap_or_default();
        let ink = |[red, green, blue]: &[u8; 3]| Color32::from_rgb(*red, *green, *blue);
        let mut inks: Vec<_> = palette.as_chunks().0.iter().map(ink).collect();
        // The first one is where there is no bird.
        if let Some(nothing) = inks.first_mut() {
            *nothing = Color32::TRANSPARENT;
        }
        let all = (0..COUNT).map(|number| Picture::cut(&dots, number)).collect();
        Ok(Self { inks, all })
    }

    fn image(&self, number: usize) -> ColorImage {
        let Picture { size, dots, .. } = &self.all[number];
        let dots = dots.iter().map(|ink| self.inks[usize::from(*ink)]).collect();
        ColorImage::new(*size, dots)
    }
}

impl Picture {
    /// Takes one picture out of the file with all of them.
    fn cut(all: &[u8], number: usize) -> Self {
        let [width, height] = SIZE;
        let first = [number % COLUMNS * width, number / COLUMNS * height];
        let row = |y: usize| &all[(first[1] + y) * width * COLUMNS + first[0]..][..width];
        let is_used = |ink: &u8| *ink > 0;
        let rows = (0..height).filter(|y| row(*y).iter().any(is_used));
        let (top, bottom) = (rows.clone().min().unwrap_or(0), rows.max().unwrap_or(0));
        let left = (top..=bottom).filter_map(|y| row(y).iter().position(is_used)).min();
        let right = (top..=bottom).filter_map(|y| row(y).iter().rposition(is_used)).max();
        let (left, right) = (left.unwrap_or(0), right.unwrap_or(0));
        let dots = (top..=bottom).flat_map(|y| &row(y)[left..=right]).copied().collect();
        Self { corner: [left, top], size: [right + 1 - left, bottom + 1 - top], dots }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, RawInput, ViewportId};

    use super::*;

    const WINDOW: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1000.0, 700.0));
    const PLACES: [Pos2; 2] = [pos2(300.0, 200.0), pos2(700.0, 200.0)];

    struct Window {
        ctx: Context,
        birds: Birds,
        time: f64,
        flock: Flock,
        letters: usize,
        is_still: bool,
    }

    impl Window {
        fn new(is_still: bool) -> Self {
            let (ctx, birds) = (Context::default(), Birds::default());
            Self { ctx, birds, time: 0.0, flock: Flock::Both, letters: 0, is_still }
        }

        /// Draws once, and returns whether the birds want to be drawn again.
        fn draw(&mut self, events: Vec<Event>) -> bool {
            self.time += 1.0 / 60.0;
            let time = Some(self.time);
            let input = RawInput { screen_rect: Some(WINDOW), time, events, ..Default::default() };
            let mut output = self.ctx.run_ui(input, |ui| {
                let stage = Stage {
                    painter: ui.painter(),
                    places: PLACES,
                    flock: self.flock,
                    letters: self.letters,
                    ink: Color32::BLACK,
                    is_still: self.is_still,
                };
                self.birds.show(ui, &stage);
            });
            output.textures_delta.clear();
            output.viewport_output[&ViewportId::ROOT].repaint_delay < std::time::Duration::MAX
        }

        /// Draws until nothing moves, and returns how many seconds that took.
        fn wait(&mut self) -> f64 {
            let start = self.time;
            while self.draw(vec![]) {
                assert!(self.time < start + 10.0, "they never sit still");
            }
            self.time - start
        }

        fn click(&mut self, pos: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.draw(vec![Event::PointerMoved(pos)]);
            self.draw(vec![button(true)]);
            self.draw(vec![button(false)]);
        }

        /// What each bird does, and which picture it shows.
        fn now(&self) -> [Option<(Act, usize)>; 2] {
            self.birds.birds.each_ref().map(|bird| {
                let bird = bird.as_ref()?;
                Some((bird.act, bird.texture.as_ref()?.0))
            })
        }
    }

    #[test]
    fn they_land_and_sit_still() {
        let mut window = Window::new(false);
        assert!(window.draw(vec![]));
        assert_eq!(window.now().map(|bird| bird.map(|bird| bird.0)), [Some(Act::Arrives), None]);
        let took = window.wait();
        assert!((0.8..2.0).contains(&took), "{took}");
        assert_eq!(window.now(), [Some((Act::Rests, STANDS)); 2]);
        // Nobody has to draw them again until someone does something.
        assert!(!window.draw(vec![]));

        window.letters = 1;
        window.wait();
        assert_eq!(window.now(), [Some((Act::Rests, WATCHES + 1)), Some((Act::Rests, TILTS))]);
        window.letters = 2;
        window.wait();
        assert_eq!(window.now(), [Some((Act::Rests, TILTS)), Some((Act::Rests, WATCHES + 1))]);
        window.letters = 0;
        window.flock = Flock::BlueTit;
        window.wait();
        assert_eq!(window.now(), [None, Some((Act::Rests, STANDS))]);
    }

    #[test]
    fn they_sing_and_jump_for_whoever_clicks() {
        let mut window = Window::new(false);
        window.wait();
        for (number, place) in PLACES.into_iter().enumerate() {
            let act = |window: &Window| window.now()[number].map(|bird| bird.0);
            let body = place - vec2(0.0, 50.0);
            for wanted in [Act::Sings, Act::Jumps, Act::Sings] {
                window.click(body);
                assert_eq!(act(&window), Some(wanted));
                // Another click changes nothing while it is busy.
                window.click(body);
                assert_eq!(act(&window), Some(wanted));
                window.wait();
                assert_eq!(window.now()[number], Some((Act::Rests, BOWS + 2)));
            }
            window.draw(vec![Event::PointerGone]);
            window.wait();
            assert_eq!(window.now()[number], Some((Act::Rests, STANDS)));
        }
    }

    #[test]
    fn nothing_moves_if_nobody_wants_that() {
        let mut window = Window::new(true);
        window.draw(vec![]);
        assert_eq!(window.now(), [Some((Act::Rests, STANDS)); 2]);
        window.letters = 1;
        window.draw(vec![]);
        assert_eq!(window.now(), [Some((Act::Rests, WATCHES + 1)), Some((Act::Rests, TILTS))]);
        assert!(window.wait() < 0.1);
        window.click(PLACES[0] - vec2(0.0, 50.0));
        window.wait();
        assert_eq!(window.now()[0], Some((Act::Rests, BOWS + 2)));
    }

    #[test]
    fn the_files_have_every_picture() {
        for number in 0..2 {
            let pictures = Pictures::load(number);
            assert_eq!(pictures.all.len(), COUNT);
            for (picture, Picture { corner, size, dots }) in pictures.all.iter().enumerate() {
                assert_eq!(dots.len(), size[0] * size[1]);
                assert!(size[0] > 40 && size[1] > 40, "picture {picture} is nearly empty");
                assert!(dots.iter().all(|ink| usize::from(*ink) < pictures.inks.len()));
                if picture < FLIES {
                    // It stands on its place, and no higher or lower.
                    let feet = (corner[1] + size[1]) as f32 - PLACE.y;
                    assert!((0.0..=5.0).contains(&feet), "picture {picture}: {feet}");
                }
            }
            // The part that answers the pointer is where the bird is.
            let Picture { corner, size, .. } = &pictures.all[STANDS];
            let corner = vec2(corner[0] as f32, corner[1] as f32) - PLACE;
            let size = vec2(size[0] as f32, size[1] as f32);
            let bird = Rect::from_min_size((corner * 2.0).to_pos2(), size * 2.0);
            let covers = bird.intersect(body(Pos2::ZERO, number)).area() / bird.area();
            assert!(covers > 0.85, "{bird:?}");
            // It leaves the name alone.
            let reach = if number == 0 { bird.right() } else { -bird.left() };
            assert!(reach + EDGE < REACH, "{reach}");
        }
    }
}
