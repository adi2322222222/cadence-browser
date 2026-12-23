//! The choices for the look of the window, next to the start page, where they show at once.

use egui::{
    Align, Align2, Button, Color32, FontId, Frame, Layout, Margin, Panel, Pos2, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

use crate::chrome::{focus_ring, icon_button};
use crate::dots;
use crate::inks::{Inks, TONES};
use crate::look::{self, faded, ground, ink, paper, shade};
use crate::memory::{Light, Look, Memory, Picture, Side, Title};
use crate::scenery::{SCENES, SMALL, Scenery};

const COLUMNS: usize = 3;
const GAP: f32 = 10.0;
const MARGIN: i8 = 18;
/// The size of a box that can be ticked.
const BOX: f32 = 18.0;
/// How wide everything in the panel is.
const INSIDE: f32 = SMALL.x * COLUMNS as f32 + GAP * (COLUMNS - 1) as f32;

/// Returns whether the panel stays open.
pub fn show(root: &mut Ui, memory: &mut Memory, scenery: &mut Scenery) -> bool {
    let frame = Frame::new().fill(ground()).inner_margin(Margin { bottom: 0, ..MARGIN.into() });
    // There has to be room for the bar that scrolls.
    let width = (INSIDE + 2.0 * f32::from(MARGIN) + 6.0).min(root.available_width());
    let panel = Panel::right("customise").frame(frame).show_separator_line(false);
    let mut stays = true;
    let before = memory.contents().look.clone();
    let mut look = before.clone();
    panel.resizable(false).exact_size(width).show(root, |ui| {
        ui.horizontal(|ui| {
            ui.label(look::title("Customise", 1.0).color(ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                stays = !icon_button(ui, "Close", true, dots::CROSS).clicked();
            });
        });
        ui.add_space(8.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(INSIDE);
            choices(ui, &mut look, scenery);
        });
    });
    if look != before {
        memory.set_look(look);
        // What is left of the panel already has its old colours.
        root.ctx().request_repaint();
    }
    stays
}

fn choices(ui: &mut Ui, look: &mut Look, scenery: &mut Scenery) {
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    ui.label(look::heading("Picture"));
    let shown = scenery.scene(look);
    let places: Vec<_> = (0..SCENES.len()).map(Some).chain([None]).collect();
    for row in places.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            for scene in row {
                let name = scene.map_or("No picture", |scene| SCENES[scene].name);
                let (rect, response) = tile(ui, SMALL.y, *scene == shown, name);
                if let Some(scene) = *scene {
                    let (texture, part) = scenery.small(ui.ctx(), scene, look::colours());
                    ui.painter().image(texture, rect, part, Color32::WHITE);
                } else {
                    ui.painter().rect_filled(rect, 0.0, shade());
                    let font = FontId::proportional(12.5);
                    let center = rect.center();
                    ui.painter().text(center, Align2::CENTER_CENTER, "Nothing", font, ink());
                }
                if response.clicked() {
                    match *scene {
                        Some(scene) => {
                            let only_now = look.picture == Picture::Any;
                            *look = scenery.choose(look, scene, only_now);
                        }
                        None => look.picture = Picture::Nothing,
                    }
                    ui.ctx().request_repaint();
                }
            }
        });
    }
    let mut changes = look.picture == Picture::Any;
    if check(ui, &mut changes, "Another one every time") {
        let scene = scenery.scene(look).unwrap_or_default();
        *look = scenery.choose(look, scene, changes);
    }

    ui.add_space(8.0);
    ui.label(look::heading("Colours"));
    let current = scenery.inks(look);
    for row in Inks::ALL.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            for inks in row {
                let (rect, response) = tile(ui, 46.0, *inks == current, inks.name());
                swatch(ui, rect, *inks);
                if response.clicked() {
                    look.inks = Some(*inks);
                }
            }
        });
    }
    let mut follows = look.inks.is_none();
    if check(ui, &mut follows, "The ones that suit the picture") {
        look.inks = if follows { None } else { Some(current) };
    }

    ui.add_space(8.0);
    ui.label(look::heading("Light"));
    let light = [(Light::Day, "Day"), (Light::Night, "Night"), (Light::Computer, "Automatic")];
    segments(ui, &mut look.light, &light);

    ui.add_space(8.0);
    ui.label(look::heading("Above the address"));
    let title = [(Title::Name, "Name"), (Title::Time, "Time"), (Title::Nothing, "Nothing")];
    segments(ui, &mut look.title, &title);

    ui.add_space(8.0);
    ui.label(look::heading("Sidebar"));
    segments(ui, &mut look.side, &[(Side::Left, "Left"), (Side::Right, "Right")]);

    if *look != Look::default() {
        ui.add_space(8.0);
        if ui.button("Undo all changes").clicked() {
            *look = Look::default();
        }
    }
    ui.add_space(f32::from(MARGIN));
}

/// Something to choose that is drawn later. The one that counts has a line around it.
fn tile(ui: &mut Ui, height: f32, is_chosen: bool, name: &str) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(SMALL.x, height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, name));
    let line = if is_chosen {
        Some(Stroke::new(2.0, ink()))
    } else {
        (response.hovered() || response.has_focus()).then_some(Stroke::new(2.0, faded()))
    };
    if let Some(line) = line {
        ui.painter().rect_stroke(rect.expand(4.0), 4.0, line, StrokeKind::Inside);
    }
    (rect, response.on_hover_text(name))
}

/// The name of a set in its own colours, over the row of its inks.
fn swatch(ui: &Ui, rect: Rect, inks: Inks) {
    let colours = inks.colours(look::colours().is_night);
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, colours.ground);
    let font = FontId::proportional(12.5);
    let place = pos2(rect.left() + 8.0, rect.top() + 16.0);
    painter.text(place, Align2::LEFT_CENTER, inks.name(), font, colours.ink);
    let width = rect.width() / colours.dots.len() as f32;
    for (index, color) in colours.dots.iter().enumerate() {
        let left = rect.left() + width * index as f32;
        let corner = Pos2::new(left, rect.bottom() - 14.0);
        painter.rect_filled(Rect::from_min_size(corner, vec2(width, 14.0)), 0.0, *color);
    }
    debug_assert!(colours.dots.len() > TONES);
}

/// A box that can be ticked, with what that means. Returns whether someone did.
pub fn check(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(14.5), ink());
    let size = vec2(BOX + 10.0 + text.size().x, BOX.max(text.size().y));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *value, label));
    let middle = rect.left_center() + vec2(BOX / 2.0, 0.0);
    let place = Rect::from_center_size(middle, Vec2::splat(BOX));
    let line = Stroke::new(2.0, if *value || response.hovered() { ink() } else { faded() });
    let fill = if *value { ink() } else { paper() };
    ui.painter().rect(place, 4.0, fill, line, StrokeKind::Inside);
    if *value {
        dots::draw(ui.painter(), middle, paper(), dots::TICK);
    }
    focus_ring(ui, &response, rect.expand(4.0));
    let corner = pos2(place.right() + 10.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(corner, text, ink());
    response.clicked()
}

/// A few words of which one is chosen.
fn segments<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, choices: &[(T, &str)]) {
    let width = (INSIDE - GAP * (choices.len() - 1) as f32) / choices.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding.x = 4.0;
        for (choice, name) in choices {
            let is_chosen = choice == value;
            let (fill, color) = if is_chosen { (ink(), paper()) } else { (shade(), ink()) };
            let text = RichText::new(*name).size(13.5).color(color);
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
