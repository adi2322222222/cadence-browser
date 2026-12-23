//! The side of the window: the websites that someone opened last, what they keep in this space, and
//! the open tabs.

use std::sync::Arc;

use egui::emath::GuiRounding;
use egui::{
    Align, Align2, Color32, DragAndDrop, Frame, Id, Key, LayerId, Margin, Order, Panel, Popup,
    PopupCloseBehavior, Pos2, Rect, Response, ScrollArea, Sense, SetOpenCommand, Shape, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::{Tabs, Url, site};

use crate::chrome::{Action, AddressField, Sources, select_everything, side_controls};
use crate::dots::{self, draw};
use crate::icon::Icon;
use crate::look::{self, CARD, CONTROL, LINE, faded, ground, ink, paper, picked, shade};
use crate::memory::{Bookmark, Contents, Folder, Kept, Memory, Side, Space};
use crate::mode::Mode;
use crate::parts::{ROW_HEIGHT, focus_ring, icon_button, row, row_background, text, width};
use crate::recent::{Recent, Site};
use crate::tab::Tab;
use crate::updates::Updates;

const WIDTH: f32 = 240.0;
const WIDTHS: std::ops::RangeInclusive<f32> = 180.0..=360.0;
/// The sidebar hides by itself if the page would get less than this.
const ROOM_FOR_PAGE: f32 = 460.0;
/// In a lower one, everything scrolls together. Otherwise there would be no room for the tabs.
const LOW: f32 = 380.0;
const TILES_PER_ROW: usize = 3;
const TILE_HEIGHT: f32 = 44.0;
const GAP: f32 = 6.0;
/// Between rows that belong together.
const ROW_GAP: f32 = 2.0;
const ICON: f32 = 18.0;
/// How much further in the pages of a folio are.
const INDENT: f32 = 14.0;

#[derive(Default)]
pub struct Sidebar {
    /// What the person chose, if that isn't what the width of the window would decide.
    shown: Option<bool>,
    /// The name that someone is typing, and the field it is in.
    typing: Option<(Id, String)>,
    /// What needs a name the next time the window is drawn.
    asks_for_name: Option<Nameless>,
    /// What the browser itself shows in front, if that isn't a page.
    pub front: Option<&'static str>,
    /// The tab in front and the number of tabs, when the list last scrolled there.
    scrolled_to: Option<(usize, usize)>,
}

/// Something that someone just made.
#[derive(PartialEq)]
enum Nameless {
    Space,
    /// Until someone gives it another name, it has this one.
    Folder(String),
}

/// What the sidebar shows, and what the person asks for with it.
struct Parts<'a> {
    space: &'a Space,
    spaces: &'a [Space],
    tabs: &'a Tabs<Tab>,
    memory: &'a mut Memory,
    letters: &'a mut look::MoreLetters,
    actions: &'a mut Vec<Action>,
}

/// A page on its way to a folio, and the tab that it is in.
#[derive(Clone)]
struct Carried {
    page: Kept,
    tab: Option<usize>,
}

/// A row for a page, whether or not it is open.
struct PageRow<'a> {
    name: &'a str,
    icon: Option<&'a Icon>,
    address: Option<&'a Url>,
    color: Color32,
    indent: f32,
    is_front: bool,
    can_close: bool,
}

impl Sidebar {
    pub fn is_shown(&self, window_width: f32) -> bool {
        self.shown.unwrap_or(window_width >= WIDTH + ROOM_FOR_PAGE)
    }

    pub fn toggle(&mut self, window_width: f32) {
        let wanted = !self.is_shown(window_width);
        self.shown = None;
        if self.is_shown(window_width) != wanted {
            self.shown = Some(wanted);
        }
    }

    pub fn ask_for_name(&mut self) {
        self.asks_for_name = Some(Nameless::Space);
    }

    #[expect(clippy::too_many_arguments, reason = "each one is a different part of the window")]
    pub fn show(
        &mut self,
        root: &mut Ui,
        tabs: &Tabs<Tab>,
        memory: &mut Memory,
        sources: &Sources,
        address: &mut AddressField,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let frame = Frame::new().fill(ground()).inner_margin(Margin::symmetric(10, 8));
        // Leave at least half of a narrow window to the page.
        let most = root.ctx().content_rect().width() / 2.0;
        let widths = *WIDTHS.start()..=most.clamp(*WIDTHS.start(), *WIDTHS.end());
        let panel = match memory.contents().look.side {
            Side::Left => Panel::left("sidebar"),
            Side::Right => Panel::right("sidebar on the right"),
        };
        let panel = panel.frame(frame).show_separator_line(false);
        panel.resizable(true).default_size(WIDTH).size_range(widths).show(root, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            let spaces = memory.contents().spaces().to_vec();
            // Right after someone unlocked the file, the tabs can be in a space that isn't there.
            let space = spaces.iter().find(|space| space.id == tabs.space()).unwrap_or(&spaces[0]);
            let recent = sources.keeper.recent();
            let parts = &mut Parts { space, spaces: &spaces, tabs, memory, letters, actions };

            let bottom = Panel::bottom("spaces").frame(Frame::NONE).show_separator_line(false);
            bottom.resizable(false).show(ui, |ui| {
                update_button(ui, sources.updates, parts.actions);
                self.bottom_row(ui, parts);
            });
            if let Some(tab) = tabs.front().filter(|_| address.is_in_sidebar) {
                side_controls(ui, address, tab, space.id, parts.memory, parts.actions);
            }
            let is_low = ui.available_height() < LOW;
            if !is_low {
                self.recent(ui, &recent, parts);
            }
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if is_low {
                    self.recent(ui, &recent, parts);
                }
                self.kept(ui, parts);
                let line = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
                ui.painter().hline(line.0.x_range(), line.0.center().y, Stroke::new(1.0, shade()));
                self.tabs(ui, parts);
            });
        });
        show_carried(root);
    }

    /// The websites that someone opened last. A place without one shows that something goes there,
    /// and keeps everything below from moving when the first one comes.
    fn recent(&mut self, ui: &mut Ui, recent: &Recent, parts: &mut Parts) {
        if parts.memory.contents().look.hides_recent {
            return;
        }
        let sites = recent.sites();
        let gaps = GAP * (TILES_PER_ROW - 1) as f32;
        let width = (ui.available_width() - gaps) / TILES_PER_ROW as f32;
        // egui rounds up otherwise, and a row that is too wide makes the whole sidebar wider.
        let size = vec2(width.floor_ui(), TILE_HEIGHT);
        for row in 0..sites.len().div_ceil(TILES_PER_ROW).max(1) {
            ui.horizontal(|ui| {
                for place in 0..TILES_PER_ROW {
                    if let Some(site) = sites.get(row * TILES_PER_ROW + place) {
                        self.recent_site(ui, size, site, parts);
                    } else {
                        let (rect, empty) = ui.allocate_exact_size(size, Sense::hover());
                        dots::veil(ui.painter(), rect, shade());
                        empty.on_hover_text("The websites that you open show up here.");
                    }
                }
            });
        }
        ui.add_space(4.0);
    }

    fn recent_site(&mut self, ui: &mut Ui, size: Vec2, recent: &Site, parts: &mut Parts) {
        let Site { address, title, .. } = recent;
        let host = address.host_str().unwrap_or_default();
        let (rect, tile) = ui.allocate_exact_size(size, Sense::click_and_drag());
        tile.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, host));
        row_background(ui, &tile, rect, Some(if tile.hovered() { paper() } else { shade() }));
        icon(ui, rect.center(), recent.icon.as_ref(), site(address));

        let name = if title.is_empty() { host } else { title };
        let page =
            || Kept { name: name.to_owned(), address: address.clone(), icon: recent.icon.clone() };
        carry(&tile, || Carried { page: page(), tab: None });
        menu(Popup::context_menu(&tile), ui).show(|ui| {
            ui.label(look::heading(host));
            if let Some(folder) = self.places(ui, address, None, parts) {
                parts.actions.push(Action::Keep { page: page(), folder, tab: None });
                ui.close();
            }
            ui.separator();
            if ui.button("Remove this icon").clicked() {
                parts.actions.push(Action::ForgetRecent(address.clone()));
                ui.close();
            }
        });
        if tile.clicked() {
            parts.actions.push(Action::OpenRecent(address.clone()));
        } else if tile.middle_clicked() {
            parts.actions.push(Action::OpenInNewTab(address.clone()));
        }
        parts.letters.load_for(ui.ctx(), name);
        tile.on_hover_text(if name == host { name.to_owned() } else { format!("{name}\n{host}") });
    }

    /// The name of the space, with its bookmarks and folios.
    fn kept(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let space = parts.space.id;
        let bookmarks: Vec<_> = parts.memory.contents().bookmarks_in(space).cloned().collect();
        let folders: Vec<_> = parts.memory.contents().folders(space).cloned().collect();

        let area = ui.scope(|ui| {
            self.title(ui, parts);
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            for bookmark in bookmarks.iter().filter(|bookmark| bookmark.folder.is_empty()) {
                self.bookmark(ui, bookmark, parts);
            }
            if bookmarks.is_empty() && folders.is_empty() && parts.memory.is_open() {
                hint(
                    ui,
                    8.0,
                    match parts.memory.mode() {
                        Mode::CleanSlate => "Ctrl+D keeps a page until you close.",
                        _ => "Ctrl+D keeps a page here.",
                    },
                );
            }
        });
        take_in(ui, area.response.rect, "", parts.actions);

        for folder in &folders {
            let area = ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = ROW_GAP;
                self.folder(ui, folder, parts);
                let pages = bookmarks.iter().filter(|bookmark| bookmark.folder == folder.name);
                for bookmark in pages.clone() {
                    // Nobody should wonder where the page is that they see.
                    let is_front = tab_of(parts.tabs, bookmark) == Some(parts.tabs.front_index());
                    if folder.is_open || is_front {
                        self.bookmark(ui, bookmark, parts);
                    }
                }
                if folder.is_open && pages.count() == 0 {
                    hint(ui, 34.0, "Drag a tab here.");
                }
            });
            take_in(ui, area.response.rect, &folder.name, parts.actions);
        }
    }

    /// The name of the space, which opens a menu for it, and the button for a new folio.
    fn title(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let Parts { space, spaces, memory, letters, .. } = parts;
        let is_open = memory.is_open();
        ui.horizontal(|ui| {
            let size = vec2(ui.available_width() - ROW_HEIGHT - GAP, ROW_HEIGHT);
            let sense = if is_open { Sense::click() } else { Sense::hover() };
            let (rect, title) = ui.allocate_exact_size(size, sense);
            let name = format!("Space {}", space.name);
            title.widget_info(|| WidgetInfo::labeled(WidgetType::Button, is_open, &name));
            row_background(ui, &title, rect, title.hovered().then_some(shade()));
            letters.load_for(ui.ctx(), &space.name);
            let place = rect.shrink2(vec2(8.0, 0.0));
            text(ui, place, &space.name, look::bold(look::row()), faded());

            let help = "New folio, to keep pages together";
            if icon_button(ui, help, is_open, dots::NEW_FOLDER).clicked() {
                self.asks_for_name = memory.add_folder(space.id).map(Nameless::Folder);
                ui.ctx().request_repaint();
            }
            if !is_open {
                return;
            }
            let mut popup = menu(Popup::from_toggle_button_response(&title), ui);
            if self.asks_for_name.take_if(|what| *what == Nameless::Space).is_some() {
                popup = popup.open_memory(SetOpenCommand::Bool(true));
            }
            popup.show(|ui| {
                let field = Id::new(("space name", space.id));
                if let Some(name) = self.name_field(ui, field, "Name of this space", &space.name)
                    && !name.trim().is_empty()
                {
                    memory.rename_space(space.id, &name);
                }
                if let Some(next) = spaces.iter().find(|other| other.id != space.id) {
                    ui.separator();
                    if ui.button("Remove this space").clicked() {
                        memory.remove_space(space.id);
                        ui.close();
                    }
                    ui.label(format!("Its tabs, bookmarks and folios go to {}.", next.name));
                }
            });
        });
    }

    /// The row for a bookmark. While it is open, this is also the row for its tab.
    fn bookmark(&mut self, ui: &mut Ui, bookmark: &Bookmark, parts: &mut Parts) {
        let Bookmark { address, folder, .. } = bookmark;
        let name = name(bookmark);
        parts.letters.load_for(ui.ctx(), name);
        let index = tab_of(parts.tabs, bookmark);
        let tab = index.and_then(|index| parts.tabs.get(index));
        let is_front = index == Some(parts.tabs.front_index());
        let page = PageRow {
            name,
            icon: tab.and_then(Tab::icon).or(bookmark.icon.as_ref()),
            address: Some(address),
            color: if tab.is_some_and(|tab| !tab.is_loading()) { ink() } else { faded() },
            indent: if folder.is_empty() { 0.0 } else { INDENT },
            is_front,
            can_close: tab.is_some(),
        };
        let (response, closes) = page.show(ui);
        response.widget_info(|| WidgetInfo::selected(WidgetType::Link, true, is_front, name));
        self.scroll_to_front(&response, is_front, parts.tabs);
        carry(&response, || {
            let icon = bookmark.icon.clone();
            let page = Kept { name: name.to_owned(), address: address.clone(), icon };
            Carried { page, tab: index }
        });

        menu(Popup::context_menu(&response), ui).show(|ui| {
            ui.label(look::heading(name));
            if let Some(folder) = self.places(ui, address, Some(folder), parts) {
                let page = Kept { name: String::new(), address: address.clone(), icon: None };
                parts.actions.push(Action::Keep { page, folder, tab: index });
                ui.close();
            }
            ui.separator();
            if let Some(index) = index
                && ui.button("Close the tab").clicked()
            {
                parts.actions.push(Action::CloseTab(index));
                ui.close();
            }
            if ui.button("Remove bookmark").clicked() {
                parts.memory.toggle_bookmark(parts.space.id, "", address, None);
                ui.close();
            }
        });
        if let Some(index) = index.filter(|_| closes) {
            parts.actions.push(Action::CloseTab(index));
        } else if response.clicked() {
            parts.actions.push(Action::OpenBookmark(address.clone()));
        } else if response.middle_clicked() {
            parts.actions.push(match index {
                Some(index) => Action::CloseTab(index),
                None => Action::OpenInNewTab(address.clone()),
            });
        }
        response.on_hover_text(match tab.map(Tab::label) {
            Some(label) if label != name => format!("{name}\n{label}"),
            _ => format!("{name}\n{address}"),
        });
    }

    /// Where someone can keep a page. `current` is the folder that it is in, if it is a bookmark.
    /// Returns the folder that they chose.
    fn places(
        &mut self,
        ui: &mut Ui,
        address: &Url,
        current: Option<&str>,
        parts: &mut Parts,
    ) -> Option<String> {
        if !parts.memory.is_open() {
            return None;
        }
        let Parts { space, memory, letters, .. } = parts;
        let mut chosen = None;
        let folders = memory.contents().folders(space.id).map(|folder| folder.name.as_str());
        for folder in [""].into_iter().chain(folders).filter(|folder| Some(*folder) != current) {
            let label = match (current, folder) {
                (None, "") => format!("Keep in {}", space.name),
                (None, folder) => format!("Keep in {folder}"),
                (Some(current), "") => format!("Take out of {current}"),
                (Some(_), folder) => format!("Move to {folder}"),
            };
            letters.load_for(ui.ctx(), &label);
            if ui.button(label).clicked() {
                chosen = Some(folder.to_owned());
            }
        }
        let field = Id::new(("new folder", space.id, address.as_str()));
        let title = if current.is_some() { "Move to a new folio" } else { "Keep in a new folio" };
        let new = self.name_field(ui, field, title, "");
        chosen.or(new.filter(|name| !name.trim().is_empty()))
    }

    fn folder(&mut self, ui: &mut Ui, folder: &Folder, parts: &mut Parts) {
        let Folder { name, is_open, .. } = folder;
        let Parts { space, memory, letters, .. } = parts;
        letters.load_for(ui.ctx(), name);
        let (rect, row) = row(ui, false, 0.0);
        row.widget_info(|| {
            WidgetInfo::selected(WidgetType::CollapsingHeader, true, *is_open, name)
        });
        let (front, line) = if *is_open {
            (dots::OPEN_FOLDER_FRONT, dots::OPEN_FOLDER)
        } else {
            (dots::FOLDER_FRONT, dots::FOLDER)
        };
        let center = pos2(rect.left() + 18.0, rect.center().y);
        draw(ui.painter(), center, picked(), front);
        draw(ui.painter(), center, ink(), line);
        let place = rect.with_min_x(rect.left() + 34.0).with_max_x(rect.right() - 8.0);
        text(ui, place, name, look::bold(look::row()), ink());
        if row.clicked() {
            memory.toggle_folder(space.id, name);
        }

        let mut popup = menu(Popup::context_menu(&row).anchor(rect), ui);
        let is_new = |what: &mut Nameless| *what == Nameless::Folder(name.clone());
        if self.asks_for_name.take_if(is_new).is_some() {
            popup = popup.open_memory(SetOpenCommand::Bool(true));
            row.scroll_to_me(None);
        }
        popup.show(|ui| {
            let field = Id::new(("folder name", space.id, name));
            if let Some(new) = self.name_field(ui, field, "Name of this folio", name) {
                memory.rename_folder(space.id, name, &new);
            }
            ui.separator();
            if ui.button("Remove this folio").clicked() {
                memory.remove_folder(space.id, name);
                ui.close();
            }
            ui.label(format!("Its pages stay in {}.", space.name));
        });
    }

    /// The button for a new tab, and the tabs that aren't in a place of their own above.
    fn tabs(&mut self, ui: &mut Ui, parts: &mut Parts) {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        let is_front = self.front == Some("Start page");
        let (rect, new) = row(ui, is_front, 0.0);
        new.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, is_front, "New tab"));
        let color = if is_front { ink() } else { faded() };
        draw(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), color, dots::PLUS);
        text(ui, rect.with_min_x(rect.left() + 34.0), "New Tab", look::row(), color);
        if new.on_hover_text("New tab (Ctrl+T)").clicked() {
            parts.actions.push(Action::NewTab);
        }

        for index in loose_tabs(parts.tabs, parts.memory.contents()) {
            let Some(tab) = parts.tabs.get(index) else { continue };
            let is_front = index == parts.tabs.front_index();
            let label = tab.label();
            parts.letters.load_for(ui.ctx(), &label);
            let address = tab.address();
            let page = PageRow {
                name: &label,
                icon: tab.icon(),
                address: address.as_ref(),
                color: if tab.is_loading() { faded() } else { ink() },
                indent: 0.0,
                is_front,
                can_close: true,
            };
            let (response, closes) = page.show(ui);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, is_front, &label)
            });
            self.scroll_to_front(&response, is_front, parts.tabs);
            let page = address.map(|address| Kept {
                name: label.clone(),
                address,
                icon: tab.icon().cloned(),
            });
            if let Some(page) = &page {
                carry(&response, || Carried { page: page.clone(), tab: Some(index) });
            }
            menu(Popup::context_menu(&response), ui).show(|ui| {
                ui.label(look::heading(&label));
                if let Some(page) = page
                    && let Some(folder) = self.places(ui, &page.address, None, parts)
                {
                    parts.actions.push(Action::Keep { page, folder, tab: Some(index) });
                    ui.close();
                }
                ui.separator();
                if ui.button("Close the tab").clicked() {
                    parts.actions.push(Action::CloseTab(index));
                    ui.close();
                }
            });
            if closes || response.middle_clicked() {
                parts.actions.push(Action::CloseTab(index));
            } else if response.clicked() {
                parts.actions.push(Action::SelectTab(index));
            }
            response.on_hover_text(label);
        }
    }

    /// Scrolls to the tab in front when that is a new one. Doing it every time would keep the
    /// person from scrolling away.
    fn scroll_to_front(&mut self, row: &Response, is_front: bool, tabs: &Tabs<Tab>) {
        let front = Some((tabs.front_index(), tabs.len()));
        if is_front && std::mem::replace(&mut self.scrolled_to, front) != front {
            row.scroll_to_me(None);
        }
    }

    /// A field for a name, with a button. Returns the name once the person is done with it.
    fn name_field(&mut self, ui: &mut Ui, id: Id, title: &str, current: &str) -> Option<String> {
        ui.label(title);
        let is_new = self.typing.as_ref().is_none_or(|(other, _)| *other != id);
        if is_new {
            self.typing = Some((id, current.to_owned()));
        }
        let (_, name) = self.typing.as_mut()?;
        let done = ui.horizontal(|ui| {
            let border = Stroke::new(LINE, faded());
            let frame = Frame::new().fill(paper()).stroke(border).corner_radius(CONTROL);
            let field = TextEdit::singleline(name)
                .id(id)
                .frame(frame.inner_margin(Margin::symmetric(8, 5)))
                .desired_width(150.0);
            let response = ui.add(field);
            response.widget_info(|| WidgetInfo::text_edit(true, "", &*name, title));
            if is_new {
                response.request_focus();
                select_everything(ui, id, name);
            }
            let enter = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            ui.button("Save").clicked() || enter
        });
        if !done.inner {
            return None;
        }
        ui.close();
        self.typing.take().map(|(_, name)| name)
    }

    /// Settings, history, one dot for every space, and the button for a new one.
    fn bottom_row(&self, ui: &mut Ui, parts: &mut Parts) {
        let Parts { space: current, spaces, memory, letters, actions, .. } = parts;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (name, help, is_enabled, icon, action) in [
                ("Settings", "Settings (Ctrl+,)", true, dots::SLIDERS, Action::Settings),
                ("History", "History (Ctrl+H)", memory.is_open(), dots::CLOCK, Action::History),
            ] {
                let back = ui.painter().add(Shape::Noop);
                let button = icon_button(ui, help, is_enabled, icon);
                if self.front == Some(name) && !button.hovered() {
                    ui.painter().set(back, Shape::rect_filled(button.rect, CONTROL, paper()));
                }
                if button.clicked() {
                    actions.push(action);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, "New space", memory.is_open(), dots::PLUS).clicked() {
                    actions.push(Action::NewSpace);
                }
                let room = ui.available_width();
                let width = (room / spaces.len() as f32).min(18.0);
                let (rect, _) = ui.allocate_exact_size(vec2(room, 32.0), Sense::hover());
                let left = rect.center().x - width * spaces.len() as f32 / 2.0;
                for (index, space) in spaces.iter().enumerate() {
                    let corner = pos2(left + width * index as f32, rect.top());
                    let place = Rect::from_min_size(corner, vec2(width, rect.height()));
                    let dot = ui.interact(place, Id::new(("space", space.id)), Sense::click());
                    let is_current = space.id == current.id;
                    dot.widget_info(|| {
                        WidgetInfo::selected(WidgetType::RadioButton, true, is_current, &space.name)
                    });
                    let color = if is_current { ink() } else { faded().gamma_multiply(0.45) };
                    let radius = if dot.hovered() { 4.5 } else { 3.5 };
                    ui.painter().circle_filled(place.center(), radius, color);
                    focus_ring(ui, &dot, place);
                    letters.load_for(ui.ctx(), &space.name);
                    if dot.on_hover_text(&space.name).clicked() {
                        actions.push(Action::GoToSpace(space.id));
                    }
                }
            });
        });
    }
}

impl PageRow<'_> {
    /// Returns the row, and whether someone closes it.
    fn show(&self, ui: &mut Ui) -> (Response, bool) {
        let (rect, response) = row(ui, self.is_front, self.indent);
        let response = response.interact(Sense::click_and_drag());
        let mut right = rect.right() - 8.0;
        let mut closes = false;
        if self.can_close {
            let center = pos2(rect.right() - 17.0, rect.center().y);
            let place = Rect::from_center_size(center, Vec2::splat(20.0));
            let close = ui.interact(place, response.id.with("close"), Sense::click());
            let name = format!("Close {}", self.name);
            close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
            if self.is_front || response.hovered() || close.hovered() || close.has_focus() {
                if close.hovered() {
                    let fill = if self.is_front { shade() } else { ground() };
                    ui.painter().rect_filled(place, CONTROL, fill);
                }
                focus_ring(ui, &close, place);
                draw(ui.painter(), center, ink(), dots::CROSS);
                right = place.left() - 4.0;
            }
            closes = close.clicked();
        }
        let center = pos2(rect.left() + 18.0, rect.center().y);
        icon(ui, center, self.icon, self.address.and_then(site));
        let place = rect.with_min_x(rect.left() + 34.0).with_max_x(right);
        text(ui, place, self.name, look::row(), self.color);
        (response, closes)
    }
}

/// The tab that a bookmark has, which is the one that it opened or that someone kept with it.
fn tab_of(tabs: &Tabs<Tab>, bookmark: &Bookmark) -> Option<usize> {
    let has_it = |tab: &Tab| tab.opened_by.as_ref() == Some(&bookmark.address);
    tabs.places().find(|&index| tabs.get(index).is_some_and(has_it))
}

/// The tabs that aren't at a bookmark. One without a page is there only as long as someone looks at
/// it, and the button for a new tab stands for it.
fn loose_tabs(tabs: &Tabs<Tab>, contents: &Contents) -> Vec<usize> {
    let bookmarks = contents.bookmarks_in(tabs.space());
    let taken: Vec<_> = bookmarks.filter_map(|bookmark| tab_of(tabs, bookmark)).collect();
    let is_loose = |index: &usize| {
        !taken.contains(index) && tabs.get(*index).is_some_and(|tab| tab.page.is_some())
    };
    tabs.places().filter(is_loose).collect()
}

/// The tabs of this space from top to bottom, as the sidebar shows them.
pub fn order(tabs: &Tabs<Tab>, contents: &Contents) -> Vec<usize> {
    let space = tabs.space();
    let folders = contents.folders(space).map(|folder| folder.name.as_str());
    let kept = [""].into_iter().chain(folders).flat_map(|folder| {
        let bookmarks = contents.bookmarks_in(space);
        bookmarks.filter(move |bookmark| bookmark.folder == folder)
    });
    let mut order: Vec<_> = kept.filter_map(|bookmark| tab_of(tabs, bookmark)).collect();
    order.extend(loose_tabs(tabs, contents));
    order
}

/// Lets the person drag a page to a folio.
fn carry(row: &Response, what: impl FnOnce() -> Carried) {
    if row.drag_started() {
        row.dnd_set_drag_payload(what());
    }
}

/// Draws the page that someone drags next to the pointer.
fn show_carried(ui: &mut Ui) {
    let Some(carried) = DragAndDrop::payload::<Carried>(ui.ctx()) else { return };
    let Some(pointer) = ui.ctx().pointer_interact_pos() else { return };
    let Kept { name, icon, address } = &carried.page;
    let layer = LayerId::new(Order::Tooltip, Id::new("carried"));
    let ui = &ui.new_child(egui::UiBuilder::new().layer_id(layer));
    let room = width(ui, name, look::row()).min(150.0);
    let size = vec2(34.0 + room + 10.0, ROW_HEIGHT);
    let rect = Rect::from_min_size(pointer + vec2(12.0, 4.0), size);
    let line = Stroke::new(LINE, faded());
    ui.painter().rect(rect, CARD, paper(), line, StrokeKind::Outside);
    self::icon(ui, pos2(rect.left() + 18.0, rect.center().y), icon.as_ref(), site(address));
    let place = rect.with_min_x(rect.left() + 34.0).with_max_x(rect.right() - 8.0);
    text(ui, place, name, look::row(), ink());
}

/// Puts a page into this folder if someone lets go of it in `area`.
fn take_in(ui: &Ui, area: Rect, folder: &str, actions: &mut Vec<Action>) {
    if !DragAndDrop::has_payload_of_type::<Carried>(ui.ctx()) || !ui.rect_contains_pointer(area) {
        return;
    }
    let line = Stroke::new(LINE, ink());
    ui.painter().rect_stroke(area, CARD, line, StrokeKind::Inside);
    if ui.input(|input| input.pointer.any_released())
        && let Some(carried) = DragAndDrop::take_payload::<Carried>(ui.ctx())
    {
        let Carried { page, tab } = Arc::unwrap_or_clone(carried);
        actions.push(Action::Keep { page, folder: folder.to_owned(), tab });
    }
}

/// Says what goes in an empty place.
fn hint(ui: &mut Ui, left: f32, words: &str) {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    text(ui, rect.with_min_x(rect.left() + left), words, look::small(), faded());
}

fn update_button(ui: &mut Ui, updates: &Updates, actions: &mut Vec<Action>) {
    let Some(update) = updates.ready() else { return };
    let help = format!(
        "Hedgewren {} is ready. It is installed when you close the window. This button closes it \
         now, with all tabs, and opens the new version.",
        update.version
    );
    ui.add_space(4.0);
    let button = egui::Button::new("Update").min_size(vec2(ui.available_width(), ROW_HEIGHT));
    if ui.add(button).on_hover_text(help).clicked() {
        actions.push(Action::Update);
    }
}

fn menu<'a>(popup: Popup<'a>, ui: &Ui) -> Popup<'a> {
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .layout(egui::Layout::top_down(Align::Min))
        .style(egui::style::StyleModifier::default())
        .frame(Frame::popup(ui.style()).inner_margin(12))
        .width(250.0)
}

/// Draws the icon of a website, or the first letter of its name if it has none.
pub fn icon(ui: &Ui, center: Pos2, icon: Option<&Icon>, site: Option<&str>) {
    let rect = Rect::from_center_size(center, Vec2::splat(ICON));
    if !ui.is_rect_visible(rect) {
        return;
    }
    if let Some(icon) = icon {
        let everything = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().image(icon.texture(ui.ctx()), rect, everything, Color32::WHITE);
        return;
    }
    ui.painter().rect_filled(rect, CONTROL, faded());
    let font = look::bold(look::small());
    ui.painter().text(center, Align2::CENTER_CENTER, letter(site), font, paper());
}

fn letter(site: Option<&str>) -> char {
    let mut letters = site.unwrap_or_default().chars();
    letters
        .find(|letter| letter.is_alphanumeric())
        .map_or('?', |letter| letter.to_ascii_uppercase())
}

fn name(bookmark: &Bookmark) -> &str {
    if bookmark.name.is_empty() { bookmark.address.as_str() } else { &bookmark.name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sidebar_makes_room_in_narrow_windows() {
        let mut sidebar = Sidebar::default();
        assert!(sidebar.is_shown(1240.0));
        assert!(!sidebar.is_shown(420.0));
        sidebar.toggle(420.0);
        assert!(sidebar.is_shown(420.0));
        sidebar.toggle(1240.0);
        assert!(!sidebar.is_shown(1240.0));
        // Someone who brings it back still wants to see pages in narrow windows.
        sidebar.toggle(1240.0);
        assert!(sidebar.is_shown(1240.0) && !sidebar.is_shown(420.0));
    }

    #[test]
    fn websites_without_an_icon_get_a_letter() {
        assert_eq!(letter(Some("example.org")), 'E');
        assert_eq!(letter(Some("[::1]")), '1');
        assert_eq!(letter(None), '?');
    }
}
