//! The parts that the window is made of. Everything new is put together from these, so that it looks
//! and works like the rest. `docs/DESIGN.md` says when to use which.

use egui::text::LayoutJob;
use egui::text_edit::TextEditState;
use egui::{
    Align, Button, Color32, FontId, Frame, Id, Key, Layout, Margin, Panel, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, WidgetType,
    pos2, vec2,
};

use crate::dots::{self, Icon};
use crate::look::{self, CARD, CONTROL, LINE, faded, ground, ink, paper, shade};
use crate::scenery::SMALL;

pub const ROW_HEIGHT: f32 = 32.0;
/// The size of a button that is only an icon.
pub const BUTTON: f32 = 32.0;
/// How far things in a side panel are from each other.
pub const GAP: f32 = 10.0;
const MARGIN: i8 = 18;
/// Three small pictures fit next to each other in a side panel.
const INSIDE: f32 = SMALL.x * 3.0 + GAP * 2.0;
/// The size of a box that can be ticked.
const BOX: f32 = 18.0;

/// Shows something next to the start page, with a title. Returns whether it stays open.
pub fn side_panel(root: &mut Ui, title: &'static str, contents: impl FnOnce(&mut Ui)) -> bool {
    let frame = Frame::new().fill(ground()).inner_margin(Margin { bottom: 0, ..MARGIN.into() });
    // There has to be room for the bar that scrolls.
    let width = (INSIDE + 2.0 * f32::from(MARGIN) + 6.0).min(root.available_width());
    let panel = Panel::right(title).frame(frame).show_separator_line(false);
    let mut stays = true;
    panel.resizable(false).exact_size(width).show(root, |ui| {
        ui.horizontal(|ui| {
            ui.label(look::title(title, 1.0).color(ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                stays = !icon_button(ui, "Close", true, dots::CROSS).clicked();
            });
        });
        ui.add_space(8.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(INSIDE);
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            contents(ui);
            ui.add_space(f32::from(MARGIN));
        });
    });
    stays
}

pub fn icon_button(ui: &mut Ui, name: &str, enabled: bool, icon: Icon) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, CONTROL, shade());
    }
    focus_ring(ui, &response, rect);
    let color = if enabled { ink() } else { faded().gamma_multiply(0.45) };
    dots::draw(ui.painter(), rect.center(), color, icon);
    response.on_hover_text(name)
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        let stroke = Stroke::new(LINE, ink());
        ui.painter().rect_stroke(rect, CONTROL, stroke, StrokeKind::Inside);
    }
}

/// A box that can be ticked, with what that means. Returns whether someone did.
pub fn check(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    let text = ui.painter().layout_no_wrap(label.to_owned(), look::body(), ink());
    let size = vec2(BOX + 10.0 + text.size().x, BOX.max(text.size().y));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *value, label));
    let middle = rect.left_center() + vec2(BOX / 2.0, 0.0);
    let place = Rect::from_center_size(middle, Vec2::splat(BOX));
    let line = Stroke::new(LINE, if *value || response.hovered() { ink() } else { faded() });
    let fill = if *value { ink() } else { paper() };
    ui.painter().rect(place, CONTROL, fill, line, StrokeKind::Inside);
    if *value {
        dots::draw(ui.painter(), middle, paper(), dots::TICK);
    }
    focus_ring(ui, &response, rect.expand(4.0));
    let corner = pos2(place.right() + 10.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(corner, text, ink());
    response.clicked()
}

/// A few words of which one is chosen.
pub fn segments<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, choices: &[(T, &str)]) {
    let width = (ui.available_width() - GAP * (choices.len() - 1) as f32) / choices.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.spacing_mut().button_padding.x = 4.0;
        for (choice, name) in choices {
            let is_chosen = choice == value;
            let (fill, color) = if is_chosen { (ink(), paper()) } else { (shade(), ink()) };
            let text = RichText::new(*name).font(look::row()).color(color);
            let button = Button::new(text).fill(fill).min_size(vec2(width, 32.0));
            let button = ui.add(button);
            button.widget_info(|| {
                WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, *name)
            });
            focus_ring(ui, &button, button.rect.expand(3.0));
            if button.clicked() {
                *value = *choice;
            }
        }
    });
}

/// One of several things to choose from, with what it means below its name. Returns whether someone
/// chose it.
pub fn option(ui: &mut Ui, is_chosen: bool, name: &str, meaning: &str) -> bool {
    let left = BOX + 10.0;
    let width = ui.available_width();
    let layout = |text: &str, font, color| {
        ui.painter().layout(text.to_owned(), font, color, (width - left).max(80.0))
    };
    let text = layout(name, look::bold(look::body()), ink());
    let meaning = layout(meaning, look::body(), ink());
    let size = vec2(width, text.size().y + 2.0 + meaning.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{name}. {}", meaning.text());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, &label));
    let middle = rect.left_top() + vec2(BOX / 2.0, text.size().y / 2.0);
    let place = Rect::from_center_size(middle, Vec2::splat(BOX));
    let line = Stroke::new(LINE, if is_chosen || response.hovered() { ink() } else { faded() });
    ui.painter().rect(place, BOX / 2.0, paper(), line, StrokeKind::Inside);
    if is_chosen {
        ui.painter().rect_filled(place.shrink(5.0), CONTROL, ink());
    }
    focus_ring(ui, &response, rect.expand(6.0));
    let below = rect.left_top() + vec2(left, text.size().y + 2.0);
    ui.painter().galley(rect.left_top() + vec2(left, 0.0), text, ink());
    ui.painter().galley(below, meaning, ink());
    response.clicked()
}

/// A button that deletes something. Because nobody can bring that back, it asks first, and `asks`
/// says whether it does now. Returns whether the person is sure.
pub fn deletes(ui: &mut Ui, asks: &mut bool, name: &str, question: &str) -> bool {
    if !*asks {
        *asks = ui.button(name).clicked();
        return false;
    }
    ui.label(question);
    let is_sure = ui.horizontal(|ui| {
        let is_sure = ui.button("Delete").clicked();
        *asks = !(ui.button("Keep").clicked() || is_sure);
        is_sure
    });
    is_sure.inner
}

/// The keys of a shortcut, as they are on a keyboard.
pub fn keys(ui: &mut Ui, names: &[&str]) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for name in names {
        let text = ui.painter().layout_no_wrap((*name).to_owned(), look::small(), ink());
        let size = vec2((text.size().x + 14.0).max(24.0), 24.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, CONTROL, shade());
        ui.painter().galley(rect.center() - text.size() / 2.0, text, ink());
    }
}

/// A field for a passphrase, with its name in front. Returns whether someone pressed Enter in it.
pub fn secret(ui: &mut Ui, name: &str, text: &mut String) -> bool {
    let room = ui.available_width();
    // In a narrow window, the name goes above the field.
    let is_wide = room >= 420.0;
    let layout =
        if is_wide { Layout::left_to_right(Align::Center) } else { Layout::top_down(Align::Min) };
    let size = vec2(room, if is_wide { ROW_HEIGHT + 4.0 } else { 0.0 });
    ui.allocate_ui_with_layout(size, layout, |ui| {
        let label = ui.label(name).id;
        if is_wide {
            ui.add_space((150.0 - ui.min_rect().width()).max(0.0));
        }
        let border = Stroke::new(LINE, faded());
        let frame = Frame::new().fill(paper()).stroke(border).corner_radius(CONTROL);
        let field = TextEdit::singleline(text)
            .id(Id::new(name))
            .password(true)
            .text_color(ink())
            .frame(frame.inner_margin(Margin::symmetric(10, 6)))
            .desired_width(280.0);
        let response = ui.add(field).labelled_by(label);
        response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
    })
    .inner
}

/// Wipes what someone typed into the field with this name. egui keeps its own copy, to undo typing.
pub fn forget_typing(ui: &Ui, name: &str) {
    ui.data_mut(|data| data.remove::<TextEditState>(Id::new(name)));
}

/// A small text on the scenery. Without something behind it, the dots would make it hard to read.
pub fn note(ui: &mut Ui, text: impl FnOnce(&mut Ui) -> egui::Response) {
    let frame = Frame::new().fill(ground()).corner_radius(CONTROL);
    frame.inner_margin(Margin::symmetric(10, 6)).show(ui, text);
}

/// A small button on the scenery, with an icon that is `room` wide behind its name. Returns whether
/// someone clicked it.
pub fn chip(ui: &mut Ui, name: &str, help: &str, icon: Icon, room: f32) -> bool {
    let font = look::small();
    let text = ui.painter().layout_no_wrap(name.to_owned(), font, ink());
    let size = text.size() + vec2(20.0 + room, 12.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{name}. {help}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let fill = if response.hovered() { shade() } else { ground() };
    ui.painter().rect_filled(rect, CONTROL, fill);
    focus_ring(ui, &response, rect);
    ui.painter().galley(rect.min + vec2(10.0, 6.0), text, ink());
    let center = pos2(rect.right() - 6.0 - room / 2.0, rect.center().y);
    dots::draw(ui.painter(), center, ink(), icon);
    response.on_hover_text(help).clicked()
}

/// A row that can be clicked. The one that stands for what the person sees is white.
pub fn row(ui: &mut Ui, is_front: bool, indent: f32) -> (Rect, Response) {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let rect = rect.with_min_x(rect.left() + indent);
    let fill = if is_front { Some(paper()) } else { response.hovered().then_some(shade()) };
    row_background(ui, &response, rect, fill);
    (rect, response)
}

pub fn row_background(ui: &Ui, response: &Response, rect: Rect, fill: Option<Color32>) {
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CARD, fill);
    }
    focus_ring(ui, response, rect);
}

/// Writes one line in the middle of the height of `place`, and returns where it ends.
pub fn text(ui: &Ui, place: Rect, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = place.width().max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = text.size();
    ui.painter().galley(pos2(place.left(), place.center().y - size.y / 2.0), text, color);
    place.left() + size.x
}

/// How wide this text is in one line.
pub fn width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, ink()).size().x
}
