//! Menus and messages that a page asks the browser to show.
//!
//! The text in them comes from the page, so each message says which site it is from.

use egui::ecolor::Hsva;
use egui::{
    Area, Button, Context, Frame, Id, Key, Modal, Order, Pos2, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, WidgetType, vec2,
};
use hedgewren_core::Url;
use hedgewren_engine::{
    ColorPicker, ContextMenu, ContextMenuAction, ContextMenuItem, Control, Page, RgbColor,
    SelectElement, SelectElementOption, SelectElementOptionOrOptgroup, SimpleDialog,
};

use crate::chrome::Action;
use crate::look::{self, LINE, faded, ink};
use crate::parts::field_menu;

/// Whether this is something that the browser draws itself. The computer has a window for files.
pub fn is_supported(control: &Control) -> bool {
    matches!(
        control,
        Control::SelectElement(_)
            | Control::SimpleDialog(_)
            | Control::ContextMenu(_)
            | Control::ColorPicker(_)
    )
}

/// Shows a menu or message, and gives it back if it is still open.
///
/// `site` is who it is from, and `origin` is the top left corner of the page.
pub fn show(
    ctx: &Context,
    control: Control,
    page: &Page,
    site: &str,
    origin: Pos2,
    actions: &mut Vec<Action>,
) -> Option<Control> {
    match control {
        Control::SelectElement(menu) => select(ctx, menu, origin).map(Control::SelectElement),
        Control::SimpleDialog(dialog) => message(ctx, dialog, site).map(Control::SimpleDialog),
        Control::ContextMenu(menu) => {
            context_menu(ctx, menu, page, origin, actions).map(Control::ContextMenu)
        }
        Control::ColorPicker(picker) => color(ctx, picker, origin).map(Control::ColorPicker),
        _ => None,
    }
}

fn context_menu(
    ctx: &Context,
    menu: ContextMenu,
    page: &Page,
    origin: Pos2,
    actions: &mut Vec<Action>,
) -> Option<ContextMenu> {
    let position = menu.position().min;
    let about = menu.element_info();
    let groups = groups(
        menu.items(),
        about.link_url.as_ref(),
        about.image_url.as_ref(),
        about.flags.is_empty(),
    );
    let mut choice = None;
    let open = menu_at(ctx, "context menu", origin, (position.x, position.y), |ui| {
        for (index, group) in groups.into_iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            for (name, is_enabled, what) in group {
                if menu_item(ui, name, is_enabled, false) {
                    choice = Some(what);
                }
            }
        }
    });
    match choice {
        None => open.then_some(menu),
        Some(Choice::Own(action)) => {
            // Servo hears that nobody chose anything.
            actions.push(action);
            None
        }
        Some(Choice::Servo(action)) => {
            // Without this, a new tab or a paste would count as something that nobody asked for.
            page.person_chose(action);
            menu.select(action);
            None
        }
    }
}

/// Who does what someone chose from the menu of a page.
#[derive(Debug, PartialEq)]
enum Choice {
    Servo(ContextMenuAction),
    Own(Action),
}

/// What is in the menu of a page: a name, whether it can be chosen, and what it does. What Servo
/// leaves out is next to what is about the same thing. `is_plain` says that there is nothing special
/// under the pointer.
fn groups<'a>(
    items: &'a [ContextMenuItem],
    link: Option<&Url>,
    image: Option<&Url>,
    is_plain: bool,
) -> Vec<Vec<(&'a str, bool, Choice)>> {
    let mut groups = vec![Vec::new()];
    for item in items {
        let ContextMenuItem::Item { label, action, enabled } = item else {
            groups.push(Vec::new());
            continue;
        };
        let is_about_text = matches!(
            action,
            ContextMenuAction::Cut | ContextMenuAction::Copy | ContextMenuAction::Paste
        );
        // Without a text there, these would only be in the way.
        if is_about_text && !enabled {
            continue;
        }
        let group = groups.last_mut().expect("there is always one");
        group.push((action_label(*action, label), *enabled, Choice::Servo(*action)));
        let mut add = |name, action| group.push((name, true, Choice::Own(action)));
        match (action, link, image) {
            (ContextMenuAction::OpenLinkInNewWebView, Some(link), _) => {
                add("Save link", Action::SaveLink(link.clone()));
            }
            (ContextMenuAction::OpenImageInNewView, _, Some(image)) => {
                add("Save image", Action::SaveImage(image.clone()));
                add("Copy image", Action::CopyImage(image.clone()));
            }
            _ => {}
        }
    }
    if is_plain {
        groups.push(vec![("Save page", true, Choice::Own(Action::SavePage))]);
    }
    groups.retain(|group| !group.is_empty());
    groups
}

/// Our words for what a menu item does, because Servo's own say "New View" for a tab.
fn action_label(action: ContextMenuAction, label: &str) -> &str {
    match action {
        ContextMenuAction::OpenLinkInNewWebView => "Open link in new tab",
        ContextMenuAction::OpenImageInNewView => "Open image in new tab",
        ContextMenuAction::CopyLink => "Copy link",
        ContextMenuAction::CopyImageLink => "Copy image link",
        ContextMenuAction::SelectAll => "Select all",
        _ => label,
    }
}

/// How many colours are next to each other for someone to choose from.
const HUES: u8 = 12;
/// How rich and how bright the colours in each row are. The first row is grey.
const ROWS: [(f32, f32); 6] =
    [(0.0, 0.0), (0.25, 1.0), (0.5, 1.0), (0.85, 0.95), (0.9, 0.65), (0.9, 0.35)];
const SWATCH: f32 = 20.0;

/// Lets the person choose a colour for a page, from a field of them or by its number.
fn color(ctx: &Context, mut picker: ColorPicker, origin: Pos2) -> Option<ColorPicker> {
    let place = picker.position();
    let id = Id::new("colour");
    let before = picker.current_color().unwrap_or(RgbColor { red: 0, green: 0, blue: 0 });
    let before = [before.red, before.green, before.blue];
    // What someone typed until now belongs to the picker that was on the screen a moment ago.
    let now = ctx.cumulative_pass_nr();
    let known = ctx.data(|data| data.get_temp::<(String, u64)>(id));
    let known = known.filter(|(_, pass)| now.saturating_sub(*pass) <= 2);
    let mut text = known.map_or_else(|| color_name(before), |(text, _)| text);
    let mut choice = None;
    let open = menu_at(ctx, "colour", origin, (place.min.x, place.max.y), |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(LINE);
        for row in ROWS {
            ui.spacing_mut().interact_size.y = SWATCH;
            ui.horizontal(|ui| {
                for column in 0..HUES {
                    let color = swatch(row, column);
                    if swatch_button(ui, color, color == before) {
                        choice = Some(color);
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let field = TextEdit::singleline(&mut text).text_color(ink()).desired_width(90.0);
            let field = ui.add(field);
            field_menu(ui, &field, &mut text, false);
            let typed = color_with_name(&text);
            let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let button = ui.add_enabled(typed.is_some(), Button::new("Use this colour"));
            if button.clicked() || is_entered {
                choice = choice.or(typed);
            }
        });
    });
    if let Some([red, green, blue]) = choice {
        picker.select(Some(RgbColor { red, green, blue }));
    } else if open {
        ctx.data_mut(|data| data.insert_temp(id, (text, now)));
        return Some(picker);
    }
    ctx.data_mut(|data| data.remove::<(String, u64)>(id));
    picker.submit();
    None
}

fn swatch_button(ui: &mut Ui, color: [u8; 3], is_chosen: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(SWATCH), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::ColorButton, true, is_chosen, color_name(color))
    });
    ui.painter().rect_filled(rect, 0.0, Hsva::from_srgb(color));
    if is_chosen || response.hovered() || response.has_focus() {
        let edge = Stroke::new(LINE, ink());
        ui.painter().rect_stroke(rect, 0.0, edge, StrokeKind::Outside);
    }
    response.clicked()
}

/// One of the colours to choose from.
fn swatch((richness, light): (f32, f32), column: u8) -> [u8; 3] {
    let step = f32::from(column);
    let light = if richness == 0.0 { step / f32::from(HUES - 1) } else { light };
    let hue = step / f32::from(HUES) * 6.0;
    [5.0, 3.0, 1.0].map(|part| {
        let turn = (part + hue) % 6.0;
        let missing = turn.min(4.0 - turn).clamp(0.0, 1.0);
        (255.0 * light * (1.0 - richness * missing)).round() as u8
    })
}

/// A colour the way websites write it.
fn color_name([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// Understands `#336699`, `#369`, and both without the first character.
fn color_with_name(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().trim_start_matches('#').chars().map(|digit| digit.to_digit(16));
    let digits = digits.collect::<Option<Vec<_>>>()?;
    let part = |high: u32, low: u32| (high * 16 + low) as u8;
    match digits[..] {
        [red, green, blue] => Some([part(red, red), part(green, green), part(blue, blue)]),
        [a, b, c, d, e, f] => Some([part(a, b), part(c, d), part(e, f)]),
        _ => None,
    }
}

fn select(ctx: &Context, mut menu: SelectElement, origin: Pos2) -> Option<SelectElement> {
    let place = menu.position();
    let several = menu.allow_select_multiple();
    let mut chosen = menu.selected_options();
    let before = chosen.clone();
    let mut done = false;
    let open = menu_at(ctx, "select", origin, (place.min.x, place.max.y), |ui| {
        let mut option = |ui: &mut Ui, option: &SelectElementOption| {
            let selected = chosen.contains(&option.id);
            if !menu_item(ui, &option.label, !option.is_disabled, selected) {
                return;
            }
            if several && selected {
                chosen.retain(|id| *id != option.id);
            } else if several {
                chosen.push(option.id);
            } else {
                chosen = vec![option.id];
                done = true;
            }
        };
        for item in menu.options() {
            match item {
                SelectElementOptionOrOptgroup::Option(item) => option(ui, item),
                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                    ui.label(RichText::new(label).small().color(faded()));
                    options.iter().for_each(|item| option(ui, item));
                }
            }
        }
    });
    if chosen != before {
        menu.select(chosen);
    }
    if open && !done {
        return Some(menu);
    }
    menu.submit();
    None
}

/// Shows a menu at a position in the page, in pixels. Returns whether it stays open.
fn menu_at(
    ctx: &Context,
    name: &str,
    origin: Pos2,
    (x, y): (i32, i32),
    contents: impl FnOnce(&mut Ui),
) -> bool {
    let position = origin + vec2(x as f32, y as f32) / ctx.pixels_per_point();
    let area = Area::new(Id::new(name)).order(Order::Foreground).fixed_pos(position);
    let modal = Modal::new(Id::new(name))
        .area(area)
        .backdrop_color(egui::Color32::TRANSPARENT)
        .frame(Frame::menu(&ctx.global_style()))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            // A long menu moves up from the bottom of the window, instead of getting shorter there.
            let height = ctx.content_rect().height() * 0.8;
            ui.set_max_height(height);
            ScrollArea::vertical().max_height(height).show(ui, contents);
        });
    let elsewhere = modal.backdrop_response.secondary_clicked();
    !modal.should_close() && !elsewhere
}

fn menu_item(ui: &mut Ui, label: &str, enabled: bool, selected: bool) -> bool {
    let button = Button::selectable(selected, label).min_size(vec2(180.0, 28.0));
    ui.add_enabled(enabled, button).clicked()
}

fn message(ctx: &Context, mut dialog: SimpleDialog, site: &str) -> Option<SimpleDialog> {
    let frame = Frame::popup(&ctx.global_style()).inner_margin(20);
    let modal = Modal::new(Id::new("message")).frame(frame).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(look::heading(format!("{site} says")));
        ui.add_space(4.0);
        let text = match &dialog {
            SimpleDialog::Alert(dialog) => dialog.message(),
            SimpleDialog::Confirm(dialog) => dialog.message(),
            SimpleDialog::Prompt(dialog) => dialog.message(),
        };
        ScrollArea::vertical().max_height(260.0).show(ui, |ui| ui.label(text));
        if let SimpleDialog::Prompt(dialog) = &mut dialog {
            let mut value = dialog.current_value().to_owned();
            let field = TextEdit::singleline(&mut value)
                .text_color(look::ink())
                .desired_width(f32::INFINITY);
            let field = ui.add(field);
            if field_menu(ui, &field, &mut value, false) || field.changed() {
                dialog.set_current_value(&value);
            }
        }
        ui.add_space(8.0);
        let has_cancel = !matches!(dialog, SimpleDialog::Alert(_));
        ui.horizontal(|ui| {
            let ok = ui.button("OK").clicked() || ui.input(|input| input.key_pressed(Key::Enter));
            let cancel = has_cancel && ui.button("Cancel").clicked();
            (ok, cancel)
        })
        .inner
    });
    let (ok, cancel) = modal.inner;
    if ok {
        match dialog {
            SimpleDialog::Alert(dialog) => dialog.confirm(),
            SimpleDialog::Confirm(dialog) => dialog.confirm(),
            SimpleDialog::Prompt(dialog) => dialog.confirm(),
        }
        return None;
    }
    // Dropping a message without an answer means "Cancel".
    (!cancel && !modal.should_close()).then_some(dialog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_can_be_typed() {
        assert_eq!(color_with_name(" #336699 "), Some([0x33, 0x66, 0x99]));
        assert_eq!(color_with_name("369"), Some([0x33, 0x66, 0x99]));
        assert_eq!(color_name([0x33, 0x06, 0x99]), "#330699");
        for text in ["", "#", "blue", "#1234", "#12345é"] {
            assert_eq!(color_with_name(text), None, "{text}");
        }
    }

    #[test]
    fn there_are_many_colours_to_choose_from() {
        let mut all: Vec<_> =
            ROWS.iter().flat_map(|&row| (0..HUES).map(move |hue| swatch(row, hue))).collect();
        assert!(all.contains(&[0, 0, 0]) && all.contains(&[255, 255, 255]));
        assert_eq!(all[36], [242, 36, 36], "red comes first");
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 72);
    }

    #[test]
    fn a_menu_has_only_what_makes_sense_there() {
        let item = |action, enabled| ContextMenuItem::Item {
            label: format!("{action:?}"),
            action,
            enabled,
        };
        let text = [
            ContextMenuItem::Separator,
            item(ContextMenuAction::Cut, false),
            item(ContextMenuAction::Paste, false),
            ContextMenuItem::Separator,
            item(ContextMenuAction::GoBack, false),
        ];
        let names = |items: &[ContextMenuItem], link: Option<&Url>, image, is_plain| {
            let groups = groups(items, link, image, is_plain);
            let names = groups.iter().map(|group| group.iter().map(|item| item.0.to_owned()));
            names.map(Iterator::collect::<Vec<_>>).collect::<Vec<_>>()
        };
        assert_eq!(names(&text, None, None, true), [["GoBack"], ["Save page"]]);

        let address = Url::parse("https://example.org/").unwrap();
        let mut about = vec![
            item(ContextMenuAction::OpenLinkInNewWebView, true),
            item(ContextMenuAction::OpenImageInNewView, true),
        ];
        about.extend(text);
        let both = names(&about, Some(&address), Some(&address), false);
        let first = [
            "Open link in new tab",
            "Save link",
            "Open image in new tab",
            "Save image",
            "Copy image",
        ];
        assert_eq!(both, [&first[..], &["GoBack"]]);
    }
}
