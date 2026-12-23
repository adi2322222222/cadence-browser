//! Menus and messages that a page asks the browser to show.
//!
//! The text in them comes from the page, so each message says which site it is from.

use egui::{
    Area, Button, Context, Frame, Id, Key, Modal, Order, Pos2, RichText, ScrollArea, TextEdit, Ui,
    vec2,
};
use hedgewren_engine::{
    ContextMenu, ContextMenuAction, ContextMenuItem, Control, Page, SelectElement,
    SelectElementOption, SelectElementOptionOrOptgroup, SimpleDialog,
};

use crate::look::{self, faded};

/// Whether we can show this. The rest, such as choosing a file, is refused for now.
pub fn is_supported(control: &Control) -> bool {
    matches!(
        control,
        Control::SelectElement(_) | Control::SimpleDialog(_) | Control::ContextMenu(_)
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
) -> Option<Control> {
    match control {
        Control::SelectElement(menu) => select(ctx, menu, origin).map(Control::SelectElement),
        Control::SimpleDialog(dialog) => message(ctx, dialog, site).map(Control::SimpleDialog),
        Control::ContextMenu(menu) => {
            context_menu(ctx, menu, page, origin).map(Control::ContextMenu)
        }
        _ => None,
    }
}

fn context_menu(
    ctx: &Context,
    menu: ContextMenu,
    page: &Page,
    origin: Pos2,
) -> Option<ContextMenu> {
    let position = menu.position().min;
    let mut choice = None;
    let open = menu_at(ctx, "context menu", origin, (position.x, position.y), |ui| {
        for item in menu.items() {
            match item {
                ContextMenuItem::Separator => {
                    ui.separator();
                }
                ContextMenuItem::Item { label, action, enabled } => {
                    if menu_item(ui, action_label(*action, label), *enabled, false) {
                        choice = Some(*action);
                    }
                }
            }
        }
    });
    if let Some(action) = choice {
        // Without this, a new tab or a paste would count as something that nobody asked for.
        page.person_chose(action);
        menu.select(action);
        return None;
    }
    open.then_some(menu)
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
            ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.5).show(ui, contents);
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
        ui.label(RichText::new(format!("{site} says")).family(look::strong()));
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
            if ui.add(field).changed() {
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
