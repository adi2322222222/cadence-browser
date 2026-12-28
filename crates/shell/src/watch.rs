//! Watching an agent: the clean page in which it works fills the window, and the person sees it as
//! it is at that moment. They only look. Their pointer and keyboard don't get there, and the page
//! keeps its own size, so the agent doesn't notice.
//!
//! The tab of the person stays in front behind it, and rests until they come back.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Layout, Margin, PaintCallback, Panel, Rect, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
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

/// Shows the page as large as it fits into `room`. Returns where it is.
pub fn show_page(root: &Ui, room: Rect, page: &CleanPage) -> Rect {
    let painter = root.painter().with_clip_rect(room);
    painter.rect_filled(room, 0.0, ground());
    let scale = root.ctx().pixels_per_point();
    let size = page.tab.page.as_ref().map(Page::size).unwrap_or_default();
    let place = fit(room.shrink(LINE), vec2(size.width as f32, size.height as f32), scale);
    painter.rect_filled(place, 0.0, paper());
    painter.rect_stroke(place, 0.0, Stroke::new(LINE, ink()), StrokeKind::Outside);
    let copy = page.tab.page.as_ref().filter(|_| page.has_picture).and_then(Page::copy_picture);
    if page.tab.crashed {
        say(root, place, "This page crashed.");
    } else if let Some(copy) = copy {
        painter.add(PaintCallback {
            rect: place,
            callback: Arc::new(CallbackFn::new(move |info, painter| {
                let place = info.viewport_in_pixels();
                let place = [place.left_px, place.from_bottom_px, place.width_px, place.height_px];
                copy(painter.gl(), place);
            })),
        });
    } else {
        say(root, place, "This page is on its way.");
    }
    if let Some((x, y)) = page.tab.agent.as_ref().and_then(|held| held.pointer) {
        let place = place.min + vec2(x, y) * (place.width() / size.width.max(1) as f32);
        dots::pointer(&painter.with_clip_rect(room), place);
    }
    place
}

fn say(ui: &Ui, place: Rect, words: &str) {
    let middle = Rect::from_center_size(
        place.center(),
        Vec2::new(parts::width(ui, words, look::row()) + 2.0, parts::ROW_HEIGHT),
    );
    parts::text(ui, middle, words, look::row(), faded());
}

/// The largest place at the top of `room` with the shape of a page of this size, in whole pixels.
fn fit(room: Rect, page: Vec2, scale: f32) -> Rect {
    let by = (room.width() / page.x.max(1.0)).min(room.height() / page.y.max(1.0)).max(0.0);
    let size = (page * by * scale).floor() / scale;
    let corner = pos2(room.center().x - size.x / 2.0, room.top()) * scale;
    Rect::from_min_size(corner.round() / scale, size)
}

#[cfg(test)]
mod tests {
    use egui::Pos2;

    use super::*;

    #[test]
    fn a_page_keeps_its_shape_and_stays_in_its_room() {
        let page = vec2(1280.0, 800.0);
        for (room, scale) in [
            (vec2(1000.0, 706.0), 1.0),
            (vec2(420.0, 700.0), 1.25),
            (vec2(2400.0, 500.0), 1.5),
            (vec2(1280.0, 800.0), 2.0),
        ] {
            let room = Rect::from_min_size(pos2(240.0, 59.0), room);
            let place = fit(room, page, scale);
            assert!(room.expand(0.51).contains_rect(place), "{place:?} in {room:?}");
            assert!((place.width() / place.height() - 1.6).abs() < 0.01, "{place:?}");
            let fills = room.width() - place.width() < 2.0 || room.height() - place.height() < 2.0;
            assert!(fills, "{place:?} in {room:?}");
            for side in [place.left(), place.top(), place.width(), place.height()] {
                assert!((side * scale - (side * scale).round()).abs() < 0.01, "{side}");
            }
        }
        // A minimized window has no room at all.
        assert!(!fit(Rect::from_min_size(Pos2::ZERO, Vec2::ZERO), page, 1.0).is_positive());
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
