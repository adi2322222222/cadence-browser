//! Shows what an agent does, on a card over the page, with a button that stops it. Before an agent
//! starts, the card asks whether it may.

use egui::{
    Align, Button, Color32, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

use crate::aside::{COLUMNS, CleanPage, ROWS};
use crate::chrome::{Action, TIME_TO_READ};
use crate::dots;
use crate::guest::{Answer, Guest, MOST_STEPS, Question, Sight, Wish};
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
/// How high the text of a script can be. Longer ones scroll.
const CODE: f32 = 150.0;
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
        // While someone watches a clean page, the row above it says the same.
        let guest = sight.guest.filter(|_| sight.watched.is_none());
        if sight.question.is_none() && guest.is_none() {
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
                match (sight.question, guest) {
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

/// Asks whether an agent may start, use a website or run a script.
fn ask(
    ui: &mut Ui,
    question: &Question,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let mut answers = vec![("Allow", Answer::Yes), ("Don't allow", Answer::No)];
    let wait = TIME_TO_READ.saturating_sub(question.since.elapsed());
    // Someone may be about to click in the page, where the buttons are now.
    if !wait.is_zero() {
        ui.ctx().request_repaint_after(wait);
    }
    let program = &question.program;
    letters.load_for(ui.ctx(), program);
    match &question.wish {
        Wish::Start => {
            title(ui, &format!("{program} wants to use Hedgewren"), |_| {});
            ui.add_space(4.0);
            ui.label(if question.is_from_command() {
                "It comes from a terminal or a script on this computer. It can open clean pages, which \
                 are signed in nowhere, and save what it finds in a file. It can't use your tabs. If \
                 you allow it, this counts for all commands until there was none for half an hour."
            } else {
                "It can use the tab you have open, where websites know it as you wherever you are \
                 signed in. It can also open clean pages of its own, which are signed in nowhere. You \
                 can watch every step. What it reads usually goes to the company behind the AI."
            });
        }
        Wish::Site(site) => {
            letters.load_for(ui.ctx(), site);
            title(ui, &format!("{program} from afar wants to use {site}"), |_| {});
            ui.add_space(4.0);
            ui.label(format!(
                "It works in a real tab, where {site} knows it as you if you are signed in. What it \
                 reads there usually goes to the company behind the AI. This time means until the \
                 agent is done."
            ));
            answers = vec![
                ("This time", Answer::Yes),
                ("Always", Answer::Always),
                ("Don't allow", Answer::No),
            ];
        }
        Wish::Pair => {
            title(ui, &format!("Let {program} use Hedgewren from afar?"), |_| {});
            ui.add_space(4.0);
            ui.label(
                "Someone just typed the code from this window. Only press Allow if that was you. While \
                 remote agents are on, it can then come at any time and open clean pages, which are \
                 signed in nowhere. It gets real tabs only if you choose that in the settings, and \
                 never your files or your home network. What it reads usually goes to the company \
                 behind the AI.",
            );
        }
        Wish::Script { site, code } => {
            title(ui, &format!("{program} wants to run a script on {site}"), |_| {});
            ui.add_space(4.0);
            ui.label(format!(
                "The script can read and change everything in this page, in your name if you are \
                 signed in. The page can't send anything to websites that it hasn't used already. If \
                 you allow it, this counts for {site} until the agent is done."
            ));
            ui.add_space(8.0);
            letters.load_for(ui.ctx(), code);
            show_code(ui, code);
        }
    }
    ui.add_space(10.0);
    ui.add_enabled_ui(wait.is_zero(), |ui| {
        ui.horizontal(|ui| {
            for (name, answer) in answers {
                if ui.add(Button::new(name)).clicked() {
                    actions.push(Action::AnswerAgent(answer));
                }
            }
        });
    });
}

/// The script that an agent wants to run, all of it.
fn show_code(ui: &mut Ui, code: &str) {
    let frame = Frame::new().stroke(Stroke::new(LINE, faded())).inner_margin(Margin::same(8));
    let height = frame.show(ui, |ui| {
        let area = ScrollArea::vertical().id_salt("script").max_height(CODE);
        let text = RichText::new(code).font(look::small()).color(ink());
        area.auto_shrink([false, true]).show(ui, |ui| ui.label(text)).content_size.y
    });
    // Nobody should allow something without knowing that there is more.
    if height.inner > CODE {
        ui.add_space(4.0);
        let count = code.lines().count();
        let lines = if count == 1 { "one long line".to_owned() } else { format!("{count} lines") };
        let hint = format!("This is more than you see here: {lines}. Scroll to read all of it.");
        ui.label(RichText::new(hint).font(look::small()));
    }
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
    let place = match (guest.main.tab, sight.pages.len()) {
        (_, 1) if guest.is_aside() => "a clean page",
        (_, 2..) if guest.is_aside() => "clean pages",
        _ if is_here => "this tab",
        // The buttons next to it leave less room for that.
        (Some(_), _) if guest.is_afar() => "a tab",
        (Some(_), _) => "another tab",
        (None, _) => hedgewren_core::NAME,
    };
    let uses = match (guest.is_over, guest.is_afar()) {
        (true, _) => "used",
        (_, true) => "from afar uses",
        _ => "is using",
    };
    title(ui, &format!("{program} {uses} {place}"), |ui| {
        let what = if guest.is_afar() {
            "Stops the agent and turns remote agents off, until you turn them on again in the \
             settings. Its clean pages close, and its tabs stay open for you."
        } else if sight.pages.is_empty() {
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
        if !sight.pages.is_empty()
            && ui
                .button("Watch")
                .on_hover_text("Shows its clean pages in the window. You can use them too.")
                .clicked()
        {
            actions.push(Action::Watch(None));
        }
    });
    let now = guest.waits_for();
    let steps: Vec<&str> = guest.steps.iter().chain(&now).map(String::as_str).collect();
    let steps = &steps[steps.len().saturating_sub(MOST_STEPS)..];
    for (index, step) in steps.iter().enumerate() {
        letters.load_for(ui.ctx(), step);
        let color = if index + 1 == steps.len() { ink() } else { faded() };
        let (row, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), STEP), egui::Sense::hover());
        parts::text(ui, row.with_min_x(row.left() + LEFT), step, look::row(), color);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, *step));
    }
    for row in sight.pages.chunks(PRINTS) {
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            row.iter().for_each(|page| show_print(ui, page, letters, actions));
        });
    }
}

/// A clean page as a small picture, with the name of its website below. The one in which something
/// happens has a line in ink around it. A click shows the page itself.
fn show_print(
    ui: &mut Ui,
    page: &CleanPage,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let print = page.print;
    letters.load_for(ui.ctx(), &print.name);
    let size = vec2(COLUMNS as f32, ROWS as f32) * dots::DOT;
    let (rect, response) = ui.allocate_exact_size(size + vec2(0.0, STEP), egui::Sense::click());
    let picture = Rect::from_min_size(rect.min, size);
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(print.texture(ui.ctx()), picture, whole, Color32::WHITE);
    let is_wanted = response.hovered() || response.has_focus();
    let line = if print.is_at_work || is_wanted { ink() } else { faded() };
    ui.painter().rect_stroke(picture, 0.0, Stroke::new(LINE, line), StrokeKind::Outside);
    parts::text(ui, rect.with_min_y(picture.bottom()), &print.name, look::small(), line);
    let about = format!("See and use this page on {}. Nobody is signed in there.", print.name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &about));
    if response.on_hover_text(about).clicked() {
        actions.push(Action::Watch(Some(page.id)));
    }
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
