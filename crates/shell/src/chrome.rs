//! The browser's own parts of the window: tabs, buttons, the address, and the start page.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{
    Align, Button, CentralPanel, Color32, Context, CornerRadius, FontId, Frame, Id, Key, Margin,
    Painter, Panel, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use egui_glow::CallbackFn;
use hedgewren_core::{AddressError, Search, Tabs, Url, is_program, parse_address, site};
use hedgewren_engine::{Download, Failure, Found, WindowSurface};
use winit::dpi::PhysicalSize;

use crate::controls;
use crate::downloads::{self, Downloads, State};
use crate::look::{self, BAIZE, BRASS, CHALK, DEEP, FADED, INK, LIFTED, MIST};
use crate::memory::{Memory, Preset};
use crate::start::StartPage;
use crate::tab::{RequestLog, Tab};
use crate::updates::Updates;

const TAB_HEIGHT: f32 = 34.0;
const TAB_WIDTH: std::ops::RangeInclusive<f32> = 84.0..=220.0;
const BUTTON: f32 = 32.0;
const FIELD_HEIGHT: f32 = 37.0;
/// Room for about four files. The rest can be scrolled to.
const FILES_HEIGHT: f32 = 168.0;
/// The steps of the page's size with the strict preset. They are the ones of Tor Browser.
const ROUND_SIZE: egui::Vec2 = vec2(200.0, 100.0);
const TIME_TO_READ: Duration = Duration::from_millis(700);

/// Something the person asked for with the browser's own buttons.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(Url),
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    Back,
    Forward,
    Reload,
    /// Opens the page that Hedgewren stopped.
    OpenAnyway,
    OpenInSystemBrowser,
    /// Adds the page to the bookmarks, or removes it.
    Bookmark,
    /// Looks for this text in the page.
    Find(String),
    /// Goes to the next match, or to the one before.
    FindNext(bool),
    StopFinding,
    /// Turns faster scripts on or off for the site in the tab.
    FastScripts(bool),
    /// The person is done with the address, so typing goes to the page again.
    LeaveAddress,
    /// The answer to a file that a website offers.
    SaveFile(usize),
    RefuseFile(usize),
    /// Takes a file off the list, or stops it.
    DropFile(usize),
    ShowFile(usize),
    /// The answer when closing would lose files.
    CloseNow,
    KeepOpen,
    /// Closes the window, installs the new version and opens that.
    Update,
}

/// What the browser's own parts only show.
pub struct Sources<'a> {
    pub session: &'a RequestLog,
    pub downloads: &'a Downloads,
    pub updates: &'a Updates,
    pub surface: &'a WindowSurface,
}

/// What the browser's own parts need to remember between two pictures.
pub struct Chrome {
    /// The person wants to close the window, but files are still arriving.
    pub wants_to_close: bool,
    /// The text in the address field.
    address: String,
    error: Option<AddressError>,
    wants_address: bool,
    letters: look::MoreLetters,
    start: StartPage,
    questions: Questions,
    /// Where the page goes, in egui's units.
    page_area: Rect,
    find: FindBar,
}

/// The files that the tab in front offers, and since when.
struct Questions {
    files: Vec<Arc<Path>>,
    asked: Instant,
}

impl Questions {
    /// How long the person has to wait before they can answer. Otherwise a page could make someone
    /// click in a place where a question then appears, or swap the file under their pointer.
    fn wait(&mut self, files: Vec<Arc<Path>>) -> Duration {
        if self.files != files {
            *self = Self { files, asked: Instant::now() };
        }
        TIME_TO_READ.saturating_sub(self.asked.elapsed())
    }
}

/// The field over the page that looks for text in it.
struct FindBar {
    is_open: bool,
    text: String,
    wants_keyboard: bool,
    area: Rect,
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            wants_to_close: false,
            address: String::new(),
            error: None,
            wants_address: false,
            letters: look::MoreLetters::default(),
            start: StartPage::default(),
            questions: Questions { files: Vec::new(), asked: Instant::now() },
            // Until the window is drawn, nobody knows the real place.
            page_area: Rect::from_min_size(Pos2::ZERO, ROUND_SIZE * 5.0),
            find: FindBar {
                is_open: false,
                text: String::new(),
                wants_keyboard: false,
                area: Rect::NOTHING,
            },
        }
    }
}

impl Chrome {
    pub fn page_area(&self) -> Rect {
        self.page_area
    }

    /// The size of the page in pixels.
    pub fn page_size(&self, scale: f32) -> PhysicalSize<u32> {
        let size = self.page_area.size() * scale;
        PhysicalSize::new(size.x.round() as u32, size.y.round() as u32)
    }

    /// Whether tabs without a page show the settings or the start page.
    pub fn show_settings(&mut self, settings: bool) {
        self.start.show_settings(settings);
    }

    /// Puts the cursor in the address field the next time the window is drawn.
    pub fn go_to_address(&mut self) {
        self.wants_address = true;
    }

    /// Opens the field for finding text, with what was in it the last time. Returns that.
    pub fn start_finding(&mut self) -> &str {
        self.find.is_open = true;
        self.find.wants_keyboard = true;
        &self.find.text
    }

    pub fn is_finding(&self) -> bool {
        self.find.is_open
    }

    pub fn stop_finding(&mut self) {
        self.find.is_open = false;
        self.find.area = Rect::NOTHING;
    }

    /// Draws everything and returns what the person asked for.
    pub fn show(
        &mut self,
        root: &mut Ui,
        tabs: &mut Tabs<Tab>,
        memory: &mut Memory,
        sources: &Sources,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        self.tab_strip(root, tabs, sources.updates, &mut actions);
        if let Some(tab) = tabs.front_mut() {
            self.toolbar(root, tab, memory, &mut actions);
            self.files(root, tab, sources.downloads, &mut actions);
            self.page(root, tab, memory, sources, &mut actions);
        }
        actions
    }

    fn tab_strip(
        &mut self,
        root: &mut Ui,
        tabs: &Tabs<Tab>,
        updates: &Updates,
        actions: &mut Vec<Action>,
    ) {
        let frame =
            Frame::new().fill(DEEP).inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 0 });
        Panel::top("tabs").frame(frame).show_separator_line(false).resizable(false).show(
            root,
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if let Some(update) = updates.ready() {
                    let button = Panel::right("update").frame(Frame::NONE);
                    button.show_separator_line(false).exact_size(72.0).show(ui, |ui| {
                        ui.add_space(1.0);
                        let help = format!(
                            "Hedgewren {} is ready. It is installed when you close the window. This \
                             button closes it now, with all tabs, and opens the new version.",
                            update.version
                        );
                        if ui.button("Update").on_hover_text(help).clicked() {
                            actions.push(Action::Update);
                        }
                    });
                }
                let space = (ui.available_width() - BUTTON) / tabs.len().max(1) as f32 - 2.0;
                let width = space.clamp(*TAB_WIDTH.start(), *TAB_WIDTH.end());
                ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (index, tab) in tabs.iter().enumerate() {
                                let label = tab.label();
                                self.letters.load_for(ui.ctx(), &label);
                                let front = index == tabs.front_index();
                                show_tab(ui, index, tab, &label, front, width, actions);
                            }
                            let new = icon_button(
                                ui,
                                "New tab (Ctrl+T)",
                                true,
                                |painter, center, color| {
                                    let stroke = Stroke::new(1.6, color);
                                    painter.hline(
                                        center.x - 5.5..=center.x + 5.5,
                                        center.y,
                                        stroke,
                                    );
                                    painter.vline(
                                        center.x,
                                        center.y - 5.5..=center.y + 5.5,
                                        stroke,
                                    );
                                },
                            );
                            if new.clicked() {
                                actions.push(Action::NewTab);
                            }
                        });
                    });
            },
        );
    }

    fn toolbar(&mut self, root: &mut Ui, tab: &Tab, memory: &Memory, actions: &mut Vec<Action>) {
        let frame =
            Frame::new().fill(BAIZE).inner_margin(Margin { left: 8, right: 8, top: 7, bottom: 0 });
        Panel::top("toolbar").frame(frame).show_separator_line(false).resizable(false).show(
            root,
            |ui| {
                // Without this, the buttons are placed before the row knows how high it is.
                ui.spacing_mut().interact_size.y = FIELD_HEIGHT;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let page = tab.page.as_ref();
                    let back = page.is_some_and(|page| page.can_go_back());
                    if icon_button(ui, "Back (Alt+Left)", back, |p, c, color| {
                        chevron(p, c, -1.0, color)
                    })
                    .clicked()
                    {
                        actions.push(Action::Back);
                    }
                    let forward = page.is_some_and(|page| page.can_go_forward());
                    if icon_button(ui, "Forward (Alt+Right)", forward, |p, c, color| {
                        chevron(p, c, 1.0, color)
                    })
                    .clicked()
                    {
                        actions.push(Action::Forward);
                    }
                    if icon_button(ui, "Reload (Ctrl+R)", page.is_some(), reload_icon).clicked() {
                        actions.push(Action::Reload);
                    }
                    ui.add_space(6.0);

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let leave = icon_button(
                            ui,
                            "Open in system browser",
                            tab.address().is_some(),
                            leave_icon,
                        );
                        if leave.clicked() {
                            actions.push(Action::OpenInSystemBrowser);
                        }
                        if tab.page.is_some() {
                            ui.add_space(4.0);
                            blocked_count(ui, tab.requests());
                        }
                        ui.add_space(8.0);
                        if let Some(address) = tab.address() {
                            let (name, icon): (_, fn(&Painter, Pos2, Color32)) =
                                if memory.contents().has_bookmark(&address) {
                                    ("Remove from bookmarks (Ctrl+D)", full_ribbon)
                                } else {
                                    ("Add to bookmarks (Ctrl+D)", empty_ribbon)
                                };
                            if icon_button(ui, name, true, icon).clicked() {
                                actions.push(Action::Bookmark);
                            }
                            if let Some(site) = site(&address) {
                                fast_scripts(ui, site, memory, actions);
                            }
                            ui.add_space(2.0);
                        }
                        let search = memory.contents().search;
                        self.address_field(ui, tab, search, actions);
                    });
                });
                let (row, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 15.0), Sense::hover());
                ticks(ui.painter(), row, tab.requests().latest(), 4.0);
            },
        );
    }

    /// One row for every file: what the person can decide, and how far it is.
    fn files(
        &mut self,
        root: &mut Ui,
        tab: &Tab,
        downloads: &Downloads,
        actions: &mut Vec<Action>,
    ) {
        let wait = self.questions.wait(tab.offers.iter().map(|offer| offer.id().clone()).collect());
        if tab.offers.is_empty() && downloads.items().is_empty() {
            return;
        }
        let can_answer = wait.is_zero();
        if !can_answer {
            root.ctx().request_repaint_after(wait);
        }
        let frame = Frame::new().fill(DEEP).inner_margin(Margin::symmetric(16, 8));
        Panel::top("files").frame(frame).show_separator_line(true).resizable(false).show(
            root,
            |ui| {
                if self.wants_to_close {
                    let text = match downloads.unfinished() {
                        1 => "Hedgewren closes as soon as this file is here.".to_owned(),
                        count => {
                            format!("Hedgewren closes as soon as these {count} files are here.")
                        }
                    };
                    file_row(ui, &[RichText::new(text).color(CHALK)], |ui| {
                        if ui.button("Close now").clicked() {
                            actions.push(Action::CloseNow);
                        }
                        if ui.button("Keep open").clicked() {
                            actions.push(Action::KeepOpen);
                        }
                    });
                }
                let list = ScrollArea::vertical().max_height(FILES_HEIGHT);
                list.min_scrolled_height(FILES_HEIGHT).show(ui, |ui| {
                    for (index, offer) in tab.offers.iter().enumerate() {
                        self.letters.load_for(ui.ctx(), &offer.name);
                        show_offer(ui, index, offer, can_answer, actions);
                    }
                    for (index, item) in downloads.items().iter().enumerate() {
                        self.letters.load_for(ui.ctx(), &item.name);
                        show_file(ui, index, item, actions);
                    }
                });
            },
        );
    }

    fn address_field(&mut self, ui: &mut Ui, tab: &Tab, search: Search, actions: &mut Vec<Action>) {
        let id = Id::new("address");
        let editing = ui.memory(|memory| memory.has_focus(id));
        let current = tab.address();
        if !editing && self.error.is_none() {
            self.address = current.as_ref().map_or_else(String::new, ToString::to_string);
        }
        let known_site = current.as_ref().and_then(site).map(str::to_owned);
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
            let job = address_text(text.as_str(), known_site.as_deref().filter(|_| !editing));
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let frame = Frame::new()
            .fill(CHALK)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 7))
            .stroke(Stroke::new(2.0, if editing { MIST } else { CHALK }));
        ui.visuals_mut().weak_text_color = Some(FADED);
        let field = TextEdit::singleline(&mut self.address)
            .id(id)
            .hint_text("Search or type an address")
            .frame(frame)
            .desired_width(f32::INFINITY)
            .layouter(&mut layouter);
        let output = field.show(ui);
        let response = output.response.response;
        response.widget_info(|| WidgetInfo::text_edit(true, "", &self.address, "Address"));

        if std::mem::take(&mut self.wants_address) {
            response.request_focus();
        }
        if response.gained_focus() {
            select_everything(ui, id, &self.address);
        }
        if response.changed() {
            self.error = None;
        }
        if response.lost_focus() {
            self.error = None;
            if ui.input(|input| input.key_pressed(Key::Enter)) {
                match parse_address(&self.address, search) {
                    Ok(url) => actions.push(Action::Open(url)),
                    Err(AddressError::Empty) => {}
                    Err(error) => {
                        self.error = Some(error);
                        self.wants_address = true;
                    }
                }
            } else if ui.input(|input| input.key_pressed(Key::Escape)) {
                actions.push(Action::LeaveAddress);
            }
        }
        if let Some(error) = self.error {
            egui::Popup::from_response(&response)
                .id(id.with("error"))
                .open(true)
                .gap(6.0)
                .show(|ui| ui.label(error.to_string()));
        }
    }

    fn page(
        &mut self,
        root: &mut Ui,
        tab: &mut Tab,
        memory: &mut Memory,
        sources: &Sources,
        actions: &mut Vec<Action>,
    ) {
        let scale = root.ctx().pixels_per_point();
        self.page_area = root.available_rect_before_wrap();
        if memory.contents().preset == Preset::Strict {
            root.painter().rect_filled(self.page_area, 0.0, DEEP);
            self.page_area = rounded(self.page_area, scale);
        }
        if let Some(trouble) = Trouble::with(tab) {
            trouble.show(root, tab, actions);
            return;
        }
        let Some(page) = &tab.page else {
            self.start.show(root, memory, sources, actions);
            return;
        };

        page.resize(self.page_size(scale));
        page.paint();
        if let Some(copy) = sources.surface.copy_page() {
            root.painter().add(egui::PaintCallback {
                rect: self.page_area,
                callback: Arc::new(CallbackFn::new(move |info, painter| {
                    let place = info.viewport_in_pixels();
                    copy(
                        painter.gl(),
                        [place.left_px, place.from_bottom_px, place.width_px, place.height_px],
                    );
                })),
            });
        }
        if let Some(status) = page.status() {
            show_status(root, self.page_area, &status);
        }
        if self.find.is_open {
            self.find.show(root.ctx(), self.page_area, page.found(), actions);
        }
        let from = tab.address().as_ref().and_then(site).unwrap_or("This page").to_owned();
        let controls = std::mem::take(&mut tab.controls).into_iter();
        tab.controls = controls
            .filter_map(|control| {
                controls::show(root.ctx(), control, page, &from, self.page_area.min)
            })
            .collect();
    }
}

impl FindBar {
    fn show(&mut self, ctx: &Context, page: Rect, found: Option<Found>, actions: &mut Vec<Action>) {
        let area = egui::Area::new(Id::new("find"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(page.right_top() + vec2(-16.0, 0.0));
        let corners = CornerRadius { nw: 0, ne: 0, sw: 7, se: 7 };
        let frame = Frame::new().fill(BAIZE).corner_radius(corners).inner_margin(8);
        let area = area.show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.spacing_mut().interact_size.y = BUTTON;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    self.field(ui, actions);
                    let count = match found {
                        None => "",
                        Some(_) if self.text.trim().is_empty() => "",
                        Some(Found { total: 0, .. }) => "Not found",
                        Some(Found { current, total }) => &format!("{current} of {total}"),
                    };
                    let place = vec2(92.0, BUTTON);
                    ui.allocate_ui_with_layout(
                        place,
                        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                        |ui| ui.label(RichText::new(count).color(CHALK)),
                    );
                    let can_move = found.is_some_and(|found| found.total > 0);
                    let up = |p: &Painter, c, color| vertical_chevron(p, c, 1.0, color);
                    if icon_button(ui, "Previous (Shift+F3)", can_move, up).clicked() {
                        actions.push(Action::FindNext(false));
                    }
                    let down = |p: &Painter, c, color| vertical_chevron(p, c, -1.0, color);
                    if icon_button(ui, "Next (F3)", can_move, down).clicked() {
                        actions.push(Action::FindNext(true));
                    }
                    if icon_button(ui, "Close (Esc)", true, cross).clicked() {
                        actions.push(Action::StopFinding);
                    }
                });
            });
        });
        self.area = area.response.rect;
    }

    fn field(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let id = Id::new("find text");
        let frame = Frame::new()
            .fill(CHALK)
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(9, 5));
        ui.visuals_mut().weak_text_color = Some(FADED);
        let field = TextEdit::singleline(&mut self.text)
            .id(id)
            .hint_text("Find in page")
            .text_color(INK)
            .frame(frame)
            .desired_width(200.0);
        let response = ui.add(field);
        response.widget_info(|| WidgetInfo::text_edit(true, "", &self.text, "Find in page"));
        if std::mem::take(&mut self.wants_keyboard) {
            response.request_focus();
            select_everything(ui, id, &self.text);
        }
        if response.changed() {
            actions.push(Action::Find(self.text.clone()));
        }
        if response.lost_focus() {
            if ui.input(|input| input.key_pressed(Key::Enter)) {
                let forward = !ui.input(|input| input.modifiers.shift);
                actions.push(Action::FindNext(forward));
                response.request_focus();
            } else if ui.input(|input| input.key_pressed(Key::Escape)) {
                actions.push(Action::StopFinding);
            }
        }
    }
}

/// Selects the text of a field, so that typing replaces it.
fn select_everything(ui: &Ui, id: Id, text: &str) {
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let everything = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(everything));
    state.store(ui.ctx(), id);
}

fn show_tab(
    ui: &mut Ui,
    index: usize,
    tab: &Tab,
    label: &str,
    front: bool,
    width: f32,
    actions: &mut Vec<Action>,
) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, TAB_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, front, label));
    let close_center = pos2(rect.right() - 17.0, rect.center().y);
    let close_rect = Rect::from_center_size(close_center, vec2(20.0, 20.0));
    let close = ui.interact(close_rect, response.id.with("close"), Sense::click());
    close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Close {label}")));
    let under_pointer = response.hovered() || close.hovered();

    let fill = match (front, under_pointer) {
        (true, _) => BAIZE,
        (false, true) => LIFTED,
        (false, false) => Color32::TRANSPARENT,
    };
    let corners = CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 };
    let painter = ui.painter();
    painter.rect_filled(rect, corners, fill);
    focus_ring(ui, &response, rect);
    focus_ring(ui, &close, close_rect);

    let color = if front { CHALK } else { MIST };
    let mut job = LayoutJob::simple_singleline(label.to_owned(), FontId::proportional(13.5), color);
    let right = if front || under_pointer { close_rect.left() - 4.0 } else { rect.right() - 12.0 };
    job.wrap.max_width = right - rect.left() - 12.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let position = pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0);
    let shown = if tab.is_loading() && !front { color.gamma_multiply(0.6) } else { color };
    painter.galley_with_override_text_color(position, text, shown);

    if front || under_pointer {
        if close.hovered() {
            painter.rect_filled(close_rect, 4.0, if front { LIFTED } else { DEEP });
        }
        cross(painter, close_center, color);
    }
    if front {
        response.scroll_to_me(None);
    }
    if close.clicked() || response.middle_clicked() {
        actions.push(Action::CloseTab(index));
    } else if response.on_hover_text(label).clicked() {
        actions.push(Action::SelectTab(index));
    }
}

/// The part of the window that a page gets with the strict preset. Many people have the same one,
/// whatever the size of their window is.
fn rounded(area: Rect, scale: f32) -> Rect {
    let round = |length: f32, step: f32| {
        // Very small windows need smaller steps.
        let step = if length < step { step / 10.0 } else { step };
        (length / step).floor() * step
    };
    let size = vec2(round(area.width(), ROUND_SIZE.x), round(area.height(), ROUND_SIZE.y));
    // Between two pixels, the picture would be blurred.
    let corner = (area.min + (area.size() - size) / 2.0) * scale;
    Rect::from_min_size(pos2(corner.x.floor(), corner.y.floor()) / scale, size)
}

/// The button for the JIT, and what it says about it.
fn fast_scripts(ui: &mut Ui, site: &str, memory: &Memory, actions: &mut Vec<Action>) {
    let is_on = memory.contents().has_fast_scripts(site);
    let (name, icon): (_, fn(&Painter, Pos2, Color32)) = if is_on {
        ("Faster scripts are on", full_bolt)
    } else {
        ("Faster scripts are off", empty_bolt)
    };
    let button = icon_button(ui, name, true, icon);
    let popup = egui::Popup::from_toggle_button_response(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(Frame::popup(ui.style()).inner_margin(14))
        .gap(6.0)
        .width(320.0);
    popup.show(|ui| {
        let title = if is_on { "on" } else { "off" };
        let title = format!("Faster scripts are {title} for {site}");
        ui.label(RichText::new(title).family(look::strong()).color(CHALK));
        ui.label(
            "Games, editors and other heavy pages need them to run well, and some don't work \
             without them. They also give an attacker more to work with, so turn them on only for \
             sites you trust.",
        );
        if memory.contents().preset == Preset::Strict {
            ui.label(
                "Strict protection keeps them off everywhere. You can change that in Settings.",
            );
            return;
        }
        ui.add_space(6.0);
        if ui.button(if is_on { "Turn off and reload" } else { "Turn on and reload" }).clicked() {
            actions.push(Action::FastScripts(!is_on));
            ui.close();
        }
    });
}

/// How many requests of this page were ads or trackers.
fn blocked_count(ui: &mut Ui, requests: &RequestLog) {
    let color = if requests.blocked > 0 { BRASS } else { MIST };
    let text = RichText::new(format!("{} blocked", requests.blocked)).color(color);
    ui.label(text).on_hover_text(match requests.blocked {
        0 => format!(
            "This page asked for {} addresses. None of them is on the block lists.",
            requests.total
        ),
        blocked => format!(
            "This page asked for {} addresses. {blocked} of them belong to ads or trackers, so Hedgewren \
             never contacted them.",
            requests.total
        ),
    });
}

/// One tick for every request, in order: up if it was sent, down and gold if it was blocked.
pub fn ticks(painter: &Painter, row: Rect, requests: &[bool], spacing: f32) {
    let middle = row.center().y;
    painter.hline(row.x_range(), middle, Stroke::new(1.0, LIFTED));
    let spacing = spacing.min(row.width() / requests.len().max(1) as f32).max(1.0);
    let shown = (row.width() / spacing) as usize;
    let latest = &requests[requests.len().saturating_sub(shown)..];
    let width = (spacing * 0.4).max(1.0);
    for (index, blocked) in latest.iter().enumerate() {
        let x = row.left() + (index as f32 + 0.5) * spacing;
        if *blocked {
            painter.vline(x, middle..=row.bottom() - 1.0, Stroke::new(width, BRASS));
        } else {
            painter.vline(x, row.top() + 2.0..=middle, Stroke::new(width, MIST));
        }
    }
}

/// A row with text on the left and buttons on the right.
fn file_row(ui: &mut Ui, text: &[RichText], buttons: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            buttons(ui);
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for part in text {
                    ui.label(part.clone());
                }
            });
        });
    });
}

/// Asks whether to keep a file that a website sent.
fn show_offer(
    ui: &mut Ui,
    index: usize,
    offer: &Download,
    can_answer: bool,
    actions: &mut Vec<Action>,
) {
    let sender = downloads::sender(offer).unwrap_or_else(|| "This page".to_owned());
    let sender = downloads::short(&sender);
    let size = offer.size.map_or_else(String::new, |size| format!("({})", downloads::size(size)));
    let text = [
        RichText::new(format!("{sender} wants to give you the file")).color(MIST),
        RichText::new(downloads::short(&offer.name)).family(look::strong()).color(CHALK),
        RichText::new(size).color(MIST),
    ];
    let is_program = is_program(&offer.name);
    file_row(ui, &text, |ui| {
        if ui.add_enabled(can_answer, Button::new("Don't save")).clicked() {
            actions.push(Action::RefuseFile(index));
        }
        let save = if is_program { "Save program" } else { "Save" };
        if ui.add_enabled(can_answer, Button::new(save)).clicked() {
            actions.push(Action::SaveFile(index));
        }
    });
    if is_program {
        let warning = format!(
            "This is a program. Once you open it, it can do anything on this computer, so save it \
             only if you trust {sender}."
        );
        ui.label(RichText::new(warning).color(CHALK));
        ui.add_space(4.0);
    }
}

fn show_file(ui: &mut Ui, index: usize, item: &downloads::Item, actions: &mut Vec<Action>) {
    let state = match &item.state {
        State::Arriving(download) => {
            // Nothing else tells the window that more of the file is here.
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            let (_, length) = download.progress();
            match download.size {
                Some(size) => {
                    format!("is arriving: {} of {}", downloads::size(length), downloads::size(size))
                }
                None => format!("is arriving: {} so far", downloads::size(length)),
            }
        }
        State::Moving => "is on its way to your Downloads folder.".to_owned(),
        State::Saved(_) => "is in your Downloads folder.".to_owned(),
        State::Failed(why) => format!("isn't saved. {why}"),
    };
    let text = [
        RichText::new(downloads::short(&item.name)).family(look::strong()).color(CHALK),
        RichText::new(state).color(MIST),
    ];
    file_row(ui, &text, |ui| match &item.state {
        State::Arriving(_) => {
            if ui.button("Stop").clicked() {
                actions.push(Action::DropFile(index));
            }
        }
        State::Moving => {}
        State::Saved(_) | State::Failed(_) => {
            if ui.button("Clear").clicked() {
                actions.push(Action::DropFile(index));
            }
            if matches!(item.state, State::Saved(_)) && ui.button("Show folder").clicked() {
                actions.push(Action::ShowFile(index));
            }
        }
    });
}

/// Why a tab shows a message from the browser and not a page.
enum Trouble {
    Crashed,
    Failed(Failure),
}

impl Trouble {
    fn with(tab: &Tab) -> Option<Self> {
        if tab.crashed { Some(Self::Crashed) } else { tab.failure().map(Self::Failed) }
    }

    fn show(&self, root: &mut Ui, tab: &Tab, actions: &mut Vec<Action>) {
        let address = tab.address();
        let site = address.as_ref().and_then(site).unwrap_or("The site");
        let (title, text) = match self {
            Self::Crashed => (
                "This page crashed".to_owned(),
                "Your other tabs still work. Reload to try again, or open the page in another \
                 browser."
                    .to_owned(),
            ),
            // There is no way around this one, because people take it when they are in a hurry.
            Self::Failed(Failure::Certificate) => (
                format!("{site} can't prove who it is"),
                "Someone could be pretending to be this site to read what you type, or its owner \
                 let its certificate run out. Hedgewren can't tell which, so it doesn't open the \
                 page. Try again later, or from another network."
                    .to_owned(),
            ),
            Self::Failed(Failure::Circles) => (
                format!("{site} leads nowhere"),
                "The site keeps sending Hedgewren from one address to the next, and none of them \
                 has a page."
                    .to_owned(),
            ),
            Self::Failed(Failure::NoAnswer) => (
                format!("{site} didn't answer"),
                "Check the address and your internet connection. The site may also be down, or \
                 not encrypt its connections, which Hedgewren insists on."
                    .to_owned(),
            ),
            Self::Failed(Failure::Blocked) => (
                "Hedgewren stopped this page".to_owned(),
                format!(
                    "Another page wanted to take you to {site}. It is on the lists of ads and \
                     trackers, or it belongs to your own computer or network, which websites \
                     should leave alone. Nothing was sent there. If you were just signing in to a \
                     program, open it."
                ),
            ),
        };
        CentralPanel::default().frame(Frame::new().fill(DEEP).inner_margin(48)).show(root, |ui| {
            ui.vertical(|ui| {
                ui.set_max_width(620.0);
                ui.heading(title);
                ui.label(text);
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let is_blocked = matches!(self, Self::Failed(Failure::Blocked));
                if is_blocked {
                    if ui.button("Open anyway").clicked() {
                        actions.push(Action::OpenAnyway);
                    }
                } else if ui.button("Reload").clicked() {
                    actions.push(Action::Reload);
                }
                let can_go_back = tab.page.as_ref().is_some_and(|page| page.can_go_back());
                if can_go_back && ui.button("Go back").clicked() {
                    actions.push(Action::Back);
                }
                if matches!(self, Self::Crashed) && ui.button("Open in system browser").clicked() {
                    actions.push(Action::OpenInSystemBrowser);
                }
            });
        });
    }
}

/// Shows where a link leads, in the corner of the page.
fn show_status(ui: &Ui, area: Rect, status: &str) {
    let mut job = address_text(status, None);
    job.wrap.max_width = area.width() * 0.6;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = text.size() + vec2(20.0, 10.0);
    let rect = Rect::from_min_size(area.left_bottom() - vec2(0.0, size.y), size);
    let layer = egui::LayerId::new(egui::Order::Foreground, Id::new("status"));
    let painter = ui.ctx().layer_painter(layer);
    painter.rect_filled(rect, CornerRadius { ne: 6, ..CornerRadius::ZERO }, CHALK);
    painter.galley(rect.min + vec2(10.0, 5.0), text, INK);
}

/// Lays out an address so that the part that says whose site it is stands out.
fn address_text(text: &str, site: Option<&str>) -> LayoutJob {
    let part = |color, family| TextFormat {
        color,
        font_id: FontId::new(14.5, family),
        ..TextFormat::default()
    };
    let quiet = part(FADED, egui::FontFamily::Proportional);
    let mut job = LayoutJob::default();
    // The site is the last thing before the port or path, so look for it from the end of the host.
    let host_start = text.find("://").map_or(0, |index| index + 3);
    let host_end = text[host_start..].find(['/', '?', '#']).map_or(text.len(), |i| host_start + i);
    match site.and_then(|site| Some((text[..host_end].rfind(site)?, site.len()))) {
        Some((start, length)) => {
            job.append(&text[..start], 0.0, quiet.clone());
            job.append(&text[start..start + length], 0.0, part(INK, look::strong()));
            job.append(&text[start + length..], 0.0, quiet);
        }
        None => job.append(text, 0.0, part(INK, egui::FontFamily::Proportional)),
    }
    job.wrap.max_rows = 1;
    job
}

fn icon_button(
    ui: &mut Ui,
    name: &str,
    enabled: bool,
    draw: impl Fn(&Painter, Pos2, Color32),
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 6.0, LIFTED);
    }
    focus_ring(ui, &response, rect);
    let color = if enabled { CHALK } else { MIST.gamma_multiply(0.45) };
    draw(ui.painter(), rect.center(), color);
    response.on_hover_text(name)
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        let stroke = Stroke::new(2.0, CHALK);
        ui.painter().rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
    }
}

fn chevron(painter: &Painter, center: Pos2, direction: f32, color: Color32) {
    let points = [(-2.5, -5.5), (3.0, 0.0), (-2.5, 5.5)];
    let points = points.map(|(x, y)| center + vec2(x * direction, y)).to_vec();
    painter.add(Shape::line(points, Stroke::new(1.8, color)));
}

/// Points up, or down if `direction` is negative.
fn vertical_chevron(painter: &Painter, center: Pos2, direction: f32, color: Color32) {
    let points = [(-5.5, 2.5), (0.0, -3.0), (5.5, 2.5)];
    let points = points.map(|(x, y)| center + vec2(x, y * direction)).to_vec();
    painter.add(Shape::line(points, Stroke::new(1.8, color)));
}

fn cross(painter: &Painter, center: Pos2, color: Color32) {
    for side in [-1.0, 1.0] {
        let corner = vec2(3.6, 3.6 * side);
        painter.line_segment([center - corner, center + corner], Stroke::new(1.4, color));
    }
}

/// The ribbon that marks a page in a book.
const RIBBON: [(f32, f32); 5] = [(-4.5, -6.5), (4.5, -6.5), (4.5, 6.5), (0.0, 2.5), (-4.5, 6.5)];

fn empty_ribbon(painter: &Painter, center: Pos2, color: Color32) {
    let points = RIBBON.map(|(x, y)| center + vec2(x, y)).to_vec();
    painter.add(Shape::closed_line(points, Stroke::new(1.6, color)));
}

fn full_ribbon(painter: &Painter, center: Pos2, color: Color32) {
    // Only shapes without a notch can be filled, so this is the two halves of it.
    for side in [-1.0, 1.0] {
        let half = [(0.0, -6.5), (4.5, -6.5), (4.5, 6.5), (0.0, 2.5)];
        let points = half.map(|(x, y)| center + vec2(x * side, y)).to_vec();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }
    empty_ribbon(painter, center, color);
    painter.vline(center.x, center.y - 6.5..=center.y + 2.5, Stroke::new(1.6, color));
}

/// The upper half of a lightning bolt. The lower half is the same, turned around.
const BOLT: [(f32, f32); 3] = [(2.0, -7.5), (-5.0, 1.2), (-0.6, 1.2)];

fn empty_bolt(painter: &Painter, center: Pos2, color: Color32) {
    let upper = BOLT.map(|(x, y)| center + vec2(x, y));
    let lower = BOLT.map(|(x, y)| center - vec2(x, y));
    painter.add(Shape::closed_line([upper, lower].concat(), Stroke::new(1.4, color)));
}

fn full_bolt(painter: &Painter, center: Pos2, color: Color32) {
    for side in [-1.0, 1.0] {
        let half = [(2.0, -7.5), (-5.0, 1.2), (0.6, 1.2)];
        let points = half.map(|(x, y)| center + vec2(x, y) * side).to_vec();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }
    empty_bolt(painter, center, color);
}

fn reload_icon(painter: &Painter, center: Pos2, color: Color32) {
    let radius = 5.8;
    let point = |angle: f32| center + vec2(angle.cos(), angle.sin()) * radius;
    // Most of a circle that ends at the arrow.
    let arc = (0..=24).map(|step| point(0.35 + step as f32 / 24.0 * 5.0)).collect();
    painter.add(Shape::line(arc, Stroke::new(1.7, color)));
    // The head points along the circle.
    let end = 5.35_f32;
    let ahead = vec2(-end.sin(), end.cos());
    let outward = vec2(end.cos(), end.sin());
    let tip = point(end) + ahead * 4.4;
    let head = vec![tip, point(end) + outward * 3.8, point(end) - outward * 3.8];
    painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
}

/// A window with an arrow that leaves it.
fn leave_icon(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| center + vec2(*x, *y)).collect();
        painter.add(Shape::line(points, stroke));
    };
    line(&[(-0.5, -5.5), (-5.5, -5.5), (-5.5, 5.5), (5.5, 5.5), (5.5, 0.5)]);
    line(&[(-0.5, 0.5), (6.0, -6.0)]);
    line(&[(2.0, -6.0), (6.0, -6.0), (6.0, -2.0)]);
}

/// Whether the browser's own parts need the pointer at `position`, rather than the page.
pub fn wants_pointer(ctx: &Context, chrome: &Chrome, tab: Option<&Tab>, position: Pos2) -> bool {
    let page_shown = tab.is_some_and(Tab::shows_page);
    let covered = tab.is_some_and(|tab| !tab.controls.is_empty()) || ctx.any_popup_open();
    !page_shown
        || covered
        || !chrome.page_area.contains(position)
        || chrome.find.area.contains(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swapped_file_makes_the_person_wait_again() {
        let file = |name: &str| Arc::from(Path::new(name));
        let mut questions = Questions { files: Vec::new(), asked: Instant::now() };
        for files in [vec![file("a")], vec![file("b")], vec![file("b"), file("c")], vec![]] {
            questions.wait(files.clone());
            questions.asked -= TIME_TO_READ;
            assert_eq!(questions.wait(files), Duration::ZERO);
        }
        // Going to another tab and back counts as a new question.
        assert!(questions.wait(vec![file("a")]) > Duration::ZERO);
        questions.asked -= TIME_TO_READ;
        assert!(questions.wait(vec![file("b")]) > Duration::ZERO);
    }

    /// The part of an address that is drawn to stand out.
    fn standing_out(text: &str) -> String {
        let url = Url::parse(text).unwrap();
        let job = address_text(text, site(&url));
        let strong = job.sections.iter().find(|part| part.format.color == INK).unwrap();
        let range = &strong.byte_range;
        job.text[range.start.0..range.end.0].to_owned()
    }

    #[test]
    fn strict_pages_have_round_sizes() {
        let size = |width, height, scale| {
            let area = Rect::from_min_size(pos2(0.0, 86.0), vec2(width, height));
            let rounded = rounded(area, scale);
            assert!(area.contains_rect(rounded));
            (rounded.width().round(), rounded.height().round())
        };
        assert_eq!(size(1200.0, 714.0, 1.0), (1200.0, 700.0));
        assert_eq!(size(1199.0, 699.0, 1.25), (1000.0, 600.0));
        assert_eq!(size(1536.0, 730.0, 1.5), (1400.0, 700.0));
        assert_eq!(size(420.0, 77.0, 1.0), (400.0, 70.0));
    }

    #[test]
    fn the_site_stands_out_and_not_a_copy_of_it() {
        assert_eq!(standing_out("https://login.example.com/a"), "example.com");
        assert_eq!(standing_out("https://bank.com.evil.example/bank.com"), "evil.example");
        assert_eq!(standing_out("https://example.com/example.com"), "example.com");
    }
}
