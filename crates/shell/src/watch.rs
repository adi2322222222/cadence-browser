//! Watching an agent: the clean page in which it works fills the window, and the person sees it as
//! it is at that moment. They can use it too, like a page of their own: it has the size of the window,
//! and their pointer and keyboard go there. An agent may ask for just that, for example to sign in.
//!
//! The tab of the person stays in front behind it, and rests until they come back.

use std::time::{Duration, Instant};

use egui::{Align, Layout, Margin, Panel, Rect, Stroke, Ui, Vec2, WidgetInfo, WidgetType, vec2};
use hedgewren_agent::TabId;
use hedgewren_core::site;
use hedgewren_engine::Control;

use crate::aside::CleanPage;
use crate::chrome::{Action, FIELD_HEIGHT, TICKS_HEIGHT, sidebar_button};
use crate::dots;
use crate::guest::Sight;
use crate::look::{self, LINE, faded, ground, ink};
use crate::parts::{self, icon_button};
use crate::window::Browser;

/// How long a page stays in the window at least before the next one takes its place, if the window
/// follows the agent. It can work in several pages at once.
const STAYS: Duration = Duration::from_secs(2);
/// How long it stays after the last thing that the person did. They may be about to type.
const USED: Duration = Duration::from_secs(10);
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
    /// The person last did something in the window at `touched`.
    fn next(
        &self,
        other: Option<TabId>,
        is_at_work: bool,
        touched: Option<Instant>,
    ) -> Option<(TabId, Instant)> {
        let other = other.filter(|id| self.follows && !is_at_work && *id != self.id)?;
        // Before that, it was the click that led here.
        let used = touched.filter(|touched| *touched > self.since).map(|touched| touched + USED);
        Some((other, used.into_iter().chain([self.since + STAYS]).max()?))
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
            self.fill_window();
        }
        self.show_clean_page(id, follows);
    }

    pub fn show_clean_page(&mut self, id: TabId, follows: bool) {
        let is_other = self.aside.watch.is_none_or(|watch| watch.id != id);
        if is_other {
            self.turn_page();
            self.leave_seen_page();
        }
        self.aside.watch = Some(Watch { id, follows, since: Instant::now() });
        self.aside.hand_over(id);
        // The page behind it can rest now.
        self.rouse();
        if is_other {
            if let Some(page) = self.aside.watched().and_then(|tab| tab.page.as_ref()) {
                page.show();
            }
            self.show_new_page();
        }
        self.request_redraw();
    }

    /// Goes back to the tab in front.
    pub fn stop_watching(&mut self) {
        if self.aside.watch.is_none() {
            return;
        }
        self.turn_page();
        self.leave_seen_page();
        self.aside.watch = None;
        self.rouse();
        self.focus_front();
        self.come_back();
    }

    /// Ends everything that the person does in the page that they see.
    fn leave_seen_page(&mut self) {
        self.let_go_of_page();
        if let Some(tab) = self.aside.watched_mut() {
            // Nobody else can use its menus. But the agent can answer a message.
            tab.controls.retain(|control| matches!(control, Control::SimpleDialog(_)));
            tab.offers.clear();
        }
    }

    /// Goes on to the page in which the agent works now, if the person wants that. Returns when that
    /// is due.
    pub fn follow_agent(&mut self, now: Instant) -> Option<Instant> {
        let watch = self.aside.watch?;
        let (next, due) = watch.next(
            self.aside.at_work(),
            self.aside.is_at_work(watch.id),
            self.guests.touched(),
        )?;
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
    let title = format!("You and {}{from} are on {name}", guest.program);
    let step = guest.status();
    letters.load_for(root.ctx(), &title);
    letters.load_for(root.ctx(), &step);
    let frame = egui::Frame::new().fill(ground());
    let frame = frame.inner_margin(Margin { left: 8, right: 8, top: 7, bottom: 0 });
    let panel = Panel::top("watching").frame(frame).show_separator_line(false).resizable(false);
    panel.show(root, |ui| {
        ui.spacing_mut().interact_size.y = FIELD_HEIGHT;
        // As high as the row with the address and the ticks below it, so a page has the same size in both.
        let height = FIELD_HEIGHT + ui.spacing().item_spacing.y + TICKS_HEIGHT;
        let size = vec2(ui.available_width(), height);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if sidebar == SidebarButton::Right {
                sidebar_button(ui, false, actions);
            }
            let back = ui.button("Back to my tab");
            if back.on_hover_text("Ctrl+W does the same. The agent goes on.").clicked() {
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

/// Shows what comes on top of the page: the arrow of the agent, and why there is nothing to see. If
/// the page has the whole screen, it `is_alone`.
pub fn show_over_page(root: &Ui, room: Rect, page: &CleanPage, is_alone: bool) {
    let painter = root.painter().with_clip_rect(room);
    if page.tab.crashed {
        say(root, room, "This page crashed.");
    } else if !page.has_picture {
        say(root, room, "This page is on its way.");
    }
    if let Some((x, y)) = page.tab.agent.as_ref().and_then(|held| held.pointer) {
        dots::pointer(&painter, room.min + vec2(x, y) / root.ctx().pixels_per_point());
    }
    if !is_alone {
        painter.hline(room.x_range(), room.top() + LINE / 2.0, Stroke::new(LINE, ink()));
    }
}

fn say(ui: &Ui, place: Rect, words: &str) {
    let middle = Rect::from_center_size(
        place.center(),
        Vec2::new(parts::width(ui, words, look::row()) + 2.0, parts::ROW_HEIGHT),
    );
    parts::text(ui, middle, words, look::row(), faded());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_goes_with_the_agent_only_if_it_should() {
        let (id, other) = (TabId::random(true), TabId::random(true));
        let watch = |follows| Watch { id, follows, since: Instant::now() };
        let next = |follows, to, is_at_work| {
            watch(follows).next(to, is_at_work, None).map(|(next, _)| next)
        };
        assert_eq!(next(true, Some(other), false), Some(other));
        // Someone who chose a page wants to see that one.
        assert_eq!(next(false, Some(other), false), None);
        // Nothing takes the page away while something happens there.
        assert_eq!(next(true, Some(other), true), None);
        assert_eq!(next(true, Some(id), false), None);
        assert_eq!(next(true, None, false), None);
        let due = |touched| watch(true).next(Some(other), false, touched).unwrap().1;
        assert!(due(None) > Instant::now() + STAYS / 2);
        assert!(due(None) < Instant::now() + USED / 2);
        // Someone who types there doesn't want to type into another page all of a sudden.
        assert!(due(Some(Instant::now() + STAYS)) > Instant::now() + USED);
    }
}
