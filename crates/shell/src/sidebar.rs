//! The left side of the window: the space, its bookmarks and folders, and its open tabs.

use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, Margin, Painter, Panel, Popup,
    PopupCloseBehavior, Pos2, Rect, Response, RichText, ScrollArea, Sense, SetOpenCommand, Stroke,
    TextEdit, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use hedgewren_core::{Tabs, site};

use crate::chrome::{Action, cross, focus_ring, icon_button, select_everything};
use crate::icon::Icon;
use crate::look::{self, FADED, INK, MINT, PAPER, SHADE};
use crate::memory::{Bookmark, Memory, Space};
use crate::tab::Tab;
use crate::updates::Updates;

const WIDTH: f32 = 240.0;
const WIDTHS: std::ops::RangeInclusive<f32> = 180.0..=360.0;
/// The sidebar hides by itself if the page would get less than this.
const ROOM_FOR_PAGE: f32 = 460.0;
const TILES_PER_ROW: usize = 3;
const TILE_HEIGHT: f32 = 40.0;
const ROW_HEIGHT: f32 = 32.0;
const GAP: f32 = 6.0;
const ICON: f32 = 18.0;
const CORNERS: u8 = 8;

#[derive(Default)]
pub struct Sidebar {
    /// What the person chose, if that isn't what the width of the window would decide.
    shown: Option<bool>,
    /// The folders that show what is in them, each with the number of its space.
    open_folders: Vec<(u32, String)>,
    /// The name that someone is typing, and the field it is in.
    typing: Option<(Id, String)>,
    /// Whether to ask for the name of the space the next time the window is drawn.
    asks_for_name: bool,
    /// The tab in front and the number of tabs, when the list last scrolled there.
    scrolled_to: Option<(usize, usize)>,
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
        self.asks_for_name = true;
    }

    pub fn show(
        &mut self,
        root: &mut Ui,
        tabs: &Tabs<Tab>,
        memory: &mut Memory,
        updates: &Updates,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let frame = Frame::new().fill(MINT).inner_margin(Margin::symmetric(10, 8));
        // Leave at least half of a narrow window to the page.
        let most = root.ctx().content_rect().width() / 2.0;
        let widths = *WIDTHS.start()..=most.clamp(*WIDTHS.start(), *WIDTHS.end());
        let panel = Panel::left("sidebar").frame(frame).show_separator_line(false);
        panel.resizable(true).default_size(WIDTH).size_range(widths).show(root, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            let spaces = memory.contents().spaces().to_vec();
            // Right after someone unlocked the file, the tabs can be in a space that isn't there.
            let space = spaces.iter().find(|space| space.id == tabs.space()).unwrap_or(&spaces[0]);

            let bottom = Panel::bottom("spaces").frame(Frame::NONE).show_separator_line(false);
            bottom.resizable(false).show(ui, |ui| {
                bottom_row(ui, &spaces, space, memory.is_open(), letters, actions);
            });
            self.title(ui, &spaces, space, memory, updates, letters, actions);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.bookmarks(ui, space.id, tabs, memory, letters, actions);
                let line = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
                ui.painter().hline(line.0.x_range(), line.0.center().y, Stroke::new(1.0, SHADE));
                self.tabs(ui, tabs, letters, actions);
            });
        });
    }

    /// The name of the space, which opens a menu for it, and the button for an update.
    #[expect(clippy::too_many_arguments, reason = "each one is a different part of the window")]
    fn title(
        &mut self,
        ui: &mut Ui,
        spaces: &[Space],
        space: &Space,
        memory: &mut Memory,
        updates: &Updates,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            let update = updates.ready();
            let room = if update.is_some() { 84.0 } else { 0.0 };
            let size = vec2(ui.available_width() - room, ROW_HEIGHT);
            let sense = if memory.is_open() { Sense::click() } else { Sense::hover() };
            let (rect, title) = ui.allocate_exact_size(size, sense);
            let name = format!("Space {}", space.name);
            title.widget_info(|| WidgetInfo::labeled(WidgetType::Button, memory.is_open(), &name));
            row_background(ui, &title, rect, title.hovered().then_some(SHADE));
            letters.load_for(ui.ctx(), &space.name);
            let place = rect.shrink2(vec2(8.0, 0.0));
            text(ui, place, &space.name, FontId::new(15.0, look::strong()), INK);

            if let Some(update) = update {
                let help = format!(
                    "Hedgewren {} is ready. It is installed when you close the window. This button \
                     closes it now, with all tabs, and opens the new version.",
                    update.version
                );
                if ui.button("Update").on_hover_text(help).clicked() {
                    actions.push(Action::Update);
                }
            }

            if !memory.is_open() {
                return;
            }
            let mut popup = menu(Popup::from_toggle_button_response(&title), ui);
            if std::mem::take(&mut self.asks_for_name) {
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
                    ui.label(format!("Its tabs and bookmarks go to {}.", next.name));
                }
            });
        });
    }

    fn bookmarks(
        &mut self,
        ui: &mut Ui,
        space: u32,
        tabs: &Tabs<Tab>,
        memory: &mut Memory,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let bookmarks: Vec<_> = memory.contents().bookmarks_in(space).cloned().collect();
        let folders: Vec<_> =
            memory.contents().folders(space).into_iter().map(str::to_owned).collect();
        let is_open =
            |bookmark: &Bookmark| tabs.front().is_some_and(|tab| tab.belongs_to(&bookmark.address));

        if bookmarks.is_empty() && memory.is_open() {
            let hint = "Ctrl+D keeps a page here.";
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
            text(ui, rect.shrink2(vec2(8.0, 0.0)), hint, FontId::proportional(12.5), FADED);
        }
        let tiles: Vec<_> = bookmarks.iter().filter(|other| other.folder.is_empty()).collect();
        let width =
            (ui.available_width() - GAP * (TILES_PER_ROW - 1) as f32) / TILES_PER_ROW as f32;
        for row in tiles.chunks(TILES_PER_ROW) {
            ui.horizontal(|ui| {
                for bookmark in row {
                    let sense = Sense::click();
                    let (rect, tile) = ui.allocate_exact_size(vec2(width, TILE_HEIGHT), sense);
                    let fill = if is_open(bookmark) || tile.hovered() { PAPER } else { SHADE };
                    row_background(ui, &tile, rect, Some(fill));
                    icon(ui, rect.center(), bookmark.icon.as_ref(), site(&bookmark.address));
                    self.bookmark(ui, &tile, bookmark, &folders, memory, letters, actions);
                }
            });
        }

        for folder in &folders {
            let key = (space, folder.clone());
            let shows_all = self.open_folders.contains(&key);
            let header = self.folder(ui, folder, shows_all, space, memory, letters);
            if header.clicked() {
                if shows_all {
                    self.open_folders.retain(|other| *other != key);
                } else {
                    self.open_folders.push(key);
                }
            }
            if !shows_all {
                continue;
            }
            for bookmark in bookmarks.iter().filter(|other| other.folder == *folder) {
                let name = name(bookmark);
                letters.load_for(ui.ctx(), name);
                let (rect, link) = row(ui, is_open(bookmark), 14.0);
                let center = pos2(rect.left() + 18.0, rect.center().y);
                icon(ui, center, bookmark.icon.as_ref(), site(&bookmark.address));
                let place = rect.with_min_x(rect.left() + 34.0).with_max_x(rect.right() - 8.0);
                text(ui, place, name, FontId::proportional(13.5), INK);
                self.bookmark(ui, &link, bookmark, &folders, memory, letters, actions);
            }
        }
    }

    /// What a click on a bookmark does, wherever it is.
    #[expect(clippy::too_many_arguments, reason = "each one is a different part of the window")]
    fn bookmark(
        &mut self,
        ui: &Ui,
        response: &Response,
        bookmark: &Bookmark,
        folders: &[String],
        memory: &mut Memory,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let Bookmark { address, space, .. } = bookmark;
        let name = name(bookmark);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, name));
        menu(Popup::context_menu(response), ui).show(|ui| {
            letters.load_for(ui.ctx(), name);
            ui.label(RichText::new(name).family(look::strong()).color(INK));
            let mut folder = None;
            if !bookmark.folder.is_empty() && ui.button("Move to the top").clicked() {
                folder = Some(String::new());
            }
            for other in folders.iter().filter(|other| **other != bookmark.folder) {
                if ui.button(format!("Move to {other}")).clicked() {
                    folder = Some(other.clone());
                }
            }
            let field = Id::new(("new folder", space, address.as_str()));
            folder = folder.or(self.name_field(ui, field, "Move to a new folder", ""));
            if let Some(folder) = folder {
                memory.move_bookmark(*space, address, &folder);
                let folder = folder.trim();
                if !folder.is_empty() {
                    self.open_folders.push((*space, folder.to_owned()));
                }
                ui.close();
            }
            ui.separator();
            if ui.button("Remove bookmark").clicked() {
                memory.toggle_bookmark(*space, "", address, None);
                ui.close();
            }
        });
        if response.clicked() {
            actions.push(Action::OpenBookmark(address.clone()));
        } else if response.middle_clicked() {
            actions.push(Action::OpenInNewTab(address.clone()));
        }
        response.clone().on_hover_text(format!("{name}\n{address}"));
    }

    fn folder(
        &mut self,
        ui: &mut Ui,
        folder: &str,
        is_open: bool,
        space: u32,
        memory: &mut Memory,
        letters: &mut look::MoreLetters,
    ) -> Response {
        letters.load_for(ui.ctx(), folder);
        let (rect, row) = row(ui, false, 0.0);
        row.widget_info(|| {
            WidgetInfo::selected(WidgetType::CollapsingHeader, true, is_open, folder)
        });
        folder_icon(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), FADED);
        let place = rect.with_min_x(rect.left() + 34.0).with_max_x(rect.right() - 24.0);
        let end = text(ui, place, folder, FontId::new(13.5, look::strong()), INK);
        let direction = if is_open { Vec2::DOWN } else { Vec2::RIGHT };
        small_chevron(ui.painter(), pos2(end + 11.0, rect.center().y), direction, FADED);

        menu(Popup::context_menu(&row), ui).show(|ui| {
            let field = Id::new(("folder name", space, folder));
            if let Some(name) = self.name_field(ui, field, "Name of this folder", folder)
                && !name.trim().is_empty()
            {
                memory.rename_folder(space, folder, &name);
                if is_open {
                    self.open_folders.push((space, name.trim().to_owned()));
                }
            }
            ui.separator();
            if ui.button("Take everything out").clicked() {
                memory.rename_folder(space, folder, "");
                ui.close();
            }
        });
        row
    }

    fn tabs(
        &mut self,
        ui: &mut Ui,
        tabs: &Tabs<Tab>,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        ui.spacing_mut().item_spacing.y = 2.0;
        // Scrolling there every time would keep the person from scrolling away.
        let front = Some((tabs.front_index(), tabs.len()));
        let scrolls = std::mem::replace(&mut self.scrolled_to, front) != front;
        for index in tabs.places() {
            let Some(tab) = tabs.get(index) else { continue };
            let label = tab.label();
            letters.load_for(ui.ctx(), &label);
            let is_front = index == tabs.front_index();
            let response = show_tab(ui, index, tab, &label, is_front, actions);
            if is_front && scrolls {
                response.scroll_to_me(None);
            }
        }
        let (rect, new) = row(ui, false, 0.0);
        new.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "New tab"));
        plus(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), FADED);
        let place = rect.with_min_x(rect.left() + 34.0);
        text(ui, place, "New Tab", FontId::proportional(13.5), FADED);
        if new.on_hover_text("New tab (Ctrl+T)").clicked() {
            actions.push(Action::NewTab);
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
            let border = Stroke::new(1.0, FADED);
            let frame = Frame::new().fill(PAPER).stroke(border).corner_radius(5);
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
}

/// Settings, one dot for every space, and the button for a new one.
fn bottom_row(
    ui: &mut Ui,
    spaces: &[Space],
    current: &Space,
    can_add: bool,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if icon_button(ui, "Settings (Ctrl+,)", true, sliders).clicked() {
            actions.push(Action::Settings);
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, "New space", can_add, plus).clicked() {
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
                let color = if is_current { INK } else { FADED.gamma_multiply(0.45) };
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

fn show_tab(
    ui: &mut Ui,
    index: usize,
    tab: &Tab,
    label: &str,
    front: bool,
    actions: &mut Vec<Action>,
) -> Response {
    let (rect, response) = row(ui, front, 0.0);
    response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, front, label));
    let close_center = pos2(rect.right() - 17.0, rect.center().y);
    let close_rect = Rect::from_center_size(close_center, vec2(20.0, 20.0));
    let close = ui.interact(close_rect, response.id.with("close"), Sense::click());
    close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Close {label}")));
    let has_close = front || response.hovered() || close.hovered() || close.has_focus();

    let address = tab.address();
    let center = pos2(rect.left() + 18.0, rect.center().y);
    if tab.page.is_some() {
        icon(ui, center, tab.icon(), address.as_ref().and_then(site));
    } else {
        ui.painter().circle_stroke(center, 5.0, Stroke::new(1.5, FADED));
    }
    let right = if has_close { close_rect.left() - 4.0 } else { rect.right() - 8.0 };
    let place = rect.with_min_x(rect.left() + 34.0).with_max_x(right);
    let color = if tab.is_loading() { FADED } else { INK };
    text(ui, place, label, FontId::proportional(13.5), color);
    if has_close {
        if close.hovered() {
            ui.painter().rect_filled(close_rect, 4.0, if front { SHADE } else { MINT });
        }
        focus_ring(ui, &close, close_rect);
        cross(ui.painter(), close_center, INK);
    }
    if close.clicked() || response.middle_clicked() {
        actions.push(Action::CloseTab(index));
    } else if response.clicked() {
        actions.push(Action::SelectTab(index));
    }
    response.on_hover_text(label)
}

/// A row that can be clicked. The one that stands for what the person sees is white.
fn row(ui: &mut Ui, is_front: bool, indent: f32) -> (Rect, Response) {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let rect = rect.with_min_x(rect.left() + indent);
    let fill = if is_front { Some(PAPER) } else { response.hovered().then_some(SHADE) };
    row_background(ui, &response, rect, fill);
    (rect, response)
}

fn row_background(ui: &Ui, response: &Response, rect: Rect, fill: Option<Color32>) {
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CornerRadius::same(CORNERS), fill);
    }
    focus_ring(ui, response, rect);
}

fn menu<'a>(popup: Popup<'a>, ui: &Ui) -> Popup<'a> {
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .layout(egui::Layout::top_down(Align::Min))
        .style(egui::style::StyleModifier::default())
        .frame(Frame::popup(ui.style()).inner_margin(12))
        .width(250.0)
}

/// Writes one line in the middle of the height of `place`, and returns where it ends.
fn text(ui: &Ui, place: Rect, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = place.width().max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = text.size();
    ui.painter().galley(pos2(place.left(), place.center().y - size.y / 2.0), text, color);
    place.left() + size.x
}

/// Draws the icon of a website, or the first letter of its name if it has none.
fn icon(ui: &Ui, center: Pos2, icon: Option<&Icon>, site: Option<&str>) {
    let rect = Rect::from_center_size(center, Vec2::splat(ICON));
    if !ui.is_rect_visible(rect) {
        return;
    }
    if let Some(icon) = icon {
        let everything = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().image(icon.texture(ui.ctx()), rect, everything, Color32::WHITE);
        return;
    }
    ui.painter().rect_filled(rect, 5.0, FADED);
    let font = FontId::new(12.0, look::strong());
    ui.painter().text(center, Align2::CENTER_CENTER, letter(site), font, PAPER);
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

fn small_chevron(painter: &Painter, center: Pos2, direction: Vec2, color: Color32) {
    let side = direction.rot90() * 3.5;
    let points = [side - direction * 1.75, direction * 1.75, -side - direction * 1.75];
    let points = points.map(|point| center + point).to_vec();
    painter.line(points, Stroke::new(1.5, color));
}

fn folder_icon(painter: &Painter, center: Pos2, color: Color32) {
    let points = [(-7.0, -5.0), (-2.0, -5.0), (0.0, -3.0), (7.0, -3.0), (7.0, 5.5), (-7.0, 5.5)];
    let points = points.map(|(x, y)| center + vec2(x, y)).to_vec();
    painter.add(egui::Shape::closed_line(points, Stroke::new(1.5, color)));
}

fn plus(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    painter.hline(center.x - 5.0..=center.x + 5.0, center.y, stroke);
    painter.vline(center.x, center.y - 5.0..=center.y + 5.0, stroke);
}

/// Two sliders, which stand for the settings.
fn sliders(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    for (y, knob) in [(-3.5, 2.5), (3.5, -2.5)] {
        painter.hline(center.x - 7.0..=center.x + 7.0, center.y + y, stroke);
        painter.circle(center + vec2(knob, y), 2.5, MINT, stroke);
    }
}

/// The button that shows or hides the sidebar.
pub fn sidebar_icon(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let rect = Rect::from_center_size(center, vec2(16.0, 13.0));
    painter.rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Middle);
    painter.vline(rect.left() + 5.5, rect.y_range(), stroke);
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
