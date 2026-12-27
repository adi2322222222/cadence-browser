//! Shows what an agent does, on a card over the page, with a button that stops it. Before an agent
//! starts, the card asks whether it may.

use egui::{
    Align, Button, Color32, Frame, Id, Layout, Margin, Rect, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::aside::{COLUMNS, Print, ROWS};
use crate::chrome::{Action, TIME_TO_READ};
use crate::dots;
use crate::guest::{Guest, MOST_STEPS, Question, Sight};
use crate::look::{self, CARD, LINE, faded, ground, ink};
use crate::parts::{self, BUTTON};

const WIDTH: f32 = 440.0;
/// How far the card is from the edge of the page.
const EDGE: f32 = 16.0;
/// How high one step is.
const STEP: f32 = 21.0;
/// Where the text begins, next to the robot.
const LEFT: f32 = 28.0;
/// How many small pictures of clean pages are next to each other.
const PRINTS: usize = 4;
/// The space between them, and above them.
const GAP: f32 = 8.0;

pub struct AgentCard {
    area: Rect,
}

impl Default for AgentCard {
    fn default() -> Self {
        Self { area: Rect::NOTHING }
    }
}

impl AgentCard {
    /// The part of the window that it covers.
    pub fn area(&self) -> Rect {
        self.area
    }

    pub fn show(
        &mut self,
        root: &Ui,
        page: Rect,
        sight: &Sight,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let before = std::mem::replace(&mut self.area, Rect::NOTHING);
        if sight.question.is_none() && sight.guest.is_none() {
            return;
        }
        if sight.is_here {
            let painter = root.painter().with_clip_rect(page);
            painter.rect_stroke(page, 0.0, Stroke::new(LINE, ink()), StrokeKind::Inside);
            if let Some((x, y)) = sight.pointer {
                let place = page.min + vec2(x, y) / root.ctx().pixels_per_point();
                dots::pointer(&painter, place);
            }
        }
        let width = WIDTH.min(page.width() - 2.0 * EDGE).max(240.0);
        let area = egui::Area::new(Id::new("agent"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(page.center_bottom() - vec2(0.0, EDGE));
        let frame = Frame::new()
            .fill(ground())
            .stroke(Stroke::new(LINE, ink()))
            .corner_radius(CARD)
            .inner_margin(Margin::symmetric(12, 10));
        let area = area.show(root.ctx(), |ui| {
            frame.show(ui, |ui| {
                ui.set_width(width - 24.0 - 2.0 * LINE);
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                match (sight.question, sight.guest) {
                    (Some(question), _) => ask(ui, question, letters, actions),
                    (None, Some(guest)) => tell(ui, guest, sight, letters, actions),
                    (None, None) => {}
                }
            });
        });
        self.area = area.response.rect;
        // egui places the card by the size that it had before.
        if self.area.size() != before.size() {
            root.ctx().request_repaint();
        }
    }
}

/// Asks whether an agent may start.
fn ask(
    ui: &mut Ui,
    question: &Question,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let wait = TIME_TO_READ.saturating_sub(question.since.elapsed());
    // Someone may be about to click in the page, where the buttons are now.
    if !wait.is_zero() {
        ui.ctx().request_repaint_after(wait);
    }
    letters.load_for(ui.ctx(), &question.program);
    title(ui, &format!("{} wants to use Hedgewren", question.program), |_| {});
    ui.add_space(4.0);
    ui.label(
        "It can use the tab you have open, where websites know it as you wherever you are signed in. \
         It can also open clean pages of its own, which are signed in nowhere. You can watch every \
         step. What it reads usually goes to the company behind the AI.",
    );
    ui.add_space(10.0);
    ui.add_enabled_ui(wait.is_zero(), |ui| {
        ui.horizontal(|ui| {
            for (name, action) in
                [("Allow", Action::AgentAllow), ("Don't allow", Action::AgentRefuse)]
            {
                if ui.add(Button::new(name)).clicked() {
                    actions.push(action);
                }
            }
        });
    });
}

/// Says what the agent does.
fn tell(
    ui: &mut Ui,
    guest: &Guest,
    sight: &Sight,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let is_here = sight.is_here;
    if let Some(time) = guest.shown_for().filter(|_| !guest.is_at_work()) {
        // After that, there is nothing to show any more.
        ui.ctx().request_repaint_after(time);
    }
    let program = &guest.program;
    letters.load_for(ui.ctx(), program);
    // An agent that just started waits for a moment in which the person doesn't use the tab in front.
    let place = match (guest.main.tab, sight.prints.len()) {
        (_, 1) if guest.is_aside() => "a clean page",
        (_, 2..) if guest.is_aside() => "clean pages",
        _ if is_here => "this tab",
        (Some(_), _) => "another tab",
        (None, _) => hedgewren_core::NAME,
    };
    title(ui, &format!("{program} is using {place}"), |ui| {
        let what = if sight.prints.is_empty() {
            "Stops the agent. The page stays open."
        } else {
            "Stops the agent and closes its clean pages. Your tabs stay open."
        };
        if ui.button("Stop").on_hover_text(what).clicked() {
            actions.push(Action::AgentStop);
        }
        if !is_here && guest.main.tab.is_some() && ui.button("Go there").clicked() {
            actions.push(Action::GoToAgent);
        }
    });
    let waits = format!("Waiting for {program}");
    let now = if guest.main.needs_front {
        Some("Waiting for you to go to its tab")
    } else if guest.is_at_work() {
        None
    } else {
        Some(waits.as_str())
    };
    let steps: Vec<&str> = guest.steps.iter().map(String::as_str).chain(now).collect();
    let steps = &steps[steps.len().saturating_sub(MOST_STEPS)..];
    for (index, step) in steps.iter().enumerate() {
        letters.load_for(ui.ctx(), step);
        let color = if index + 1 == steps.len() { ink() } else { faded() };
        let (row, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), STEP), egui::Sense::hover());
        parts::text(ui, row.with_min_x(row.left() + LEFT), step, look::row(), color);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, *step));
    }
    for row in sight.prints.chunks(PRINTS) {
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            row.iter().for_each(|print| show_print(ui, print, letters));
        });
    }
}

/// A clean page as a small picture, with the name of its website below. The one in which something
/// happens has a line in ink around it.
fn show_print(ui: &mut Ui, print: &Print, letters: &mut look::MoreLetters) {
    letters.load_for(ui.ctx(), &print.name);
    let size = vec2(COLUMNS as f32, ROWS as f32) * dots::DOT;
    let (rect, response) = ui.allocate_exact_size(size + vec2(0.0, STEP), egui::Sense::hover());
    let picture = Rect::from_min_size(rect.min, size);
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(print.texture(ui.ctx()), picture, whole, Color32::WHITE);
    let line = if print.is_at_work { ink() } else { faded() };
    ui.painter().rect_stroke(picture, 0.0, Stroke::new(LINE, line), StrokeKind::Outside);
    parts::text(ui, rect.with_min_y(picture.bottom()), &print.name, look::small(), line);
    let about = format!("A clean page with {}. Nobody is signed in there.", print.name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &about));
    response.on_hover_text(about);
}

/// The robot and one bold line, with buttons at the end.
fn title(ui: &mut Ui, text: &str, buttons: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), BUTTON);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        buttons(ui);
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let icon = rect.left_center() + vec2(9.0, 0.0);
        dots::draw(ui.painter(), icon, ink(), dots::ROBOT);
        let font = look::bold(look::body());
        parts::text(ui, rect.with_min_x(rect.left() + LEFT), text, font, ink());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
    });
}
