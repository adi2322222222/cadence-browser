//! What moves in the window, and when. `docs/DESIGN.md` has the rules for it.
//!
//! There is only one movement: the old picture of a part of the window turns into the new one, dot
//! by dot, beginning where the person is. None of the parts knows about it. After every drawing,
//! this looks at what the pointer and the keyboard did, and which menus came or went. So everything
//! that answers someone moves, and so does everything that is added later.

use std::time::{Duration, Instant};

use egui::{Context, Event, Id, Key, Plugin, PointerButton, Pos2, Rect, Ui};

use crate::inks::Colours;
use crate::look;
use crate::memory::Look;

/// How long the dots take. Nobody should have to wait for them.
const LETTER: Duration = Duration::from_millis(90);
const TOUCH: Duration = Duration::from_millis(130);
/// A press has to be seen even if someone lets go at once, and right below the pointer.
const PRESS: Duration = Duration::from_millis(340);
const LAYER: Duration = Duration::from_millis(170);
const WINDOW: Duration = Duration::from_millis(200);
const PAGE: Duration = Duration::from_millis(280);
const COLOURS: Duration = Duration::from_millis(360);
/// More pictures than this nobody can see.
const STEP: Duration = Duration::from_micros(16_600);
/// On a slow computer, a movement rather takes longer than that nobody sees it.
const LARGEST_STEP: Duration = Duration::from_millis(50);
/// Something that can be clicked and is larger than this doesn't change under the pointer.
const LARGEST: f32 = 60_000.0;

/// How much of the window may move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Amount {
    Nothing,
    /// What someone presses, points at, types or opens, but never the whole window.
    Small,
    #[default]
    Everything,
}

/// One part of the window that turns over, at this moment.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub area: Rect,
    /// A part of the area that stays out of it, which is the page.
    pub spared: Option<Rect>,
    /// Where it begins.
    pub start: Pos2,
    /// How far it is, from 0 to 1.
    pub part: f32,
    /// Whether a wave of ink goes ahead of what is new.
    pub is_wave: bool,
}

impl Step {
    /// Everything that it can draw on.
    pub fn parts(&self) -> [Rect; 4] {
        around(self.area, self.spared)
    }
}

/// What is left of an area above, below, left and right of the part that stays out of it.
fn around(area: Rect, spared: Option<Rect>) -> [Rect; 4] {
    let Some(spared) = spared.map(|spared| spared.intersect(area)).filter(Rect::is_positive) else {
        return [area, Rect::NOTHING, Rect::NOTHING, Rect::NOTHING];
    };
    let middle = area.with_min_y(spared.top()).with_max_y(spared.bottom());
    [
        area.with_max_y(spared.top()),
        area.with_min_y(spared.bottom()),
        middle.with_max_x(spared.left()),
        middle.with_min_x(spared.right()),
    ]
}

#[derive(Debug)]
struct Move {
    area: Rect,
    spared: Option<Rect>,
    start: Pos2,
    takes: Duration,
    is_wave: bool,
    /// How long it moves already.
    gone: Duration,
    /// When its last step was. It begins with the first picture that shows it.
    last: Option<Instant>,
}

/// Something in the window that is there only because of what someone does.
#[derive(Clone, Copy, PartialEq)]
struct Thing {
    id: Id,
    what: What,
    area: Rect,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    UnderPointer,
    Pressed,
    HasKeyboard,
    /// A menu, or anything else that lies over the window.
    Layer,
    /// See [`mark`].
    Marked(u64),
}

/// What someone did since the window was drawn the last time.
#[derive(Clone, Default)]
struct Acts {
    /// Whether they clicked or used the keyboard, so that anything can be different. The second one
    /// counts if they are in a field, where most keys only write.
    acted: [bool; 2],
    /// What they pressed, and whether that was with the keyboard.
    pressed: Option<(Rect, bool)>,
}

/// Notes what someone does. egui sometimes lays everything out twice, and knows nothing of a click
/// any more the second time.
pub struct Witness;

impl Plugin for Witness {
    fn debug_name(&self) -> &'static str {
        "witness"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let acted = [false, true].map(|is_in_field| acted(ctx, is_in_field));
        let pressed = pressed(ctx);
        if acted == [false; 2] && pressed.is_none() {
            return;
        }
        ctx.data_mut(|data| {
            let acts = data.get_temp_mut_or_default::<Acts>(Id::NULL);
            acts.acted = [acts.acted[0] | acted[0], acts.acted[1] | acted[1]];
            acts.pressed = pressed.or(acts.pressed);
        });
    }
}

#[derive(Default)]
pub struct Motion {
    moves: Vec<Move>,
    things: Vec<Thing>,
    /// Where the next letter goes in the field that someone types in.
    caret: Option<Rect>,
    colours: Option<Colours>,
    /// Whether the last thing that someone used was the keyboard.
    pub is_typing: bool,
    amount: Amount,
}

/// Says that something is drawn at `area` that no widget stands for. `state` is another number
/// whenever it looks different.
pub fn mark(ctx: &Context, id: Id, area: Rect, state: u64) {
    ctx.data_mut(|data| {
        let marks = data.get_temp_mut_or_default::<Vec<Thing>>(Id::NULL);
        // egui sometimes draws everything twice.
        marks.retain(|thing| thing.id != id);
        marks.push(Thing { id, what: What::Marked(state), area });
    });
}

/// Lets a wave go over `area`, for something that someone looked for.
pub fn point_out(ctx: &Context, area: Rect) {
    ctx.data_mut(|data| data.insert_temp(Id::NULL, PointedOut(Some(area))));
}

#[derive(Clone, Default)]
struct PointedOut(Option<Rect>);

impl Motion {
    pub fn set_amount(&mut self, amount: Amount) {
        if std::mem::replace(&mut self.amount, amount) != amount {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        self.moves.clear();
    }

    pub fn is_moving(&self) -> bool {
        !self.moves.is_empty()
    }

    /// Every part of the window that something moves in.
    pub fn parts(&self) -> impl Iterator<Item = Rect> {
        self.moves.iter().flat_map(|part| around(part.area, part.spared))
    }

    /// When the next picture is due.
    pub fn next(&self, last: Instant) -> Option<Instant> {
        self.is_moving().then(|| last + STEP)
    }

    /// Lets the whole window turn over. Without `page`, the page does too. Returns whether it moves.
    pub fn turn_window(&mut self, ctx: &Context, page: Option<Rect>) -> bool {
        let takes = if page.is_some() { WINDOW } else { PAGE };
        self.turn(ctx, takes, page)
    }

    fn turn(&mut self, ctx: &Context, takes: Duration, spared: Option<Rect>) -> bool {
        if self.amount != Amount::Everything {
            return false;
        }
        let area = ctx.content_rect();
        // One is enough, however many things a click does.
        let covers = |spared: Option<Rect>, other| spared.is_none() || spared == other;
        let mut waiting = self.moves.iter().filter(|old| old.last.is_none() && old.area == area);
        if waiting.any(|old| old.takes >= takes && covers(old.spared, spared)) {
            return true;
        }
        self.moves.retain(|old| {
            let is_other = old.last.is_some() || old.area != area || old.takes > takes;
            is_other || !covers(spared, old.spared)
        });
        self.add(ctx, area, takes, spared)
    }

    /// Lets a wave of ink go over what someone pressed, and what is new comes behind it.
    fn wave(&mut self, ctx: &Context, area: Rect) -> bool {
        // Both would show the old picture, and that has to be one of them.
        self.moves.retain(|old| !area.expand(6.0).contains_rect(old.area));
        let is_new = self.add(ctx, area, PRESS, None);
        if let Some(new) = self.moves.last_mut().filter(|_| is_new) {
            new.is_wave = true;
        }
        is_new
    }

    fn add(&mut self, ctx: &Context, area: Rect, takes: Duration, spared: Option<Rect>) -> bool {
        if self.amount == Amount::Nothing || !area.is_positive() {
            return false;
        }
        let pointer = ctx.pointer_latest_pos().filter(|_| !self.is_typing);
        // What is far away from the pointer begins on its nearest side.
        let start = pointer.map_or(area.center(), |pointer| pointer.clamp(area.min, area.max));
        let (gone, last, is_wave) = (Duration::ZERO, None, false);
        self.moves.push(Move { area, spared, start, takes, is_wave, gone, last });
        true
    }

    /// Finds out what changed since the last drawing. `caret` is where the next letter goes, and
    /// `page` is where the page is, which isn't ours. Returns whether something begins to move.
    pub fn watch(&mut self, ctx: &Context, caret: Option<Rect>, page: Option<Rect>) -> bool {
        let things = things(ctx);
        let (acts, pointed_out) = ctx.data_mut(|data| {
            (data.remove_temp::<Acts>(Id::NULL), data.remove_temp::<PointedOut>(Id::NULL))
        });
        let acts = acts.unwrap_or_default();
        let before = std::mem::replace(&mut self.things, things.clone());
        let old_caret = std::mem::replace(&mut self.caret, caret);
        let colours = self.colours.replace(look::colours());
        if self.amount == Amount::Nothing {
            return false;
        }
        // What follows the hand has to do so at once.
        let is_dragging =
            ctx.dragged_id().is_some_and(|_| ctx.input(|i| i.pointer.is_decidedly_dragging()));
        if is_dragging || ctx.input(|input| input.smooth_scroll_delta() != egui::Vec2::ZERO) {
            self.stop();
            return false;
        }

        let mut moves = false;
        if colours.is_some_and(|colours| colours != look::colours()) {
            moves |= self.turn(ctx, COLOURS, page);
        } else if acts.acted[usize::from(old_caret.is_some())] {
            moves |= self.turn(ctx, WINDOW, page);
        }
        if let (Some(old), Some(new)) = (old_caret, caret)
            && old != new
            && (old.center().y - new.center().y).abs() < 1.0
        {
            moves |= self.add(ctx, old.union(new).expand(2.0), LETTER, None);
        }
        let is_same = |one: &Thing, other: &Thing| one.id == other.id && one.what == other.what;
        for thing in &things {
            match before.iter().find(|old| is_same(old, thing)) {
                None => moves |= self.add_thing(ctx, thing.what, thing.area),
                // The field that someone types in grows with every letter.
                Some(old)
                    if thing.what == What::Layer
                        && (old.area.size() - thing.area.size()).length() > 1.0
                        && !caret.is_some_and(|caret| thing.area.contains(caret.center())) =>
                {
                    moves |= self.add_thing(ctx, thing.what, thing.area.union(old.area));
                }
                Some(_) => {}
            }
        }
        for old in before.iter().filter(|old| !things.iter().any(|new| is_same(old, new))) {
            moves |= self.add_thing(ctx, old.what, old.area);
        }
        // These come last, because they lie over everything else that moves.
        let is_field = |area: Rect, by_key: bool| {
            caret.or(old_caret).is_some_and(|caret| by_key || area.contains(caret.center()))
        };
        if let Some((area, _)) = acts.pressed.filter(|&(area, by_key)| !is_field(area, by_key)) {
            moves |= self.wave(ctx, area);
        }
        if let Some(PointedOut(Some(area))) = pointed_out {
            moves |= self.wave(ctx, area);
        }
        moves
    }

    fn add_thing(&mut self, ctx: &Context, what: What, area: Rect) -> bool {
        // Lines go around some things.
        let (takes, line) = match what {
            What::UnderPointer | What::Pressed => (TOUCH, 4.0),
            What::HasKeyboard => (TOUCH, 6.0),
            What::Layer => (LAYER, 2.0),
            What::Marked(_) => (TOUCH, 0.0),
        };
        self.add(ctx, area.expand(line), takes, None)
    }

    /// Everything that moves at this moment. What arrived is taken out. What is new waits until
    /// `begins` is true.
    pub fn steps(&mut self, now: Instant, begins: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        self.moves.retain_mut(|Move { area, spared, start, takes, is_wave, gone, last }| {
            if last.is_none() && !begins {
                return true;
            }
            let step = now.saturating_duration_since(last.replace(now).unwrap_or(now));
            *gone += step.min(LARGEST_STEP);
            let part = gone.as_secs_f32() / takes.as_secs_f32();
            if part >= 1.0 {
                return false;
            }
            // Fast at first, so that the answer is there at once. A wave has the same speed all the
            // way, or nobody would see it begin.
            let part = if *is_wave { part } else { 1.0 - (1.0 - part).powi(2) };
            let is_wave = *is_wave;
            steps.push(Step { area: *area, spared: *spared, start: *start, part, is_wave });
            true
        });
        steps.sort_by_key(|step| step.is_wave);
        steps
    }
}

/// Whether someone clicked or used the keyboard, so that anything in the window can be different.
fn acted(ctx: &Context, is_in_field: bool) -> bool {
    ctx.input(|input| {
        input.pointer.any_released()
            || input.events.iter().any(|event| match event {
                // These only move the place for the next letter.
                Event::Key { key: Key::Backspace | Key::Delete, .. } if is_in_field => false,
                Event::Key {
                    key: Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End, ..
                } if is_in_field => false,
                Event::Key { key, pressed: true, modifiers, .. } => {
                    let is_letter = is_in_field && !modifiers.command && !modifiers.alt;
                    let does_something = matches!(
                        key,
                        Key::Enter | Key::Escape | Key::Tab | Key::ArrowUp | Key::ArrowDown
                    );
                    does_something || !is_letter
                }
                Event::Cut | Event::Paste(_) => true,
                _ => false,
            })
    })
}

/// What someone pressed just now, and whether that was with the keyboard. Text that can only be
/// selected doesn't count, and neither do bars that scroll.
fn pressed(ctx: &Context) -> Option<(Rect, bool)> {
    let clicked = ctx.input(|input| input.pointer.button_clicked(PointerButton::Primary));
    let clicked = ctx.interaction_snapshot(|now| now.clicked).filter(|_| clicked);
    let by_key = ctx.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Space));
    let focused = || ctx.memory(|memory| memory.focused()).filter(|_| by_key);
    let id = clicked.or_else(focused)?;
    let widget = ctx.read_response(id)?;
    let area = widget.interact_rect;
    let sense = widget.sense;
    let is_button = sense.senses_click() && sense.is_focusable() && widget.enabled();
    (is_button && area.area() < LARGEST).then_some((area, clicked.is_none()))
}

/// Everything that is in the window now because of what someone does.
fn things(ctx: &Context) -> Vec<Thing> {
    let window = ctx.content_rect();
    let mut things = Vec::new();
    let mut add = |id, what, area: Rect| {
        let area = area.intersect(window);
        if area.is_positive() {
            things.push(Thing { id, what, area });
        }
    };
    let mut touched: Vec<_> = ctx.interaction_snapshot(|now| now.hovered.iter().copied().collect());
    let focused = ctx.memory(|memory| memory.focused());
    if let Some(focused) = focused.filter(|id| !touched.contains(id)) {
        touched.push(focused);
    }
    let pressed = ctx.input(|input| input.pointer.primary_down());
    for id in touched {
        let Some(widget) = ctx.read_response(id) else { continue };
        let area = widget.interact_rect;
        if widget.sense.interactive() && widget.enabled() && area.area() < LARGEST {
            if widget.hovered() {
                add(id, What::UnderPointer, area);
            }
            if pressed && widget.is_pointer_button_down_on() {
                add(id, What::Pressed, area);
            }
            if focused == Some(id) {
                add(id, What::HasKeyboard, area);
            }
        }
    }
    // If someone clicked on something else, egui takes the keyboard from whatever we look at.
    if let Some(focused) = focused {
        ctx.memory_mut(|memory| {
            if !memory.has_focus(focused) {
                memory.request_focus(focused);
            }
        });
    }
    ctx.memory(|memory| {
        for layer in memory.areas().visible_layer_ids() {
            if let Some(area) = memory.area_rect(layer.id) {
                add(layer.id, What::Layer, area);
            }
        }
    });
    let marks: Vec<Thing> = ctx.data_mut(|data| data.remove_temp(Id::NULL)).unwrap_or_default();
    for Thing { id, what, area } in marks {
        add(id, what, area);
    }
    things
}

/// How much may move, as the person wants it here and in Windows. There, it is about large things
/// that move, so it doesn't count for the dots of a button. Many people also never chose it: some
/// computers and programs for tidying up turn it off to be faster.
pub fn amount(look: &Look) -> Amount {
    if look.is_still {
        Amount::Nothing
    } else if is_unwanted() && !look.moves_anyway {
        Amount::Small
    } else {
        Amount::Everything
    }
}

/// Whether the person told Windows that they don't want programs to move things.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows has no other way to ask")]
pub fn is_unwanted() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut moves: i32 = 1;
    // SAFETY: for this question, Windows writes one BOOL to the address, and there is room for it.
    let answered =
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut moves).cast(), 0) };
    answered != 0 && moves == 0
}

#[cfg(not(windows))]
pub fn is_unwanted() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use egui::{Modifiers, PointerButton, RawInput, Sense, pos2, vec2};

    use super::*;

    const BUTTON: Pos2 = pos2(60.0, 40.0);
    const NOWHERE: Pos2 = pos2(500.0, 400.0);

    /// A window with a button that opens a menu, and with a field.
    struct Window {
        ctx: Context,
        motion: Motion,
        has_menu: bool,
        text: String,
        time: Instant,
    }

    impl Window {
        fn new() -> Self {
            let ctx = Context::default();
            look::apply(&ctx);
            let (motion, time) = (Motion::default(), Instant::now());
            let mut window = Self { ctx, motion, has_menu: false, text: String::new(), time };
            window.draw(vec![Event::PointerMoved(NOWHERE)]);
            window.draw(vec![]);
            window.rest();
            window
        }

        /// Draws once, and returns what began to move.
        fn draw(&mut self, events: Vec<Event>) -> Vec<Step> {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
            let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let Self { has_menu, text, .. } = self;
            let mut output = self.ctx.run_ui(input, |ui| {
                let place = Rect::from_min_size(pos2(20.0, 20.0), vec2(100.0, 40.0));
                *has_menu ^= ui.interact(place, Id::new("button"), Sense::click()).clicked();
                if *has_menu {
                    let menu = egui::Area::new(Id::new("menu")).fixed_pos(pos2(20.0, 70.0));
                    menu.show(ui.ctx(), |ui| ui.label("something to choose"));
                }
                let place = Rect::from_min_size(pos2(300.0, 20.0), vec2(200.0, 30.0));
                ui.put(place, egui::TextEdit::singleline(text).id(Id::new("field")));
            });
            output.textures_delta.clear();
            let caret = output.platform_output.ime.map(|field| field.cursor_rect);
            let before = self.motion.moves.len();
            self.motion.watch(&self.ctx, caret, None);
            let new = self.motion.moves[before.min(self.motion.moves.len())..].iter();
            let new = new.map(|new| Step {
                area: new.area,
                spared: new.spared,
                start: new.start,
                part: 0.0,
                is_wave: new.is_wave,
            });
            new.collect()
        }

        /// Lets everything arrive. Returns how many pictures that took.
        fn rest(&mut self) -> usize {
            for pictures in 0..100 {
                self.time += STEP;
                if self.motion.steps(self.time, true).is_empty() {
                    return pictures;
                }
            }
            panic!("something moves without an end");
        }

        fn click(&mut self, pos: Pos2) -> Vec<Step> {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let mut moves = self.draw(vec![Event::PointerMoved(pos)]);
            moves.extend(self.draw(vec![button(true)]));
            moves.extend(self.draw(vec![button(false)]));
            moves
        }
    }

    #[test]
    fn what_is_under_the_pointer_moves_and_then_rests() {
        let mut window = Window::new();
        let moves = window.draw(vec![Event::PointerMoved(BUTTON)]);
        assert_eq!(moves.len(), 1);
        assert!(moves[0].area.contains(BUTTON) && moves[0].area.width() < 120.0);
        assert_eq!(moves[0].start, BUTTON);
        let pictures = window.rest();
        assert!((5..12).contains(&pictures), "{pictures}");
        assert!(window.motion.next(window.time).is_none());
        // Nothing moves as long as the pointer stays there.
        assert!(window.draw(vec![Event::PointerMoved(BUTTON + vec2(3.0, 0.0))]).is_empty());
        // The place of the button again, and where the pointer went.
        let moves = window.draw(vec![Event::PointerMoved(NOWHERE)]);
        assert!(moves.len() == 1 && moves[0].area.contains(BUTTON));
    }

    /// The whole window changes so fast that nobody sees it at the button.
    #[test]
    fn a_press_goes_over_the_button_as_a_wave() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(BUTTON)]);
        window.rest();
        let is_wave =
            |step: &Step| step.is_wave && step.area.contains(BUTTON) && step.area.width() < 120.0;
        let moves = window.click(BUTTON);
        assert!(is_wave(moves.last().unwrap()), "{moves:?}");
        assert_eq!(moves.iter().filter(|step| step.is_wave).count(), 1);
        let pictures = window.rest();
        assert!((14..26).contains(&pictures), "{pictures}");
        assert!(!window.click(NOWHERE).iter().any(|step| step.is_wave));
        window.rest();
        // The field shows its own answer, which is the caret.
        assert!(!window.click(pos2(320.0, 35.0)).iter().any(|step| step.is_wave));
        window.rest();

        window.ctx.memory_mut(|memory| memory.request_focus(Id::new("button")));
        window.draw(vec![]);
        window.rest();
        let enter = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let moves = window.draw(vec![enter]);
        assert!(moves.iter().any(is_wave), "{moves:?}");
    }

    #[test]
    fn looking_at_the_field_leaves_it_the_keyboard() {
        let mut window = Window::new();
        window.click(BUTTON);
        // Something that someone clicks on can give the keyboard back, and the birds do.
        let field = Id::new("field");
        window.ctx.memory_mut(|memory| memory.request_focus(field));
        window.click(NOWHERE);
        assert!(!window.ctx.memory(|memory| memory.has_focus(field)));
        window.ctx.memory_mut(|memory| memory.request_focus(field));
        things(&window.ctx);
        assert!(window.ctx.memory(|memory| memory.has_focus(field)));
    }

    #[test]
    fn a_menu_moves_when_it_comes_and_when_it_goes() {
        let mut window = Window::new();
        for is_there in [true, false] {
            window.click(BUTTON);
            window.rest();
            assert_eq!(window.has_menu, is_there);
            // It is in the window, or gone from it, one picture after the click.
            window.draw(vec![]);
            window.rest();
        }
        let is_menu =
            |step: &Step| step.area.contains(pos2(30.0, 80.0)) && step.area.width() < 500.0;
        let mut moves = window.click(BUTTON);
        moves.extend(window.draw(vec![]));
        assert!(moves.iter().any(is_menu), "{moves:?}");
        window.rest();
        let mut moves = window.click(BUTTON);
        moves.extend(window.draw(vec![]));
        assert!(moves.iter().any(is_menu), "{moves:?}");
    }

    #[test]
    fn only_the_new_letter_moves_while_someone_types() {
        let mut window = Window::new();
        window.click(pos2(320.0, 35.0));
        window.draw(vec![]);
        window.rest();
        for letter in ["w", "r", "e", "n"] {
            let key = Event::Key {
                key: Key::W,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let moves = window.draw(vec![key, Event::Text(letter.to_owned())]);
            assert_eq!(moves.len(), 1, "{moves:?}");
            assert!(moves[0].area.width() < 20.0, "{moves:?}");
            window.rest();
        }
        assert_eq!(window.text, "wren");
    }

    #[test]
    fn nothing_moves_for_someone_who_wants_that() {
        let mut window = Window::new();
        window.motion.set_amount(Amount::Nothing);
        assert!(window.click(BUTTON).is_empty());
        assert!(!window.motion.turn_window(&window.ctx, None) && !window.motion.is_moving());
        window.motion.set_amount(Amount::Everything);
        // What happened in the meantime is over.
        assert!(window.draw(vec![]).is_empty());
    }

    /// Windows can say that nothing should move, and then a press still has to be seen.
    #[test]
    fn a_button_answers_even_if_the_window_stays() {
        let mut window = Window::new();
        window.motion.set_amount(Amount::Small);
        window.click(BUTTON);
        // The menu that it opens is there one picture later.
        window.draw(vec![]);
        let moves = &window.motion.moves;
        assert!(moves.iter().any(|part| part.is_wave) && moves.len() > 1);
        assert!(moves.iter().all(|part| part.area.width() < 500.0));
        assert!(!window.motion.turn_window(&window.ctx, None));
        let looks = |is_still, moves_anyway| Look { is_still, moves_anyway, ..Look::default() };
        assert_eq!(amount(&looks(true, true)), Amount::Nothing);
        assert_eq!(amount(&looks(false, true)), Amount::Everything);
        assert_ne!(amount(&looks(false, false)), Amount::Nothing);
    }

    #[test]
    fn what_scrolls_follows_the_hand() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(BUTTON)]);
        assert!(window.motion.is_moving());
        window.draw(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -40.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!window.motion.is_moving());
    }

    #[test]
    fn a_click_that_does_many_things_moves_the_window_once() {
        let mut motion = Motion::default();
        let ctx = Context::default();
        let page = Rect::from_min_size(pos2(240.0, 0.0), vec2(500.0, 500.0));
        assert!(motion.turn_window(&ctx, Some(page)) && motion.turn_window(&ctx, Some(page)));
        assert_eq!(motion.moves.len(), 1);
        // If the page changes too, that is all that counts.
        assert!(motion.turn_window(&ctx, None) && motion.turn_window(&ctx, Some(page)));
        assert_eq!(motion.moves.len(), 1);
        assert_eq!(motion.moves[0].spared, None);
    }

    /// Even if one picture takes very long, someone sees a few steps.
    #[test]
    fn a_slow_computer_shows_steps_too() {
        let mut motion = Motion::default();
        assert!(motion.turn_window(&Context::default(), None));
        let mut time = Instant::now();
        let mut pictures = 0;
        while !motion.steps(time, true).is_empty() {
            time += Duration::from_secs(1);
            pictures += 1;
        }
        assert!((4..8).contains(&pictures), "{pictures}");
    }
}
