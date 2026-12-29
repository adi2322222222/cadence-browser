//! The side of the window. At the top is the space with its picture, then the way that someone took
//! through websites, and the open tabs. At the bottom is what they keep, on sheets of paper.

use std::sync::Arc;

use egui::emath::GuiRounding;
use egui::{
    Align, Align2, Color32, DragAndDrop, Frame, Id, Key, LayerId, Margin, Order, Panel, Popup,
    Pos2, Rect, Response, ScrollArea, Sense, SetOpenCommand, Shape, Stroke, StrokeKind, TextEdit,
    Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::{Tabs, Url, site};

use crate::chrome::{
    Action, AddressField, Sources, select_everything, side_controls, sidebar_button,
};
use crate::dots::{self, draw};
use crate::guest::Sight;
use crate::icon::Icon;
use crate::look::{self, CARD, CONTROL, LINE, faded, ground, ink, paper, picked, resting, shade};
use crate::memory::{Bookmark, Contents, Folder, Kept, Look, Memory, Side, Space};
use crate::mode::Mode;
use crate::parts::{
    BUTTON, ROW_HEIGHT, field_menu, focus_ring, icon_button, menu, menu_item, row, row_background,
    text, touched, width,
};
use crate::recent::{self, Recent, Site};
use crate::start::StartPage;
use crate::tab::Tab;
use crate::updates::Updates;

const WIDTH: f32 = 240.0;
const WIDTHS: std::ops::RangeInclusive<f32> = 180.0..=360.0;
/// The sidebar hides by itself if the page would get less than this.
const ROOM_FOR_PAGE: f32 = 460.0;
/// How high the picture at the top is, and how much of it runs out into what is below.
const PICTURE: f32 = 96.0;
const RUN_OUT: f32 = 28.0;
/// In a lower window, there is no picture.
const TOO_LOW_FOR_PICTURE: f32 = 520.0;
/// If less is left than this, everything scrolls together. Otherwise there would be no room for the
/// tabs.
const LOW: f32 = 260.0;
/// The part of the room that what someone keeps can take from the tabs.
const MOST_KEPT: f32 = 0.55;
const GAP: f32 = 6.0;
/// Between rows that belong together.
const ROW_GAP: f32 = 2.0;
/// How much of a sheet of paper is around the rows on it.
const MARGIN: f32 = 4.0;
/// How many pages a closed folio shows.
const PEEKING: usize = 4;
const ICON: f32 = 18.0;
/// The room for one icon on a closed folio, and for the dot of one space.
const PEEK_WIDTH: f32 = 24.0;
const SPACE_WIDTH: f32 = 16.0;

#[derive(Default)]
pub struct Sidebar {
    /// What the person chose, if that isn't what the settings and the width of the window would
    /// decide.
    shown: Option<bool>,
    /// Whether the person turned it off in the settings.
    is_off: bool,
    /// The name that someone is typing, and the field it is in.
    typing: Option<(Id, String)>,
    /// What needs a name the next time the window is drawn.
    asks_for_name: Option<Nameless>,
    /// What the browser itself shows in front, if that isn't a page.
    pub front: Option<&'static str>,
    /// The tab in front and the number of tabs, when the list last scrolled there.
    scrolled_to: Option<(usize, usize)>,
    /// How high everything is that someone keeps.
    kept_height: f32,
    /// Whether the button for an update was there the last time.
    has_update: bool,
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
    /// Whether there is a closed tab that can come back.
    can_reopen: bool,
    /// The agent and its clean pages.
    sight: &'a Sight<'a>,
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
    /// Whether the page is kept, so that its row lies on a sheet.
    is_on_sheet: bool,
    is_front: bool,
    /// Whether an agent uses the page.
    has_agent: bool,
    /// See [`Tab::sound`].
    sound: Option<bool>,
    can_close: bool,
    /// What it says while someone points at it.
    tip: &'a str,
}

/// What someone pressed in a row, instead of the row itself.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Pressed {
    Sound,
    Close,
}

impl Sidebar {
    /// Follows what the settings say. A change there counts more than what someone chose before.
    pub fn follow(&mut self, look: &Look) {
        if std::mem::replace(&mut self.is_off, look.hides_sidebar) != look.hides_sidebar {
            self.shown = None;
        }
    }

    pub fn is_shown(&self, window_width: f32) -> bool {
        self.shown.unwrap_or(!self.is_off && window_width >= WIDTH + ROOM_FOR_PAGE)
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
        start: &mut StartPage,
        address: &mut AddressField,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let frame = Frame::new().inner_margin(Margin::symmetric(10, 8));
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
            picture(ui, start, memory);
            let spaces = memory.contents().spaces().to_vec();
            // Right after someone unlocked the file, the tabs can be in a space that isn't there.
            let space = spaces.iter().find(|space| space.id == tabs.space()).unwrap_or(&spaces[0]);
            let recent = sources.keeper.recent();
            let can_reopen = sources.keeper.has_closed();
            let sight = &sources.sight;
            let spaces = &spaces;
            let parts =
                &mut Parts { space, spaces, tabs, memory, letters, actions, can_reopen, sight };

            let bottom = Panel::bottom("bottom of the sidebar").frame(Frame::NONE);
            let has_update = sources.updates.ready().is_some();
            if self.has_update != has_update {
                self.has_update = has_update;
                // egui gives the row below the button its new place only with the next drawing.
                ui.ctx().request_discard("the bottom of the sidebar has another height");
            }
            bottom.show_separator_line(false).resizable(false).show(ui, |ui| {
                update_button(ui, sources.updates, parts.actions);
                self.bottom_row(ui, parts);
            });
            self.title(ui, address.is_in_sidebar, parts);
            if let Some(tab) = tabs.front().filter(|_| address.is_in_sidebar) {
                let Parts { memory, letters, actions, .. } = parts;
                side_controls(ui, address, (tab, space.id), memory, sources, letters, actions);
            }
            if ui.available_height() < LOW {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    self.recent(ui, &recent, parts);
                    self.tabs(ui, parts);
                    ui.add_space(GAP);
                    self.kept(ui, parts);
                });
                return;
            }
            self.recent(ui, &recent, parts);
            let height = self.kept_height.min(ui.available_height() * MOST_KEPT);
            let bottom = Panel::bottom("kept").frame(Frame::NONE).show_separator_line(false);
            bottom.resizable(false).exact_size(height).show(ui, |ui| {
                let area = ScrollArea::vertical().id_salt("kept").auto_shrink(false);
                let height = area.show(ui, |ui| self.kept(ui, parts)).content_size.y;
                if std::mem::replace(&mut self.kept_height, height) != height {
                    // The panel only knows how high it has to be after it was drawn once.
                    ui.ctx().request_discard("what someone keeps has another height");
                }
            });
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.tabs(ui, parts));
        });
        show_carried(root);
    }

    /// The websites that someone opened last, along the way that they took. The latest comes first.
    fn recent(&mut self, ui: &mut Ui, recent: &Recent, parts: &mut Parts) {
        if parts.memory.contents().look.hides_recent {
            return;
        }
        let sites = recent.sites();
        let size = vec2(ui.available_width(), ROW_HEIGHT + 4.0);
        let (row, empty) = ui.allocate_exact_size(size, Sense::hover());
        if sites.is_empty() {
            empty.on_hover_text("The websites that you open show up here.");
        }
        let width = row.width() / recent::MOST as f32;
        let center = |place: usize| row.left_center() + vec2(width * (place as f32 + 0.5), 0.0);
        let room = |place: usize| if place < sites.len() { ICON / 2.0 + 5.0 } else { 0.0 };
        for place in 1..recent::MOST {
            let from = center(place - 1) + vec2(room(place - 1), 0.0);
            dots::trail(ui.painter(), from, center(place).x - room(place), picked());
        }
        for (place, site) in sites.iter().enumerate() {
            let place = Rect::from_center_size(center(place), vec2(width, row.height()));
            self.recent_site(ui, place, site, parts);
        }
    }

    fn recent_site(&mut self, ui: &mut Ui, rect: Rect, recent: &Site, parts: &mut Parts) {
        let Site { address, title, .. } = recent;
        let host = address.host_str().unwrap_or_default();
        let id = Id::new(("recent", address.as_str()));
        let tile = ui.interact(rect, id, Sense::click_and_drag());
        tile.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, host));
        let back = Rect::from_center_size(rect.center(), Vec2::splat(ROW_HEIGHT));
        row_background(ui, &tile, back, touched(&tile, shade()));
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

    /// What someone keeps in this space: pages without a folio on the first sheet, and then every
    /// folio on its own one.
    fn kept(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let space = parts.space.id;
        let bookmarks: Vec<_> = parts.memory.contents().bookmarks_in(space).cloned().collect();
        let folders: Vec<_> = parts.memory.contents().folders(space).cloned().collect();
        ui.spacing_mut().item_spacing.y = GAP;

        let loose: Vec<_> = bookmarks.iter().filter(|page| page.folder.is_empty()).collect();
        if !loose.is_empty() {
            let sheet = sheet(ui, |ui| {
                ui.add_space(MARGIN + dots::FOLD.len() as f32);
                for bookmark in &loose {
                    self.bookmark(ui, bookmark, parts);
                }
                ui.add_space(MARGIN);
            });
            take_in(ui, sheet, "", parts.actions);
        } else if folders.is_empty() && parts.memory.is_open() {
            hint(
                ui,
                match parts.memory.mode() {
                    Mode::CleanSlate => "Ctrl+D keeps a page until you close.",
                    _ => "Ctrl+D keeps a page here.",
                },
            );
        } else if DragAndDrop::has_payload_of_type::<Carried>(ui.ctx()) {
            // Otherwise nobody could take a page out of the last folio.
            let rect = hint(ui, "Keep it without a folio");
            take_in(ui, rect, "", parts.actions);
        }

        for folder in &folders {
            let pages: Vec<_> =
                bookmarks.iter().filter(|bookmark| bookmark.folder == folder.name).collect();
            let sheet = sheet(ui, |ui| {
                self.folder(ui, folder, &pages, parts);
                let header = ui.min_rect().bottom();
                for bookmark in &pages {
                    // Nobody should wonder where the page is that they see.
                    let index = tab_of(parts.tabs, bookmark);
                    if folder.is_open || index == Some(parts.tabs.front_index()) {
                        self.bookmark(ui, bookmark, parts);
                    }
                }
                if folder.is_open && pages.is_empty() {
                    hint(ui, "Drag a page here.");
                }
                if ui.min_rect().bottom() > header {
                    ui.add_space(MARGIN);
                }
            });
            if !folder.is_open {
                pile(ui, sheet, pages.len());
            }
            take_in(ui, sheet, &folder.name, parts.actions);
        }
        self.new_folder(ui, parts);
    }

    /// Makes a folio when someone clicks here, or lets go of a page.
    fn new_folder(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let Parts { space, memory, actions, .. } = parts;
        if !memory.is_open() {
            return;
        }
        let (rect, new) = row(ui, false, 0.0);
        new.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "New folio"));
        let center = pos2(rect.left() + 18.0, rect.center().y);
        draw(ui.painter(), center, faded(), dots::FOLIO);
        text(ui, rect.with_min_x(rect.left() + 34.0), "New folio", look::row(), faded());
        let new = new.on_hover_text("Keeps pages together. You can also drag one here.");

        let carried = let_go(ui, rect);
        if new.clicked() || carried.is_some() {
            let Some(folder) = memory.add_folder(space.id) else { return };
            self.asks_for_name = Some(Nameless::Folder(folder.clone()));
            if let Some(Carried { page, tab }) = carried {
                actions.push(Action::Keep { page, folder, tab });
            }
            ui.ctx().request_repaint();
        }
    }

    /// The name of the space, which opens a menu for it, and one dot for every space.
    fn title(&mut self, ui: &mut Ui, can_hide: bool, parts: &mut Parts) {
        let Parts { space, spaces, memory, letters, actions, .. } = parts;
        let is_open = memory.is_open();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let dots = if spaces.len() > 1 { spaces.len() as f32 * SPACE_WIDTH } else { 0.0 };
            let dots = dots.min(ui.available_width() / 2.0);
            let button = if can_hide { BUTTON } else { 0.0 };
            let room = ui.available_width() - dots - button;
            letters.load_for(ui.ctx(), &space.name);
            let wide = width(ui, &space.name, look::printed_name()) + 36.0;
            let sense = if is_open { Sense::click() } else { Sense::hover() };
            let size = vec2(wide.min(room).round_ui(), ROW_HEIGHT);
            let (rect, title) = ui.allocate_exact_size(size, sense);
            let name = format!("Space {}", space.name);
            title.widget_info(|| WidgetInfo::labeled(WidgetType::Button, is_open, &name));
            row_background(ui, &title, rect, touched(&title, shade()));
            let place = rect.with_min_x(rect.left() + 8.0).with_max_x(rect.right() - 24.0);
            text(ui, place, &space.name, look::printed_name(), ink());
            if is_open {
                let center = pos2(rect.right() - 14.0, rect.center().y);
                draw(ui.painter(), center, faded(), dots::SMALL_DOWN);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if can_hide {
                    sidebar_button(ui, false, actions);
                }
                if spaces.len() > 1 {
                    space_dots(ui, dots, space.id, spaces, letters, actions);
                }
            });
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
                ui.separator();
                if ui.button("New space").clicked() {
                    actions.push(Action::NewSpace);
                    ui.close();
                }
                if let Some(next) = spaces.iter().find(|other| other.id != space.id) {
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
        let is_front = index == parts.front();
        let is_front = index.is_some() && is_front;
        let tip = match tab.map(Tab::label) {
            Some(label) if label != name => format!("{name}\n{label}"),
            _ => format!("{name}\n{address}"),
        };
        let page = PageRow {
            name,
            icon: tab.and_then(Tab::icon).or(bookmark.icon.as_ref()),
            address: Some(address),
            color: match tab {
                Some(tab) if !tab.is_loading() && !tab.is_asleep() => ink(),
                _ => faded(),
            },
            is_on_sheet: true,
            is_front,
            has_agent: tab.is_some_and(|tab| tab.agent.is_some()),
            sound: tab.and_then(Tab::sound),
            can_close: tab.is_some(),
            tip: &tip,
        };
        let (response, pressed) = page.show(ui);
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
            ui.spacing_mut().item_spacing.y = 1.0;
            if menu_item(ui, "Remove the bookmark", "", true) {
                parts.memory.toggle_bookmark(parts.space.id, "", address, None);
            }
            if let Some(index) = index {
                tab_choices(ui, index, Some(address), parts);
            } else if menu_item(ui, "Copy address", "", true) {
                parts.actions.push(Action::CopyAddress(address.clone()));
            }
        });
        if let Some((index, pressed)) = index.zip(pressed) {
            parts.actions.push(pressed.action(index));
        } else if response.clicked() {
            parts.actions.push(Action::OpenBookmark(address.clone()));
        } else if response.middle_clicked() {
            parts.actions.push(match index {
                Some(index) => Action::CloseTab(index),
                None => Action::OpenInNewTab(address.clone()),
            });
        }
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

    /// The upper end of a folio: its name, and what is in it as long as it is closed.
    fn folder(&mut self, ui: &mut Ui, folder: &Folder, pages: &[&Bookmark], parts: &mut Parts) {
        let Folder { name, is_open, .. } = folder;
        parts.letters.load_for(ui.ctx(), name);
        let size = vec2(ui.available_width(), ROW_HEIGHT + 4.0);
        let (rect, row) = ui.allocate_exact_size(size, Sense::click());
        row.widget_info(|| {
            WidgetInfo::selected(WidgetType::CollapsingHeader, true, *is_open, name)
        });
        row_background(ui, &row, rect, touched(&row, picked()));
        // Room for the folded corner.
        let mut right = rect.right() - 16.0;
        if !is_open {
            let hidden = if pages.len() > PEEKING { pages.len() - PEEKING + 1 } else { 0 };
            if hidden > 0 {
                let count = format!("+{hidden}");
                right -= width(ui, &count, look::small());
                text(ui, rect.with_min_x(right), &count, look::small(), faded());
                right -= 4.0;
            }
            for bookmark in pages[..pages.len() - hidden].iter().rev() {
                right -= PEEK_WIDTH;
                let place = Rect::from_min_size(pos2(right, rect.top()), vec2(PEEK_WIDTH, size.y));
                peek(ui, place, bookmark, parts);
            }
        }
        let place = rect.with_min_x(rect.left() + 14.0).with_max_x(right - 4.0);
        text(ui, place, name, look::bold(look::row()), ink());

        let Parts { space, memory, .. } = parts;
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

    /// The tabs that aren't in a place of their own below.
    fn tabs(&mut self, ui: &mut Ui, parts: &mut Parts) {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        for index in loose_tabs(parts.tabs, parts.memory.contents()) {
            let Some(tab) = parts.tabs.get(index) else { continue };
            let is_front = Some(index) == parts.front();
            let label = tab.label();
            parts.letters.load_for(ui.ctx(), &label);
            let address = tab.address();
            let page = PageRow {
                name: &label,
                icon: tab.icon(),
                address: address.as_ref(),
                color: if tab.is_loading() || tab.is_asleep() { faded() } else { ink() },
                is_on_sheet: false,
                is_front,
                has_agent: tab.agent.is_some(),
                sound: tab.sound(),
                can_close: true,
                tip: &label,
            };
            let (response, pressed) = page.show(ui);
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
                ui.spacing_mut().item_spacing.y = 1.0;
                tab_choices(ui, index, tab.address().as_ref(), parts);
            });
            if let Some(pressed) = pressed {
                parts.actions.push(pressed.action(index));
            } else if response.middle_clicked() {
                parts.actions.push(Action::CloseTab(index));
            } else if response.clicked() {
                parts.actions.push(Action::SelectTab(index));
            }
        }
        clean_pages(ui, parts);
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
            field_menu(ui, &response, name, false);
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

    /// The buttons for a new tab, the files, the history and the settings.
    fn bottom_row(&self, ui: &mut Ui, parts: &mut Parts) {
        let Parts { memory, actions, can_reopen, .. } = parts;
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let size = vec2(ui.available_width() - 3.0 * BUTTON - GAP, BUTTON);
            let (rect, new) = ui.allocate_exact_size(size, Sense::click());
            let is_front = self.front == Some("Start page");
            new.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, is_front, "New tab"));
            let fill = if is_front { None } else { touched(&new, picked()).or(Some(shade())) };
            let fill = fill.unwrap_or(paper());
            row_background(ui, &new, rect, Some(fill));
            draw(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), ink(), dots::PLUS);
            // In a narrow sidebar, the icon has to say it.
            let place = rect.with_min_x(rect.left() + 34.0);
            let is_wide = place.width() >= width(ui, "New tab", look::row());
            if is_wide {
                text(ui, place, "New tab", look::row(), ink());
            }
            if is_front && is_wide {
                wren(ui, rect.right_bottom() - vec2(10.0, 0.0));
            }
            menu(Popup::context_menu(&new), ui).show(|ui| {
                if menu_item(ui, "Reopen closed tab", "Ctrl+Shift+T", *can_reopen) {
                    actions.push(Action::ReopenTab);
                }
            });
            if new.on_hover_text("New tab (Ctrl+T)").clicked() {
                actions.push(Action::NewTab);
            }
            ui.add_space(GAP);
            for (name, help, is_enabled, icon, action) in [
                ("Downloads", "Downloads (Ctrl+J)", true, dots::SAVE, Action::Downloads),
                ("History", "History (Ctrl+H)", memory.is_open(), dots::CLOCK, Action::History),
                ("Settings", "Settings (Ctrl+,)", true, dots::SLIDERS, Action::Settings),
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
        });
    }
}

impl Parts<'_> {
    /// The tab that someone sees now.
    fn front(&self) -> Option<usize> {
        self.sight.watched.is_none().then(|| self.tabs.front_index())
    }
}

/// The clean pages of an agent, below the tabs. A click shows one in the window. The robot is where
/// something happens.
fn clean_pages(ui: &mut Ui, parts: &mut Parts) {
    let sight = parts.sight;
    let Some(owner) = sight.owner.filter(|_| !sight.pages.is_empty()) else { return };
    ui.add_space(GAP);
    let title = format!("Pages of {}", owner.program);
    parts.letters.load_for(ui.ctx(), &title);
    hint(ui, &title);
    for page in &sight.pages {
        let (tab, address) = (page.tab, page.tab.address());
        let is_front = sight.watched == Some(page.id);
        let label = tab.label();
        parts.letters.load_for(ui.ctx(), &label);
        let row = PageRow {
            name: &label,
            icon: tab.icon(),
            address: address.as_ref(),
            color: if tab.is_loading() { faded() } else { ink() },
            is_on_sheet: false,
            is_front,
            has_agent: page.print.is_at_work,
            // Clean pages have none.
            sound: None,
            can_close: true,
            tip: &format!("{label}\nClick to watch the agent there."),
        };
        let (response, pressed) = row.show(ui);
        let name = format!("Watch {label}");
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, is_front, &name)
        });
        if pressed.is_some() || response.middle_clicked() {
            parts.actions.push(Action::CloseCleanPage(page.id));
        } else if response.clicked() {
            parts.actions.push(Action::Watch(Some(page.id)));
        }
    }
}

/// What someone can do with an open tab.
fn tab_choices(ui: &mut Ui, index: usize, address: Option<&Url>, parts: &mut Parts) {
    let others = parts.tabs.places().filter(|&other| other != index);
    let has_others =
        others.into_iter().any(|other| parts.tabs.get(other).is_some_and(|tab| !tab.is_start()));
    let mut choices = vec![("Reload", "", true, Action::ReloadTab(index))];
    if let Some(is_muted) = parts.tabs.get(index).and_then(Tab::sound) {
        choices.push((if is_muted { "Unmute" } else { "Mute" }, "", true, Action::MuteTab(index)));
    }
    if let Some(address) = address {
        choices.push(("Duplicate", "", true, Action::CopyTab(index)));
        choices.push(("Copy address", "", true, Action::CopyAddress(address.clone())));
    }
    choices.push(("Close", "", true, Action::CloseTab(index)));
    choices.push(("Close other tabs", "", has_others, Action::CloseOthers(index)));
    let reopen = ("Reopen closed tab", "Ctrl+Shift+T", parts.can_reopen, Action::ReopenTab);
    choices.push(reopen);
    for (name, keys, enabled, action) in choices {
        if menu_item(ui, name, keys, enabled) {
            parts.actions.push(action);
        }
    }
}

/// One dot for every space, to go there.
fn space_dots(
    ui: &mut Ui,
    room: f32,
    current: u32,
    spaces: &[Space],
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(room.floor_ui(), ROW_HEIGHT), Sense::hover());
    let width = rect.width() / spaces.len() as f32;
    for (index, space) in spaces.iter().enumerate() {
        let corner = pos2(rect.left() + width * index as f32, rect.top());
        let place = Rect::from_min_size(corner, vec2(width, rect.height()));
        let dot = ui.interact(place, Id::new(("space", space.id)), Sense::click());
        let is_current = space.id == current;
        dot.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, true, is_current, &space.name)
        });
        let color = if is_current { ink() } else { resting() };
        let radius = if dot.hovered() { 4.5 } else { 3.5 };
        ui.painter().circle_filled(place.center(), radius, color);
        focus_ring(ui, &dot, place);
        letters.load_for(ui.ctx(), &space.name);
        if dot.on_hover_text(&space.name).clicked() {
            actions.push(Action::GoToSpace(space.id));
        }
    }
}

/// Draws a sheet of paper under `contents`, with a folded corner. Returns where it is.
fn sheet(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) -> Rect {
    let back = ui.painter().add(Shape::Noop);
    let area = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        contents(ui);
    });
    let sheet = area.response.rect;
    ui.painter().set(back, Shape::rect_filled(sheet, CARD, shade()));
    let corner = sheet.right_top() + vec2(-6.0, 6.0);
    draw(ui.painter(), corner, ground(), dots::FOLD_GAP);
    draw(ui.painter(), corner, picked(), dots::FOLD);
    sheet
}

/// The edges of more sheets below a closed folio, if there is more than one page in it.
fn pile(ui: &mut Ui, sheet: Rect, pages: usize) {
    let more = usize::from(pages > 1) + usize::from(pages > PEEKING);
    for layer in 0..more {
        let (left, top) = (4.0 * (layer + 1) as f32, 2.0 + 4.0 * layer as f32);
        let corner = sheet.left_bottom() + vec2(left, top);
        let edge = Rect::from_min_size(corner, vec2(sheet.width() - 2.0 * left, LINE));
        ui.painter().rect_filled(edge, 0.0, shade());
    }
    if more > 0 {
        ui.add_space(4.0 * more as f32 - GAP + 4.0);
    }
}

/// The icon of a page that looks out of its closed folio.
fn peek(ui: &mut Ui, place: Rect, bookmark: &Bookmark, parts: &mut Parts) {
    let Bookmark { address, .. } = bookmark;
    let name = name(bookmark);
    let tab = tab_of(parts.tabs, bookmark).and_then(|index| parts.tabs.get(index));
    let id = Id::new(("page in a closed folio", address.as_str(), bookmark.folder.as_str()));
    let page = ui.interact(place, id, Sense::click());
    page.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, name));
    if page.hovered() {
        let tile = place.shrink2(vec2(0.0, 6.0));
        ui.painter().rect_filled(tile, CONTROL, paper());
    }
    focus_ring(ui, &page, place);
    let picture = tab.and_then(Tab::icon).or(bookmark.icon.as_ref());
    icon(ui, place.center(), picture, site(address));
    if page.clicked() {
        parts.actions.push(Action::OpenBookmark(address.clone()));
    } else if page.middle_clicked() {
        parts.actions.push(Action::OpenInNewTab(address.clone()));
    }
    parts.letters.load_for(ui.ctx(), name);
    page.on_hover_text(name);
}

/// The wren sits on what is in front. `end` is where its tail ends and what it stands on.
fn wren(ui: &Ui, end: Pos2) {
    draw(ui.painter(), end - vec2(8.0, 8.0), faded(), dots::WREN);
}

impl Pressed {
    fn action(self, tab: usize) -> Action {
        match self {
            Self::Sound => Action::MuteTab(tab),
            Self::Close => Action::CloseTab(tab),
        }
    }
}

impl PageRow<'_> {
    /// Returns the row, and what someone pressed in it.
    fn show(&self, ui: &mut Ui) -> (Response, Option<Pressed>) {
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let (rect, hovered) = if self.is_on_sheet {
            (rect.shrink2(vec2(MARGIN, 0.0)), picked())
        } else {
            (rect, shade())
        };
        let fill = if self.is_front { Some(paper()) } else { touched(&response, hovered) };
        row_background(ui, &response, rect, fill);
        let mut right = rect.right() - 8.0;
        let mut pressed = None;
        if self.can_close {
            let center = pos2(rect.right() - 17.0, rect.center().y);
            let place = Rect::from_center_size(center, Vec2::splat(20.0));
            let close = ui.interact(place, response.id.with("close"), Sense::click());
            let name = format!("Close {}", self.name);
            close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
            if self.is_front || response.hovered() || close.hovered() || close.has_focus() {
                if let Some(fill) = touched(&close, if self.is_front { shade() } else { paper() }) {
                    ui.painter().rect_filled(place, CONTROL, fill);
                }
                focus_ring(ui, &close, place);
                draw(ui.painter(), center, ink(), dots::CROSS);
                right = place.left() - 4.0;
            }
            pressed = close.clicked().then_some(Pressed::Close);
        }
        if self.is_front {
            wren(ui, pos2(right, rect.bottom()));
            right -= 22.0;
        }
        if self.has_agent {
            draw(ui.painter(), pos2(right - 8.0, rect.center().y), ink(), dots::ROBOT);
            right -= 22.0;
        }
        // Two of them would lie on top of each other.
        let mut has_tip = false;
        if let Some(is_muted) = self.sound {
            let place =
                Rect::from_center_size(pos2(right - 9.0, rect.center().y), Vec2::splat(20.0));
            let button = ui.interact(place, response.id.with("sound"), Sense::click());
            let (name, icon) =
                if is_muted { ("Unmute", dots::MUTED) } else { ("Mute", dots::LOUDSPEAKER) };
            let label = format!("{name} {}", self.name);
            button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
            if let Some(fill) = touched(&button, if self.is_front { shade() } else { paper() }) {
                ui.painter().rect_filled(place, CONTROL, fill);
            }
            focus_ring(ui, &button, place);
            draw(ui.painter(), place.center(), if is_muted { faded() } else { ink() }, icon);
            right = place.left() - 4.0;
            has_tip = button.hovered();
            if button.on_hover_text(name).clicked() {
                pressed = Some(Pressed::Sound);
            }
        }
        let center = pos2(rect.left() + 18.0, rect.center().y);
        icon(ui, center, self.icon, self.address.and_then(site));
        let place = rect.with_min_x(rect.left() + 34.0).with_max_x(right);
        text(ui, place, self.name, look::row(), self.color);
        if !has_tip {
            response.clone().on_hover_text(self.tip);
        }
        (response, pressed)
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
        !taken.contains(index) && tabs.get(*index).is_some_and(|tab| !tab.is_start())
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
    let mut order = loose_tabs(tabs, contents);
    order.extend(kept.filter_map(|bookmark| tab_of(tabs, bookmark)));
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
    if let Some(Carried { page, tab }) = let_go(ui, area) {
        actions.push(Action::Keep { page, folder: folder.to_owned(), tab });
    }
}

/// Shows that a page can go to `area` while someone drags one there, and returns it when they let
/// go.
fn let_go(ui: &Ui, area: Rect) -> Option<Carried> {
    if !DragAndDrop::has_payload_of_type::<Carried>(ui.ctx()) || !ui.rect_contains_pointer(area) {
        return None;
    }
    let line = Stroke::new(LINE, ink());
    ui.painter().rect_stroke(area, CARD, line, StrokeKind::Inside);
    if !ui.input(|input| input.pointer.any_released()) {
        return None;
    }
    DragAndDrop::take_payload::<Carried>(ui.ctx()).map(Arc::unwrap_or_clone)
}

/// Says what goes in an empty place. Returns where that is.
fn hint(ui: &mut Ui, words: &str) -> Rect {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    text(ui, rect.with_min_x(rect.left() + 14.0), words, look::small(), faded());
    rect
}

fn update_button(ui: &mut Ui, updates: &Updates, actions: &mut Vec<Action>) {
    let Some(update) = updates.ready() else { return };
    let help = format!(
        "Hedgewren {} is ready. It goes in when you close the window. This button closes it now, \
         with all tabs, and opens the new version a moment later.",
        update.version
    );
    ui.add_space(4.0);
    let button = egui::Button::new("Update").min_size(vec2(ui.available_width(), ROW_HEIGHT));
    if ui.add(button).on_hover_text(help).clicked() {
        actions.push(Action::Update);
    }
}

/// Draws the icon of a website, or the first letter of its name if it has none.
pub fn icon(ui: &Ui, center: Pos2, icon: Option<&Icon>, site: Option<&str>) {
    let rect = Rect::from_center_size(center, Vec2::splat(ICON));
    if !ui.is_rect_visible(rect) {
        return;
    }
    if let Some(icon) = icon {
        let everything = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let mut place = rect;
        if !icon.stands_out(ground()) {
            ui.painter().rect_filled(rect, CONTROL, ink());
            place = rect.shrink(2.0);
        }
        ui.painter().image(icon.texture(ui.ctx()), place, everything, Color32::WHITE);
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

/// Everything that is behind the sidebar. At the top, that is a view of the place that this space
/// is.
fn picture(ui: &mut Ui, start: &mut StartPage, memory: &Memory) {
    let all = ui.clip_rect();
    ui.painter().rect_filled(all, 0.0, ground());
    let is_wanted = !memory.contents().look.hides_strip && start.scene(memory).is_some();
    if !is_wanted || all.height() < TOO_LOW_FOR_PICTURE {
        return;
    }
    let top = all.with_max_y(all.top() + PICTURE);
    start.show_strip(ui.painter(), top, memory);
    dots::rise(ui.painter(), top.with_min_y(top.bottom() - RUN_OUT), ground());
    // The name stands where the picture has almost run out.
    ui.add_space(top.bottom() - RUN_OUT / 4.0 - ui.cursor().top());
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
    fn someone_can_do_without_the_sidebar_and_still_call_it() {
        let mut sidebar = Sidebar::default();
        let mut look = Look { hides_sidebar: true, ..Look::default() };
        sidebar.follow(&look);
        assert!(!sidebar.is_shown(1240.0));
        sidebar.toggle(1240.0);
        assert!(sidebar.is_shown(1240.0));
        // Other choices leave it where it is.
        sidebar.follow(&look);
        assert!(sidebar.is_shown(1240.0));
        sidebar.toggle(1240.0);
        assert!(!sidebar.is_shown(1240.0));
        look.hides_sidebar = false;
        sidebar.follow(&look);
        assert!(sidebar.is_shown(1240.0) && !sidebar.is_shown(420.0));
    }

    #[test]
    fn websites_without_an_icon_get_a_letter() {
        assert_eq!(letter(Some("example.org")), 'E');
        assert_eq!(letter(Some("[::1]")), '1');
        assert_eq!(letter(None), '?');
    }
}
