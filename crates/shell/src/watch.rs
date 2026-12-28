//! Watching an agent: the clean page in which it works fills the window, and the person sees it as
//! it is at that moment. They only look. Their pointer and keyboard don't get there, and the page
//! keeps its own size, so the agent doesn't notice.
//!
//! The tab of the person stays in front behind it, and rests until they come back.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Id, Layout, Margin, PaintCallback, Panel, Rect, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType, vec2,
};
use egui_glow::CallbackFn;
use hedgewren_agent::TabId;
use hedgewren_core::site;
use hedgewren_engine::Page;

use crate::aside::CleanPage;
use crate::chrome::{Action, FIELD_HEIGHT, TICKS_HEIGHT, sidebar_button};
use crate::dots;
use crate::guest::Sight;
use crate::look::{self, LINE, faded, ground, ink, paper};
use crate::parts::{self, icon_button};
use crate::window::Browser;

/// How long a page stays in the window at least before the next one takes its place, if the window
/// follows the agent. It can work in several pages at once.
const STAYS: Duration = Duration::from_secs(2);
/// Where the text begins, next to the robot.
const LEFT: f32 = 32.0;

/// The clean page that the person watches.
#[derive(Clone, Copy)]
pub struct Watch {
    pub id: TabId,
    /// Whether the window goes to another page when the agent does.
    pub follows: bool,
    since: Instant,
}

impl Watch {
    /// When the window can go to `other`, in which the agent works now. `is_at_work` says whether it
    /// still does something in the page that the window shows.
    fn next(&self, other: Option<TabId>, is_at_work: bool) -> Option<(TabId, Instant)> {
        let other = other.filter(|id| self.follows && !is_at_work && *id != self.id)?;
        Some((other, self.since + STAYS))
    }
}

impl Browser {
    /// Shows a clean page in the window. Without `id`, it is the one in which the agent works, and the
    /// window goes on to the next one with it.
    pub fn watch(&mut self, id: Option<TabId>) {
        let follows = id.is_none();
        let Some(id) = id.filter(|id| self.aside.shows(*id)).or_else(|| self.aside.busiest())
        else {
            return;
        };
        if self.aside.watch.is_none() {
            self.turn_page();
            self.let_go_of_page();
            self.fill_window();
        }
        self.show_clean_page(id, follows);
    }

    pub fn show_clean_page(&mut self, id: TabId, follows: bool) {
        if self.aside.watch.is_none_or(|watch| watch.id != id) {
            self.turn_page();
        }
        self.aside.watch = Some(Watch { id, follows, since: Instant::now() });
        self.aside.renew(id);
        // The page behind it can rest now.
        self.rouse();
        self.request_redraw();
    }

    /// Goes back to the tab in front.
    pub fn stop_watching(&mut self) {
        if self.aside.watch.is_none() {
            return;
        }
        self.turn_page();
        self.aside.watch = None;
        self.rouse();
        self.come_back();
    }

    /// Goes on to the page in which the agent works now, if the person wants that. Returns when that
    /// is due.
    pub fn follow_agent(&mut self, now: Instant) -> Option<Instant> {
        let watch = self.aside.watch?;
        let (next, due) = watch.next(self.aside.at_work(), self.aside.is_at_work(watch.id))?;
        if now < due {
            return Some(due);
        }
        self.show_clean_page(next, true);
        None
    }

    /// The page that the person watched is gone. If the agent has others, one of them comes.
    pub fn lose_watched(&mut self) {
        let follows = self.aside.watch.is_some_and(|watch| watch.follows);
        if let Some(next) = self.aside.busiest() {
            self.show_clean_page(next, follows);
        } else {
            self.stop_watching();
            self.tell("The agent is done with that page, and it is closed.");
        }
    }
}

/// The row at the top that says whose page this is, and leads back. It is as high as the one with
/// the address, so that the page of the person keeps its size behind it.
pub fn show_bar(
    root: &mut Ui,
    page: &CleanPage,
    sight: &Sight,
    sidebar: SidebarButton,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let Some(guest) = sight.owner else { return };
    let address = page.tab.address();
    let name = address.as_ref().and_then(site).unwrap_or("a new page");
    let from = if guest.is_afar() { " from afar" } else { "" };
    let title = format!("You are watching {}{from} on {name}", guest.program);
    let step = guest.status();
    letters.load_for(root.ctx(), &title);
    letters.load_for(root.ctx(), &step);
    let frame = egui::Frame::new().fill(ground());
    let frame = frame.inner_margin(Margin { left: 8, right: 8, top: 7, bottom: 0 });
    let panel = Panel::top("watching").frame(frame).show_separator_line(false).resizable(false);
    panel.show(root, |ui| {
        ui.spacing_mut().interact_size.y = FIELD_HEIGHT;
        let size = vec2(ui.available_width(), FIELD_HEIGHT + TICKS_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if sidebar == SidebarButton::Right {
                sidebar_button(ui, false, actions);
            }
            let back = ui.button("Back to my tab");
            if back.on_hover_text("Esc does the same. The agent goes on.").clicked() {
                actions.push(Action::StopWatching);
            }
            let stop = ui.button("Stop");
            if stop.on_hover_text("Stops the agent and closes its clean pages.").clicked() {
                actions.push(Action::AgentStop);
            }
            if sight.pages.len() > 1 {
                let next = icon_button(ui, "Next page of the agent", true, dots::FORWARD);
                if next.clicked() {
                    let place = sight.pages.iter().position(|other| other.id == page.id);
                    let next = place.map_or(0, |place| (place + 1) % sight.pages.len());
                    actions.push(Action::Watch(Some(sight.pages[next].id)));
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if sidebar == SidebarButton::Left {
                    sidebar_button(ui, false, actions);
                }
                let (rect, text) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                let icon = rect.left_center() + vec2(14.0, 0.0);
                dots::draw(ui.painter(), icon, ink(), dots::ROBOT);
                let lines = rect.with_min_x(rect.left() + LEFT);
                let (upper, lower) = lines.split_top_bottom_at_fraction(0.5);
                let upper = upper.with_min_y(upper.top() + 6.0);
                let lower = lower.with_max_y(lower.bottom() - 6.0);
                parts::text(ui, upper, &title, look::bold(look::row()), ink());
                parts::text(ui, lower, &step, look::small(), faded());
                let all = format!("{title}. {step}");
                text.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &all));
                text.on_hover_text(all);
            });
        });
    });
}

/// Where the button for the sidebar is, if it isn't in the sidebar itself.
#[derive(Clone, Copy, PartialEq)]
pub enum SidebarButton {
    Left,
    Right,
    None,
}

/// Which part of a watched page is in the window.
#[derive(Clone, Copy)]
struct View {
    id: TabId,
    /// Where it begins, in pixels of the page. Until something moves it, that is in the middle from
    /// left to right, and at the top.
    start: Option<Vec2>,
    /// Where the agent pointed last.
    pointer: Option<(f32, f32)>,
}

/// Shows the page as it is now. It fills `room`, and what doesn't fit is out of sight on two sides:
/// the wheel leads there, and the window goes there with the agent.
pub fn show_page(root: &Ui, room: Rect, page: &CleanPage) -> Rect {
    let painter = root.painter().with_clip_rect(room);
    painter.rect_filled(room, 0.0, paper());
    let size = page.tab.page.as_ref().map(Page::size).unwrap_or_default();
    let whole = vec2(size.width as f32, size.height as f32);
    let pointer = page.tab.agent.as_ref().and_then(|held| held.pointer);
    let key = Id::new("watched page");
    let view = root.data(|data| data.get_temp::<View>(key)).filter(|view| view.id == page.id);
    let mut view = view.unwrap_or(View { id: page.id, start: None, pointer: None });
    let (seen, by) = fill(room.size(), whole);
    let mut start = view.start.unwrap_or(vec2((whole.x - seen.x) / 2.0, 0.0));
    if root.rect_contains_pointer(room) && by > 0.0 {
        // A page is only cut on two sides, so any wheel is good for them.
        let turned = root.input(|input| input.smooth_scroll_delta());
        let turned = turned.x + turned.y;
        if turned != 0.0 {
            start -= Vec2::splat(turned / by);
            view.start = Some(start);
        }
    }
    if let Some((x, y)) = pointer.filter(|_| view.pointer != pointer) {
        let shown = go_with(start, seen, vec2(x, y));
        if shown != start {
            (start, view.start) = (shown, Some(shown));
        }
    }
    let start = start.min(whole - seen).max(Vec2::ZERO);
    view.start = view.start.map(|_| start);
    view.pointer = pointer;
    root.data_mut(|data| data.insert_temp(key, view));

    let part = [start.x, start.y, seen.x, seen.y].map(|length| length.round() as i32);
    let copy = page.tab.page.as_ref().filter(|_| page.has_picture);
    if page.tab.crashed {
        say(root, room, "This page crashed.");
    } else if let Some(copy) = copy.and_then(|page| page.copy_picture(part)) {
        painter.add(PaintCallback {
            rect: room,
            callback: Arc::new(CallbackFn::new(move |info, painter| {
                let place = info.viewport_in_pixels();
                let place = [place.left_px, place.from_bottom_px, place.width_px, place.height_px];
                copy(painter.gl(), place);
            })),
        });
    } else {
        say(root, room, "This page is on its way.");
    }
    if let Some((x, y)) = pointer {
        dots::pointer(&painter, room.min + (vec2(x, y) - start) * by);
    }
    painter.hline(room.x_range(), room.top() + LINE / 2.0, Stroke::new(LINE, ink()));
    room
}

fn say(ui: &Ui, place: Rect, words: &str) {
    let middle = Rect::from_center_size(
        place.center(),
        Vec2::new(parts::width(ui, words, look::row()) + 2.0, parts::ROW_HEIGHT),
    );
    parts::text(ui, middle, words, look::row(), faded());
}

/// How much of a page of this size is in a room if it fills it, and how large a pixel of the page is
/// there.
fn fill(room: Vec2, page: Vec2) -> (Vec2, f32) {
    let by = (room.x / page.x.max(1.0)).max(room.y / page.y.max(1.0));
    if by > 0.0 { ((room / by).min(page), by) } else { (Vec2::ZERO, 0.0) }
}

/// Where the part of the page begins that has `point` in it, and not only at its edge. It moves as
/// little as it can.
fn go_with(start: Vec2, seen: Vec2, point: Vec2) -> Vec2 {
    let edge = seen * 0.1;
    start.max(point + edge - seen).min(point - edge)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_fills_its_room_and_keeps_its_shape() {
        let page = vec2(1280.0, 800.0);
        for room in [(1000.0, 706.0), (420.0, 700.0), (2400.0, 500.0), (1280.0, 800.0)] {
            let room = Vec2::from(room);
            let (seen, by) = fill(room, page);
            assert!((seen * by - room).length() < 0.1, "{seen:?} in {room:?}");
            assert!(seen.x <= page.x && seen.y <= page.y, "{seen:?} in {room:?}");
            assert!(seen.x == page.x || seen.y == page.y, "{seen:?} in {room:?}");
        }
        // A minimized window has no room at all.
        assert_eq!(fill(Vec2::ZERO, page), (Vec2::ZERO, 0.0));
    }

    #[test]
    fn the_part_in_sight_goes_with_the_agent() {
        let (start, seen) = (vec2(70.0, 0.0), vec2(1000.0, 800.0));
        assert_eq!(go_with(start, seen, vec2(600.0, 400.0)), start);
        assert_eq!(go_with(start, seen, vec2(1200.0, 400.0)).x, 300.0);
        assert_eq!(go_with(start, seen, vec2(10.0, 400.0)).x, -90.0);
    }

    #[test]
    fn the_window_goes_with_the_agent_only_if_it_should() {
        let (id, other) = (TabId::random(true), TabId::random(true));
        let watch = |follows| Watch { id, follows, since: Instant::now() };
        let next =
            |follows, to, is_at_work| watch(follows).next(to, is_at_work).map(|(next, _)| next);
        assert_eq!(next(true, Some(other), false), Some(other));
        // Someone who chose a page wants to see that one.
        assert_eq!(next(false, Some(other), false), None);
        // Nothing takes the page away while something happens there.
        assert_eq!(next(true, Some(other), true), None);
        assert_eq!(next(true, Some(id), false), None);
        assert_eq!(next(true, None, false), None);
        let (_, due) = watch(true).next(Some(other), false).unwrap();
        assert!(due > Instant::now() + STAYS / 2);
    }
}
