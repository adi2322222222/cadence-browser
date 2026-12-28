//! The parts that the window is made of. Everything new is put together from these, so that it looks
//! and works like the rest. `docs/DESIGN.md` says when to use which.

use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::text_edit::TextEditState;
use egui::{
    Align, Button, Color32, Context, FontId, Frame, Id, Key, Layout, Margin, Panel, Popup,
    PopupCloseBehavior, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    Ui, Vec2, WidgetInfo, WidgetType, pos2, style::ScrollAnimation, vec2,
};
use hedgewren_engine::copied_text;

use crate::dots::{self, Icon};
use crate::look::{self, CARD, CONTROL, LINE, faded, ground, ink, paper, picked, resting, shade};
use crate::motion;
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
    if let Some(fill) = touched(&response, shade()).filter(|_| enabled) {
        ui.painter().rect_filled(rect, CONTROL, fill);
    }
    focus_ring(ui, &response, rect);
    let color = if enabled { ink() } else { resting() };
    dots::draw(ui.painter(), rect.center(), color, icon);
    response.on_hover_text(name)
}

/// What is behind something that is under the pointer or pressed. `hovered` is the ink for the first.
pub fn touched(response: &Response, hovered: Color32) -> Option<Color32> {
    if response.is_pointer_button_down_on() {
        Some(if hovered == picked() { paper() } else { picked() })
    } else {
        response.hovered().then_some(hovered)
    }
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        let stroke = Stroke::new(LINE, ink());
        ui.painter().rect_stroke(rect, CONTROL, stroke, StrokeKind::Inside);
    }
}

/// What someone looks for on a page of the settings, by the words that are next to it there.
#[derive(Clone)]
struct Sought {
    name: String,
    /// How often it was drawn since the page scrolls to it.
    drawn: u8,
}

/// A page that scrolls gets to its place only one or two drawings later.
const SETTLED: u8 = 3;

/// Lets the page that is drawn next go to the part with this name, and point it out.
pub fn seek(ctx: &Context, name: &str) {
    let sought = Sought { name: name.to_owned(), drawn: 0 };
    ctx.data_mut(|data| data.insert_temp(Id::NULL, sought));
}

/// Forgets what someone looked for, if the page doesn't have it at the moment. Call it after the
/// page is drawn.
pub fn stop_seeking(ctx: &Context) {
    ctx.data_mut(|data| {
        if data.get_temp::<Sought>(Id::NULL).is_some_and(|sought| sought.drawn == 0) {
            data.remove::<Sought>(Id::NULL);
        }
    });
}

/// Says that the part with this name is at `area`. If someone looks for it, the page scrolls there.
pub fn is_here(ui: &Ui, name: &str, area: Rect) {
    #[cfg(test)]
    ui.data_mut(|data| data.get_temp_mut_or_default::<Vec<String>>(Id::NULL).push(name.to_owned()));
    let sought = ui.data(|data| data.get_temp::<Sought>(Id::NULL));
    let Some(sought) = sought.filter(|sought| sought.name == name) else { return };
    if sought.drawn == SETTLED {
        ui.data_mut(|data| data.remove::<Sought>(Id::NULL));
        motion::point_out(ui.ctx(), area.expand2(vec2(6.0, 4.0)).intersect(ui.clip_rect()));
        return;
    }
    if sought.drawn == 0 {
        ui.scroll_to_rect_animation(area, Some(Align::Center), ScrollAnimation::none());
    }
    ui.data_mut(|data| data.insert_temp(Id::NULL, Sought { drawn: sought.drawn + 1, ..sought }));
    ui.ctx().request_repaint();
}

/// The name of what is below it on a page. Someone can look for it.
pub fn heading(ui: &mut Ui, text: impl Into<String>) {
    let text = text.into();
    let area = ui.label(look::heading(&text)).rect;
    // The words alone are so short that nobody would see where they are.
    is_here(ui, &text, area.with_max_x(ui.max_rect().right()));
}

/// The ground of a box or a circle that someone can choose.
fn choice_ground(response: &Response) -> Color32 {
    if response.is_pointer_button_down_on() { picked() } else { paper() }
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
    let fill = if *value { ink() } else { choice_ground(&response) };
    ui.painter().rect(place, CONTROL, fill, line, StrokeKind::Inside);
    if *value {
        dots::draw(ui.painter(), middle, choice_ground(&response), dots::TICK);
    }
    focus_ring(ui, &response, rect.expand(4.0));
    is_here(ui, label, rect);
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
            let color = if is_chosen { paper() } else { ink() };
            let text = RichText::new(*name).font(look::row()).color(color);
            let button = Button::new(text).min_size(vec2(width, 32.0));
            let button = ui.scope(|ui| {
                let widgets = &mut ui.visuals_mut().widgets;
                for look in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
                    // The one that is chosen has nothing more to answer.
                    if is_chosen {
                        look.weak_bg_fill = ink();
                    }
                }
                ui.add(button)
            });
            let button = button.inner;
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
    ui.painter().rect(place, BOX / 2.0, choice_ground(&response), line, StrokeKind::Inside);
    if is_chosen {
        ui.painter().rect_filled(place.shrink(5.0), CONTROL, ink());
    }
    focus_ring(ui, &response, rect.expand(6.0));
    is_here(ui, name, rect);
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
    named_field(ui, name, text, "", true)
}

/// A field with its name in front, and an example of what belongs there. Returns whether someone
/// pressed Enter in it.
pub fn field(ui: &mut Ui, name: &str, text: &mut String, example: &str) -> bool {
    named_field(ui, name, text, example, false)
}

fn named_field(ui: &mut Ui, name: &str, text: &mut String, example: &str, is_secret: bool) -> bool {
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
            .password(is_secret)
            .hint_text(RichText::new(example).color(faded()))
            .text_color(ink())
            .frame(frame.inner_margin(Margin::symmetric(10, 6)))
            .desired_width(280.0);
        let response = ui.add(field).labelled_by(label);
        field_menu(ui, &response, text, is_secret);
        response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
    })
    .inner
}

/// What opens next to a button, to explain something and to change it.
pub fn popup<'a>(button: &'a Response, ui: &Ui) -> Popup<'a> {
    Popup::from_toggle_button_response(button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(Frame::popup(ui.style()).inner_margin(14))
        .gap(6.0)
        .width(320.0)
}

/// The look of every menu.
pub fn menu<'a>(popup: Popup<'a>, ui: &Ui) -> Popup<'a> {
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .layout(Layout::top_down(Align::Min))
        .style(egui::style::StyleModifier::default())
        .frame(Frame::popup(ui.style()).inner_margin(12))
        .width(250.0)
}

/// Something to do in a menu, with its shortcut. Returns whether someone chose it, which closes the
/// menu.
pub fn menu_item(ui: &mut Ui, name: &str, shortcut: &str, enabled: bool) -> bool {
    let shortcut = RichText::new(shortcut).font(look::small()).color(faded());
    let button = Button::selectable(false, name).shortcut_text(shortcut);
    let size = vec2(ui.available_width(), 28.0);
    let is_chosen = ui.add_enabled(enabled, button.min_size(size)).clicked();
    if is_chosen {
        ui.close();
    }
    is_chosen
}

/// The menu of a field in which someone types. Returns whether they changed the text with it. What is
/// in a secret field can't be copied.
pub fn field_menu(ui: &Ui, field: &Response, text: &mut String, is_secret: bool) -> bool {
    keep_selection(ui, field);
    let mut chosen = None;
    menu(Popup::context_menu(field), ui).width(180.0).show(|ui| {
        let has_text = !text.is_empty();
        for (name, keys, enabled) in [
            ("Cut", "Ctrl+X", has_text && !is_secret),
            ("Copy", "Ctrl+C", has_text && !is_secret),
            ("Paste", "Ctrl+V", true),
            ("Select all", "Ctrl+A", has_text),
        ] {
            if menu_item(ui, name, keys, enabled) {
                chosen = Some(name);
            }
        }
    });
    let Some(chosen) = chosen else { return false };
    let mut state = TextEditState::load(ui.ctx(), field.id).unwrap_or_default();
    let letters: Vec<char> = text.chars().collect();
    let all = 0..letters.len();
    let selected = state.cursor.char_range().map(|range| {
        let [first, last] = range.sorted_cursors();
        first.index.0.min(all.end)..last.index.0.min(all.end)
    });
    let selected = selected.unwrap_or(all.end..all.end);
    // Without a selection, copying is about everything.
    let part = if selected.is_empty() { all.clone() } else { selected.clone() };
    let mut put = |part: std::ops::Range<usize>, new: &str| {
        let [start, end] = [&letters[..part.start], &letters[part.end..]];
        *text = start.iter().chain(&new.chars().collect::<Vec<_>>()).chain(end).collect();
        let place = CCursor::new(part.start + new.chars().count());
        state.cursor.set_char_range(Some(CCursorRange::one(place)));
    };
    let changed = match chosen {
        "Paste" => {
            // A field has only one line.
            let new = copied_text().unwrap_or_default().replace(['\r', '\n'], " ");
            put(selected, new.trim_end());
            true
        }
        "Select all" => {
            let everything = CCursorRange::two(CCursor::new(0), CCursor::new(all.end));
            state.cursor.set_char_range(Some(everything));
            false
        }
        _ => {
            ui.ctx().copy_text(letters[part.clone()].iter().collect());
            let is_cut = chosen == "Cut";
            if is_cut {
                put(part, "");
            }
            is_cut
        }
    };
    state.store(ui.ctx(), field.id);
    field.request_focus();
    ui.ctx().request_repaint();
    changed
}

/// Lets a field keep what is selected while someone opens its menu. egui would move the cursor.
fn keep_selection(ui: &Ui, field: &Response) {
    let place = field.id.with("selection");
    let Some(mut state) = TextEditState::load(ui.ctx(), field.id) else { return };
    let is_opening = field.hovered() && ui.input(|input| input.pointer.secondary_down());
    if !is_opening {
        ui.data_mut(|data| data.insert_temp(place, state.cursor.char_range()));
        return;
    }
    let before = ui.data(|data| data.get_temp::<Option<CCursorRange>>(place)).flatten();
    if let Some(before) = before.filter(|range| !range.is_empty()) {
        state.cursor.set_char_range(Some(before));
        state.store(ui.ctx(), field.id);
    }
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
    let fill = touched(&response, shade()).unwrap_or(ground());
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
    let fill = if is_front { Some(paper()) } else { touched(&response, shade()) };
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
