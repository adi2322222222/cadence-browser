//! Knows which moves of the pointer change nothing in the window.
//!
//! egui lays everything out for each move that it hears of, and twice more to be sure. But most
//! moves stay on the same button, or go where there is none.

use std::collections::HashSet;

use egui::{Context, Event, FullOutput, Id, Order, Pos2, RawInput, Ui};

#[derive(Default)]
pub struct Pointer {
    /// What was under the pointer when everything was laid out the last time. This is empty if
    /// something moved away from there meanwhile, or if it depends on the exact place.
    under: Option<HashSet<Id>>,
}

impl Pointer {
    /// Lays everything out, and remembers what the pointer is on.
    pub fn run(&mut self, ctx: &Context, input: RawInput, show: impl FnMut(&mut Ui)) -> FullOutput {
        let moved = input.events.iter().rev().find_map(|event| match event {
            Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => Some(*pos),
            _ => None,
        });
        // egui looks for what is under the pointer first, so where things were the last time.
        let before = moved.or_else(|| ctx.pointer_latest_pos()).and_then(|pos| under(ctx, pos));
        let output = ctx.run_ui(input, show);
        let now = ctx.pointer_latest_pos().and_then(|pos| under(ctx, pos));
        self.under = now.filter(|now| before.as_ref() == Some(now));
        output
    }

    /// Whether everything looks the same once the pointer is at `pos`. If this isn't certain, the
    /// answer is no.
    pub fn stays(&self, ctx: &Context, pos: Pos2) -> bool {
        // Whoever holds a button down drags something or selects text.
        let is_held = ctx.input(|input| input.pointer.any_down());
        !is_held && self.under.is_some() && self.under == under(ctx, pos)
    }
}

/// Everything at `pos`, or nothing if the exact place matters there. The rules are those of
/// `hit_test` in egui.
fn under(ctx: &Context, pos: Pos2) -> Option<HashSet<Id>> {
    let style = ctx.global_style();
    // Things that can be used feel a pointer that is only close to them.
    let close = style.interaction.interact_radius;
    // A bar for scrolling has a part of its own that answers the pointer.
    let bar = style.spacing.scroll.bar_width + 1.0;
    let mut things = HashSet::new();
    let is_certain = ctx.viewport(|window| {
        let mut widgets = window.prev_pass.widgets.layers().flat_map(|(_, widgets)| widgets);
        widgets.all(|widget| {
            let area = widget.interact_rect;
            if area.is_negative() || area.distance_to_pos(pos) > close {
                return true;
            }
            let is_under = area.contains(pos);
            if is_under {
                things.insert(widget.id);
            }
            if widget.layer_id.order != Order::Background {
                // At the edge of a menu, what is behind it counts too.
                return area.shrink(close).contains(pos);
            }
            let is_bar = widget.sense.senses_drag() && area.size().min_elem() <= bar;
            !widget.sense.interactive() || is_under && !is_bar
        })
    });
    is_certain.then_some(things)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use egui::{
        Area, Button, ClippedPrimitive, CursorIcon, Rect, ScrollArea, Sense, ViewportId, pos2, vec2,
    };
    use hedgewren_core::{Tabs, Url};
    use hedgewren_engine::EventLoopWaker;

    use super::*;
    use crate::changes::looks_same;
    use crate::chrome::{Chrome, Sources};
    use crate::downloads::Downloads;
    use crate::guest::Sight;
    use crate::keeper::Keeper;
    use crate::left::LeftTab;
    use crate::memory::{Bar, Look, Memory};
    use crate::meter::Meter;
    use crate::start::Front;
    use crate::tab::Tab;
    use crate::updates::Updates;

    const WINDOW: Rect = Rect { min: Pos2::ZERO, max: pos2(1240.0, 765.0) };
    const STEPS: usize = 300;

    /// A window that nobody sees.
    struct Shown<F> {
        ctx: Context,
        pointer: Pointer,
        time: f64,
        /// How long the window can wait until it has to be drawn again.
        pause: Duration,
        show: F,
    }

    impl<F: FnMut(&mut Ui)> Shown<F> {
        fn new(show: F) -> Self {
            let ctx = Context::default();
            crate::look::apply(&ctx);
            Self { ctx, pointer: Pointer::default(), time: 0.0, pause: Duration::ZERO, show }
        }

        fn draw(&mut self, events: Vec<Event>) -> (Vec<ClippedPrimitive>, CursorIcon) {
            self.time += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(WINDOW),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let mut output = self.pointer.run(&self.ctx, input, &mut self.show);
            self.pause = output.viewport_output[&ViewportId::ROOT].repaint_delay;
            // Nobody draws it, and egui checks that.
            output.textures_delta.clear();
            let picture = self.ctx.tessellate(output.shapes, output.pixels_per_point);
            (picture, output.platform_output.cursor_icon)
        }

        /// Draws until nothing moves by itself any more. The text cursor doesn't count.
        fn rest(&mut self) {
            for _ in 0..200 {
                self.draw(Vec::new());
                if self.pause > Duration::from_millis(100) {
                    return;
                }
            }
            panic!("something moves without an end");
        }

        /// Lets the pointer wander through `area`, and compares the pictures for every move that
        /// changes nothing. Returns the share of these.
        fn wander(&mut self, area: Rect) -> f64 {
            let mut number = 1_u64;
            // The same places each time, so that nobody has to wonder why it failed only once.
            let mut random = |limit: f32| {
                number = number.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_041);
                (number >> 40) as f32 / (1_u64 << 24) as f32 * limit
            };
            let mut place = area.center();
            let mut stays = 0;
            for step in 0..STEPS {
                let from = place;
                place = if step % 10 == 0 {
                    area.min + vec2(random(area.width()), random(area.height()))
                } else {
                    let way = vec2(random(16.0), random(16.0)) - vec2(8.0, 8.0);
                    (place + way).clamp(area.min, area.max)
                };
                // Now and then, a tip appears first.
                for _ in 0..if step % 25 == 5 { 60 } else { 3 } {
                    self.draw(Vec::new());
                }
                self.rest();
                let mut before = self.draw(Vec::new());
                let says = self.pointer.stays(&self.ctx, place);
                stays += usize::from(says);
                let moved = vec![Event::PointerMoved(place)];
                for after in [self.draw(moved), self.draw(Vec::new()), self.draw(Vec::new())] {
                    let is_same = looks_same(&before.0, &after.0) && before.1 == after.1;
                    assert!(is_same || !says, "from {from} to {place}, the window changes");
                    if !is_same {
                        // Only a part of the window is drawn then.
                        crate::changes::painted::check(&before.0, &after.0, WINDOW, 3);
                        before = after;
                    }
                }
            }
            stays as f64 / STEPS as f64
        }
    }

    #[derive(Clone)]
    struct Waker;

    impl EventLoopWaker for Waker {
        fn clone_box(&self) -> Box<dyn EventLoopWaker> {
            Box::new(Self)
        }

        fn wake(&self) {}
    }

    /// The real parts of the browser, with some tabs and bookmarks.
    fn wander_through(front: impl FnOnce(&Keeper) -> Front, look: Look, area: Rect) -> f64 {
        let folder = tempfile::tempdir().unwrap();
        let mut memory = Memory::open_at(folder.path().to_owned());
        memory.set_look(look);
        let mut tabs = Tabs::new(Tab::default());
        let space = tabs.space();
        for name in ["one", "two", "three", "four", "five"] {
            let address = Url::parse(&format!("https://{name}.example/")).unwrap();
            memory.toggle_bookmark(space, name, &address, None);
            let address = address.join("other").unwrap();
            let title = format!("The page with the number {name}");
            let (icon, opened_by) = (None, None);
            let left = LeftTab { address, title, icon, space, opened_by, is_front: false };
            tabs.add_to_space(space, Tab::asleep(left));
        }
        let keeper = Keeper::new();
        let downloads = Downloads::new(Box::new(Waker));
        let updates = Updates::new(Box::new(Waker));
        let meter = Meter::new(Box::new(Waker));
        let mut chrome = Chrome::default();
        chrome.bring_to_front(front(&keeper));
        let mut shown = Shown::new(|root| {
            let sources = Sources {
                downloads: &downloads,
                updates: &updates,
                keeper: &keeper,
                hidden: None,
                remote: None,
                sight: Sight::default(),
                meter: &meter,
                copy_page: &|| None,
            };
            chrome.show(root, &mut tabs, &mut memory, &sources);
        });
        shown.wander(area)
    }

    const SIDEBAR: Rect = Rect { min: Pos2::ZERO, max: pos2(250.0, 765.0) };

    #[test]
    fn moves_in_the_sidebar_that_count_as_nothing_change_nothing() {
        for bar in [Bar::Top, Bar::Sidebar] {
            let look = Look { bar, ..Look::default() };
            let share = wander_through(|_| Front::Start, look, SIDEBAR);
            println!("{share:.2} of the moves change nothing");
            assert!(share > 0.3, "{bar:?}: {share}");
        }
    }

    #[test]
    fn moves_in_the_window_that_count_as_nothing_change_nothing() {
        let fronts: [fn(&Keeper) -> Front; 4] =
            [|_| Front::Start, |_| Front::settings(), Front::history, |_| Front::Downloads];
        for (number, front) in fronts.into_iter().enumerate() {
            let share = wander_through(front, Look::default(), WINDOW);
            println!("{share:.2} of the moves change nothing");
            assert!(share > 0.3, "{number}: {share}");
        }
    }

    /// egui takes the closest button, even if the pointer isn't quite there.
    #[test]
    fn a_move_from_one_button_to_the_next_counts() {
        let mut shown = Shown::new(|ui| {
            for number in 0..4 {
                let area =
                    Rect::from_min_size(pos2(20.0, 20.0 + 24.0 * number as f32), vec2(80.0, 20.0));
                ui.put(area, Button::new("button")).on_hover_text("tip");
            }
            Area::new(Id::new("menu")).fixed_pos(pos2(60.0, 50.0)).show(ui.ctx(), |ui| {
                ui.set_min_size(vec2(80.0, 40.0));
                ui.painter().rect_filled(ui.max_rect(), 0.0, crate::look::ground());
                let _ = ui.button("above");
            });
            let list = Rect::from_min_size(pos2(150.0, 20.0), vec2(60.0, 80.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.allocate_response(vec2(60.0, 400.0), Sense::click());
                });
            });
        });
        let share = shown.wander(Rect::from_min_size(Pos2::ZERO, vec2(230.0, 130.0)));
        println!("{share:.2} of the moves change nothing");
        assert!(share > 0.1, "{share}");
    }

    #[test]
    fn nothing_counts_as_the_same_while_a_button_is_down() {
        let mut shown = Shown::new(|ui| {
            ui.put(Rect::from_min_size(pos2(20.0, 20.0), vec2(200.0, 80.0)), Button::new("wide"));
        });
        let (place, next) = (pos2(60.0, 60.0), pos2(80.0, 60.0));
        assert!(!shown.pointer.stays(&shown.ctx, next));
        shown.draw(Vec::new());
        shown.draw(vec![Event::PointerMoved(place)]);
        assert!(shown.pointer.stays(&shown.ctx, next));
        assert!(!shown.pointer.stays(&shown.ctx, pos2(300.0, 60.0)));
        let press = |pressed| Event::PointerButton {
            pos: place,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        shown.draw(vec![press(true)]);
        assert!(!shown.pointer.stays(&shown.ctx, next));
        shown.draw(vec![press(false)]);
        assert!(shown.pointer.stays(&shown.ctx, next));
        shown.draw(vec![Event::PointerGone]);
        assert!(!shown.pointer.stays(&shown.ctx, next));
    }
}
