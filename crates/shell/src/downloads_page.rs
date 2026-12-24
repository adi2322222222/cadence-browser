//! The files that someone saved: one row for each, above the page and on a page of their own.

use std::time::Duration;

use egui::{
    Align, Button, CentralPanel, Frame, Key, Layout, Margin, Panel, RichText, ScrollArea, Sense,
    Ui, vec2,
};
use hedgewren_core::is_program;

use crate::chrome::Action;
use crate::dots;
use crate::downloads::{Downloads, Item, State, sender, short, size};
use crate::look::{self, LINE, faded, ink, shade};
use crate::parts::icon_button;

/// How wide the list is at most.
const PAGE: f32 = 760.0;
const EDGE: f32 = 24.0;

/// Shows the page with all files. Returns whether the person wants to close it.
pub fn show(
    root: &mut Ui,
    downloads: &Downloads,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) -> bool {
    let mut leaves = false;
    let width = (root.available_width() - 2.0 * EDGE).min(PAGE);
    let side = ((root.available_width() - width) / 2.0).max(0.0);
    let edges = Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 10 });
    let top = Panel::top("downloads title").frame(edges).show_separator_line(false);
    top.resizable(false).show(root, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(side);
            let size = vec2(width, 0.0);
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                ui.horizontal(|ui| {
                    ui.label(look::title("Downloads", 2.0).color(ink()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        leaves = icon_button(ui, "Close (Esc)", true, dots::CROSS).clicked();
                    });
                });
                ui.label(if downloads.items().is_empty() {
                    "Files that you save show up here. To save one, right-click a link or an \
                     image, or press Ctrl+S for the whole page."
                } else {
                    "Hedgewren forgets this list when you close it. The files stay."
                });
                ui.horizontal(|ui| {
                    if ui.button("Open the Downloads folder").clicked() {
                        actions.push(Action::OpenFolder);
                    }
                    let can_clear = downloads.items().iter().any(Item::is_finished);
                    if can_clear && ui.button("Clear the list").clicked() {
                        actions.push(Action::ClearFiles);
                    }
                });
            });
        });
    });

    CentralPanel::default().frame(Frame::NONE).show(root, |ui| {
        ScrollArea::vertical().id_salt("downloads").auto_shrink(false).show(ui, |ui| {
            // The latest one is what someone looks for.
            for (index, item) in downloads.items().iter().enumerate().rev() {
                letters.load_for(ui.ctx(), &item.name);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(side);
                    ui.allocate_ui_with_layout(
                        vec2(width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            show_file(ui, index, item, true, actions);
                            if item.is_new && item.is_finished() {
                                actions.push(Action::PutAwayFile(index));
                            }
                        },
                    );
                });
                ui.add_space(4.0);
            }
        });
    });
    leaves || root.input(|input| input.key_pressed(Key::Escape))
}

/// A row with text on the left and buttons on the right.
pub fn file_row(ui: &mut Ui, text: &[RichText], buttons: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            buttons(ui);
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for part in text {
                    ui.label(part.clone());
                }
            });
        });
    });
}

/// What became of a file, and what someone can do with it. `is_list` says whether this is the page
/// with all files, or the row above another page.
pub fn show_file(ui: &mut Ui, index: usize, item: &Item, is_list: bool, actions: &mut Vec<Action>) {
    let mut done = None;
    let state = match &item.state {
        State::Arriving(download) => {
            // Nothing else tells the window that more of the file is here.
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            let (_, length) = download.progress();
            match download.size() {
                Some(all) => {
                    done = Some(length as f32 / all.max(1) as f32);
                    format!("is arriving: {} of {}", size(length), size(all))
                }
                None => format!("is arriving: {} so far", size(length)),
            }
        }
        State::Moving => "is on its way to its folder.".to_owned(),
        State::Saved(_) if item.is_in_usual_place() => "is in your Downloads folder.".to_owned(),
        State::Saved(place) => {
            let folder = place.parent().and_then(|folder| folder.file_name());
            let folder = folder.map_or_else(|| "its place".into(), |name| name.to_string_lossy());
            format!("is in {}.", short(&folder))
        }
        State::Failed(why) => format!("isn't saved. {why}"),
    };
    let text = [look::heading(short(&item.name)), RichText::new(state).color(faded())];
    file_row(ui, &text, |ui| {
        if let State::Arriving(_) = item.state {
            if ui.button("Stop").clicked() {
                actions.push(Action::DropFile(index));
            }
            return;
        }
        if !item.is_finished() {
            return;
        }
        let (name, action) = if is_list {
            ("Remove from the list", Action::DropFile(index))
        } else {
            ("Hide", Action::PutAwayFile(index))
        };
        if icon_button(ui, name, true, dots::CROSS).clicked() {
            actions.push(action);
        }
        if let State::Saved(_) = item.state {
            if ui.button("Show in folder").clicked() {
                actions.push(Action::ShowFile(index));
            }
            // Someone who runs a program should have to go and look for it.
            if !is_program(&item.name) && ui.button("Open").clicked() {
                actions.push(Action::OpenFile(index));
            }
        } else if item.again.is_some() && ui.button("Try again").clicked() {
            actions.push(Action::TryFile(index));
        }
    });
    if is_list && let Some(sender) = sender(&item.address) {
        let from = format!("From {}", short(&sender));
        ui.label(RichText::new(from).font(look::small()).color(faded()));
    }
    if let Some(done) = done {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, shade());
        let done = rect.left() + rect.width() * done.clamp(0.0, 1.0);
        ui.painter().rect_filled(rect.with_max_x(done), 0.0, ink());
    }
}

/// Asks whether to keep a file that a website sent. `can_answer` says whether the person had time to
/// read the question.
pub fn show_offer(
    ui: &mut Ui,
    index: usize,
    offer: &hedgewren_engine::Download,
    can_answer: bool,
    actions: &mut Vec<Action>,
) {
    let sender = sender(&offer.address).unwrap_or_else(|| "This page".to_owned());
    let sender = short(&sender);
    let name = offer.name();
    let size = offer.size().map_or_else(String::new, |bytes| format!("({})", size(bytes)));
    let text = [
        RichText::new(format!("{sender} wants to give you the file")).color(faded()),
        look::heading(short(&name)),
        RichText::new(size).color(faded()),
    ];
    let is_program = is_program(&name);
    file_row(ui, &text, |ui| {
        let save = if is_program { "Save program" } else { "Save" };
        for (name, action) in [
            ("Don't save", Action::RefuseFile(index)),
            ("Save as…", Action::SaveFileAs(index)),
            (save, Action::SaveFile(index)),
        ] {
            if ui.add_enabled(can_answer, Button::new(name)).clicked() {
                actions.push(action);
            }
        }
    });
    if is_program {
        let warning = format!(
            "This is a program. Once you open it, it can do anything on this computer, so save it \
             only if you trust {sender}."
        );
        ui.label(RichText::new(warning).color(ink()));
        ui.add_space(4.0);
    }
}
