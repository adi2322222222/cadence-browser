//! The browser's own parts of the window: the sidebar, buttons, the address, and the start page.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{
    Align, CentralPanel, Color32, Context, CornerRadius, Frame, Id, Key, Margin, Modifiers,
    Painter, Panel, Popup, PopupCloseBehavior, Pos2, Rect, Response, RichText, ScrollArea, Sense,
    Shape, Stroke, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use egui_glow::CallbackFn;
use hedgewren_agent::TabId;
use hedgewren_core::{AddressError, Preset, Tabs, Url, is_onion, parse_address, site};
use hedgewren_engine::{Control, CopyPage, Failure, Found, Page};
use winit::dpi::PhysicalSize;

use crate::agent_card::AgentCard;
use crate::aside::CleanPage;
use crate::controls;
use crate::dots;
use crate::downloads::Downloads;
use crate::downloads_page::{file_row, show_file, show_offer};
use crate::guest::{Answer, Sight};
use crate::hidden::Hidden;
use crate::history::History;
use crate::keeper::Keeper;
use crate::look::{self, CARD, CONTROL, LARGE, LINE, accent, faded, ground, ink, paper, shade};
use crate::memory::{Bar, Kept, Memory, Side};
use crate::meter::Meter;
use crate::motion;
use crate::parts::{self, BUTTON, ROW_HEIGHT, field_menu, icon_button, menu, menu_item, popup};
use crate::remote::{self, Remote};
use crate::shield;
use crate::sidebar::{self, Sidebar};
use crate::start::{Front, StartPage};
use crate::suggest::{self, Suggestion};
use crate::tab::Tab;
use crate::updates::Updates;
use crate::watch::{self, SidebarButton};

pub const FIELD_HEIGHT: f32 = 37.0;
/// The row below the address with one line for each request.
pub const TICKS_HEIGHT: f32 = 15.0;
/// How wide the address in the sidebar gets at most while someone types in it.
const WIDEST_FIELD: f32 = 640.0;
/// How wide the list of suggestions is at least. In the sidebar, the field is too short for most
/// addresses.
const LEAST_SUGGESTION: f32 = 320.0;
/// Room for about four files. The rest can be scrolled to.
const FILES_HEIGHT: f32 = 168.0;
/// The steps of the page's size in a hidden window. They are the ones of Tor Browser.
const ROUND_SIZE: Vec2 = vec2(200.0, 100.0);
pub const TIME_TO_READ: Duration = Duration::from_millis(700);
/// How long a short message stays over the page.
const NOTICE_TIME: Duration = Duration::from_secs(4);

/// Something the person asked for with the browser's own buttons.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(Url),
    /// Goes to the tab that this bookmark opened, or opens one.
    OpenBookmark(Url),
    OpenInNewTab(Url),
    /// Goes to a tab with this website, or opens this page of it.
    OpenRecent(Url),
    /// Takes a website off the ones that someone opened last.
    ForgetRecent(Url),
    /// Puts a page into a folder of this space, together with the tab that it is in.
    Keep {
        page: Kept,
        folder: String,
        tab: Option<usize>,
    },
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    /// Closes all other tabs of this space.
    CloseOthers(usize),
    /// Brings back the tab that someone closed last.
    ReopenTab,
    /// Opens the page of this tab in another one.
    CopyTab(usize),
    ReloadTab(usize),
    MuteTab(usize),
    CopyAddress(Url),
    GoToSpace(u32),
    NewSpace,
    ToggleSidebar,
    Settings,
    History,
    /// The page with everything that was blocked.
    Thornwall,
    /// The page of the settings about that.
    Protection,
    /// The page on which someone can watch a hacked page try to get out.
    BreakIn,
    /// The page of the settings about what takes RAM.
    Developer,
    /// Deletes what websites stored.
    ForgetSites,
    Back,
    Forward,
    Reload,
    /// Opens the page that Hedgewren stopped.
    OpenAnyway,
    OpenInSystemBrowser,
    /// Opens a hidden window, with this page.
    OpenHidden(Option<Url>),
    /// Closes this hidden window and opens a new one, which no website has seen.
    StartAfresh,
    /// Connects a hidden window once more.
    JoinAgain,
    /// Adds the page to the bookmarks, or removes it.
    Bookmark,
    Zoom(Zoom),
    /// Lets the page fill the whole screen, or ends that.
    FillScreen,
    StartFinding,
    /// Looks for this text in the page.
    Find(String),
    /// Goes to the next match, or to the one before.
    FindNext(bool),
    StopFinding,
    /// Turns faster scripts on or off for the site in the tab.
    FastScripts(bool),
    /// Turns the protection off or on for a website.
    Shield {
        site: String,
        is_off: bool,
    },
    /// Changes how much is blocked everywhere.
    Protect(Preset),
    /// The person is done with the address, so typing goes to the page again.
    LeaveAddress,
    SavePage,
    SaveLink(Url),
    SaveImage(Url),
    CopyImage(Url),
    /// The page with all files.
    Downloads,
    /// The answer to a file that a website offers.
    SaveFile(usize),
    SaveFileAs(usize),
    RefuseFile(usize),
    /// Takes a file off the list, or stops it.
    DropFile(usize),
    /// Takes a file away from above the page, but not off the list.
    PutAwayFile(usize),
    OpenFile(usize),
    ShowFile(usize),
    /// Gets a file once more that didn't arrive.
    TryFile(usize),
    ClearFiles,
    OpenFolder,
    /// The answer when closing would lose files.
    CloseNow,
    KeepOpen,
    /// The answer to an agent that wants something.
    AnswerAgent(Answer),
    AgentStop,
    CloseCleanPages,
    CloseCleanPage(TabId),
    /// Shows this clean page of the agent, or the one that it uses at the moment.
    Watch(Option<TabId>),
    /// Goes back to the tab in front.
    StopWatching,
    /// Changes something about remote agents.
    Remote(remote::Wish),
    /// Goes to the tab that the agent uses.
    GoToAgent,
    /// Closes the window, installs the new version and opens that.
    Update,
}

impl Action {
    /// Whether this is about the page of the person, so that they have to see it.
    pub fn needs_own_page(&self) -> bool {
        matches!(
            self,
            Self::Back
                | Self::Forward
                | Self::Reload
                | Self::OpenAnyway
                | Self::Bookmark
                | Self::Zoom(_)
                | Self::FillScreen
                | Self::FastScripts(_)
                | Self::Shield { .. }
                | Self::Protect(_)
                | Self::SavePage
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    Larger,
    Smaller,
    Usual,
}

/// What the browser's own parts only show.
pub struct Sources<'a> {
    pub downloads: &'a Downloads,
    pub updates: &'a Updates,
    pub keeper: &'a Keeper,
    /// The connection, if this is a hidden window.
    pub hidden: Option<&'a Hidden>,
    /// The agent that uses the browser.
    pub sight: Sight<'a>,
    /// The agents that work somewhere else. A hidden window has none.
    pub remote: Option<&'a Remote>,
    /// What takes how much RAM.
    pub meter: &'a Meter,
    /// Returns a function that copies the last picture of the page into the window.
    pub copy_page: &'a dyn Fn() -> Option<CopyPage>,
}

/// What the browser's own parts need to remember between two pictures.
pub struct Chrome {
    /// The person wants to close the window, but files are still arriving.
    pub wants_to_close: bool,
    /// Whether a page gets the whole window.
    pub fills_screen: bool,
    /// A short message over the page, and until when.
    notice: Option<(String, Instant)>,
    address: AddressField,
    sidebar: Sidebar,
    letters: look::MoreLetters,
    start: StartPage,
    questions: Questions,
    /// Where the page goes, in egui's units.
    page_area: Rect,
    /// Whether the page got a new picture that the window doesn't show yet.
    pub is_page_new: bool,
    find: FindBar,
    agent: AgentCard,
}

/// The field for an address or a search. There is only one: on the start page and above other pages,
/// or always in the sidebar.
pub struct AddressField {
    text: String,
    error: Option<AddressError>,
    pub wants_keyboard: bool,
    /// Whether the cursor leaves the field, unless there is something in it already.
    makes_way: bool,
    pub is_in_sidebar: bool,
    /// The part of the window that it covers in the sidebar, and next to it while someone types.
    area: Rect,
    /// Where someone may want to go, and which of these they chose with the keys.
    found: Vec<Suggestion>,
    chosen: Option<usize>,
    /// Where they were before. This is here only while they type.
    history: Option<History>,
}

/// Where the address is, and the tab that it belongs to.
#[derive(Clone, Copy)]
pub enum Spot<'a> {
    StartPage,
    Toolbar(&'a Tab),
    /// The tab in front, and its space.
    Sidebar(&'a Tab, u32),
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
            fills_screen: false,
            notice: None,
            address: AddressField {
                text: String::new(),
                error: None,
                wants_keyboard: false,
                makes_way: false,
                is_in_sidebar: false,
                area: Rect::NOTHING,
                found: Vec::new(),
                chosen: None,
                history: None,
            },
            sidebar: Sidebar::default(),
            letters: look::MoreLetters::default(),
            start: StartPage::default(),
            questions: Questions { files: Vec::new(), asked: Instant::now() },
            // Until the window is drawn, nobody knows the real place.
            page_area: Rect::from_min_size(Pos2::ZERO, ROUND_SIZE * 5.0),
            is_page_new: false,
            find: FindBar {
                is_open: false,
                text: String::new(),
                wants_keyboard: false,
                area: Rect::NOTHING,
            },
            agent: AgentCard::default(),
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

    /// Sets what tabs without a page show.
    pub fn bring_to_front(&mut self, front: Front) {
        self.start.bring_to_front(front);
    }

    /// Puts the cursor in the address field the next time the window is drawn.
    pub fn go_to_address(&mut self) {
        self.address.wants_keyboard = true;
    }

    /// Forgets that the address should get the cursor, because something else comes after all.
    pub fn stay_out_of_address(&mut self) {
        self.address.wants_keyboard = false;
        self.address.makes_way = true;
    }

    /// Shows a short message over the page for a moment.
    pub fn tell(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now() + NOTICE_TIME));
    }

    pub fn forget_notice(&mut self) {
        self.notice = None;
    }

    pub fn toggle_sidebar(&mut self, window_width: f32) {
        self.sidebar.toggle(window_width);
    }

    /// Asks for the name of the space the next time the window is drawn.
    pub fn name_space(&mut self) {
        // A new tab would send what the person types to the address.
        self.stay_out_of_address();
        self.sidebar.ask_for_name();
    }

    /// Opens the field for finding text, with what was in it the last time. Returns that.
    pub fn start_finding(&mut self) -> &str {
        self.find.is_open = true;
        self.find.wants_keyboard = true;
        &self.find.text
    }

    /// Without a page, the settings may be there, and they have a field of their own.
    pub fn start_finding_settings(&mut self) {
        self.start.start_finding();
    }

    pub fn is_finding(&self) -> bool {
        self.find.is_open
    }

    pub fn stop_finding(&mut self) {
        self.find.is_open = false;
        self.find.area = Rect::NOTHING;
    }

    /// Gives the window its colours. `is_dark` says whether other programs are dark.
    pub fn set_colours(&mut self, ctx: &Context, memory: &Memory, space: u32, is_dark: bool) {
        let spaces = memory.contents().spaces();
        let space = spaces.iter().position(|other| other.id == space).unwrap_or(0);
        self.start.set_colours(ctx, &memory.contents().look, space, is_dark);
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
        let sight = &sources.sight;
        let watched = sight.pages.iter().find(|page| Some(page.id) == sight.watched);
        let has_page = watched.is_some() || tabs.front().is_some_and(|tab| tab.page.is_some());
        let is_alone = has_page && self.fills_screen;
        self.sidebar.follow(&memory.contents().look);
        let has_sidebar = !is_alone && self.sidebar.is_shown(root.ctx().content_rect().width());
        self.address.is_in_sidebar = has_sidebar && memory.contents().look.bar == Bar::Sidebar;
        self.address.area = Rect::NOTHING;
        if !has_page {
            self.start.share_keyboard(root.ctx(), memory, &mut self.address);
        }
        if has_sidebar {
            let Self { sidebar, start, address, letters, .. } = self;
            let has_trouble = tabs.front().is_some_and(|tab| Trouble::with(tab).is_some());
            sidebar.front = (!has_page && !has_trouble).then(|| start.name(memory));
            sidebar.show(root, tabs, memory, sources, start, address, letters, &mut actions);
        }
        let space = tabs.space();
        if let Some(page) = watched {
            self.start.put_away();
            self.watch(root, page, is_alone, memory, sources, &mut actions);
        } else if let Some(tab) = tabs.front_mut() {
            if tab.page.is_none() && Trouble::with(tab).is_none() {
                // The scene also goes behind the toolbar, so it comes first.
                self.start.show_aside(root, memory);
                self.start.show_scene(root, memory);
            } else {
                self.start.put_away();
            }
            if !self.address.is_in_sidebar && !is_alone {
                self.toolbar(root, tab, space, memory, sources, &mut actions);
            }
            if !is_alone || self.wants_to_close {
                self.files(root, tab, sources.downloads, &mut actions);
            }
            self.page(root, tab, memory, sources, &mut actions);
        }
        self.show_notice(root.ctx());
        self.agent.show(root, self.page_area, &sources.sight, &mut self.letters, &mut actions);
        actions
    }

    /// Shows a clean page of an agent in place of the tab in front. The person can use it like one of
    /// their own, so it is as large and as sharp as those.
    fn watch(
        &mut self,
        root: &mut Ui,
        clean: &CleanPage,
        is_alone: bool,
        memory: &Memory,
        sources: &Sources,
        actions: &mut Vec<Action>,
    ) {
        let button = match memory.contents().look.side {
            _ if self.address.is_in_sidebar => SidebarButton::None,
            Side::Left => SidebarButton::Left,
            Side::Right => SidebarButton::Right,
        };
        if !is_alone {
            watch::show_bar(root, clean, &sources.sight, button, &mut self.letters, actions);
        }
        if !is_alone || self.wants_to_close {
            self.files(root, clean.tab, sources.downloads, actions);
        }
        self.page_area = root.available_rect_before_wrap();
        root.painter().rect_filled(self.page_area, 0.0, paper());
        if let Some(page) = clean.tab.page.as_ref().filter(|_| !clean.tab.crashed) {
            page.set_scale(root.ctx().pixels_per_point());
            let controls = sources.sight.controls.take();
            let controls = self.use_page(root, page, clean.tab, controls, sources, actions);
            sources.sight.controls.replace(controls);
        }
        watch::show_over_page(root, self.page_area, clean, is_alone);
    }

    fn toolbar(
        &mut self,
        root: &mut Ui,
        tab: &Tab,
        space: u32,
        memory: &Memory,
        sources: &Sources,
        actions: &mut Vec<Action>,
    ) {
        let has_scene = self.start.has_scene();
        let is_left = memory.contents().look.side == Side::Left;
        let fill = if has_scene { Color32::TRANSPARENT } else { ground() };
        let frame =
            Frame::new().fill(fill).inner_margin(Margin { left: 8, right: 8, top: 7, bottom: 0 });
        Panel::top("toolbar").frame(frame).show_separator_line(false).resizable(false).show(
            root,
            |ui| {
                // Without this, the buttons are placed before the row knows how high it is.
                ui.spacing_mut().interact_size.y = FIELD_HEIGHT;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if is_left {
                        sidebar_button(ui, has_scene, actions);
                    }
                    let page = tab.page.as_ref();
                    if page.is_none() {
                        if !is_left {
                            let layout = egui::Layout::right_to_left(Align::Center);
                            ui.with_layout(layout, |ui| sidebar_button(ui, has_scene, actions));
                            return;
                        }
                        // The start page has the address, and there is nowhere to go back to. The
                        // row stays, so that a page has its final size before it opens.
                        ui.add_space(ui.available_width());
                        return;
                    }
                    move_buttons(ui, page, [0, 1, 2], actions);
                    ui.add_space(6.0);

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if !is_left {
                            sidebar_button(ui, has_scene, actions);
                        }
                        let current = tab.address();
                        let more = icon_button(ui, "More", current.is_some(), dots::MORE);
                        if let Some(address) = &current {
                            menu(Popup::from_toggle_button_response(&more), ui)
                                .show(|ui| more_choices(ui, address, page, memory, actions));
                        }
                        if !memory.is_hidden() {
                            let name = "Open in system browser";
                            let leave = icon_button(ui, name, current.is_some(), dots::LEAVE);
                            if leave.clicked() {
                                actions.push(Action::OpenInSystemBrowser);
                            }
                        }
                        zoomed(ui, page, actions);
                        if tab.page.is_some() {
                            ui.add_space(4.0);
                            shield::button(ui, false, tab, memory, actions);
                        }
                        ui.add_space(8.0);
                        if let Some(address) = tab.address() {
                            ribbon(ui, &address, space, memory, actions);
                            if let Some(site) = site(&address).filter(|_| !memory.is_hidden()) {
                                fast_scripts(ui, site, memory, actions);
                            }
                            ui.add_space(2.0);
                        }
                        let Self { address, letters, .. } = self;
                        address.show(ui, Spot::Toolbar(tab), memory, sources, letters, actions);
                    });
                });
                let (row, _) = ui
                    .allocate_exact_size(vec2(ui.available_width(), TICKS_HEIGHT), Sense::hover());
                if tab.page.is_some() {
                    ticks(ui.painter(), row, tab.requests().latest(), 4.0);
                }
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
        // The page with all files already has them.
        let is_listed = tab.page.is_none() && self.start.is_downloads();
        let items = downloads.items().iter().enumerate();
        let items = items.filter(|(_, item)| item.is_new && !is_listed).collect::<Vec<_>>();
        if tab.offers.is_empty() && items.is_empty() && !self.wants_to_close {
            return;
        }
        let can_answer = wait.is_zero();
        if !can_answer {
            root.ctx().request_repaint_after(wait);
        }
        let frame = Frame::new().fill(ground()).inner_margin(Margin::symmetric(16, 8));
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
                    file_row(ui, &[RichText::new(text).color(ink())], |ui| {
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
                        self.letters.load_for(ui.ctx(), &offer.name());
                        show_offer(ui, index, offer, can_answer, actions);
                    }
                    for (index, item) in items {
                        self.letters.load_for(ui.ctx(), &item.name);
                        show_file(ui, index, item, false, actions);
                    }
                });
            },
        );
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
        let all = root.available_rect_before_wrap();
        // In a hidden window, the size of the window is one of the few things left that could tell
        // this computer from another one, so there it is rounded. Tabs without a page do this too,
        // so that the next page has its size before it opens.
        self.page_area = if memory.is_hidden() { rounded(all, scale) } else { all };
        if let Some(trouble) = Trouble::with(tab) {
            trouble.show(root, tab, memory.is_hidden(), actions);
            return;
        }
        let Some(page) = &tab.page else {
            let Self { start, address, letters, .. } = self;
            start.show(root, memory, sources, address, letters, actions);
            return;
        };

        if memory.is_hidden() {
            // The margin of the page. It would cover the picture on the start page.
            root.painter().rect_filled(all, 0.0, ground());
        }
        let controls = std::mem::take(&mut tab.controls);
        let controls = self.use_page(root, page, tab, controls, sources, actions);
        tab.controls = controls;
    }

    /// Shows a page and everything that belongs to it: where a link leads, what someone looks for, and
    /// its menus. Returns those that are still open.
    fn use_page(
        &mut self,
        root: &Ui,
        page: &Page,
        tab: &Tab,
        controls: Vec<Control>,
        sources: &Sources,
        actions: &mut Vec<Action>,
    ) -> Vec<Control> {
        page.resize(self.page_size(root.ctx().pixels_per_point()));
        self.is_page_new |= page.paint();
        if let Some(copy) = page.copy_own_picture().or_else(|| (sources.copy_page)()) {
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
        let show =
            |control| controls::show(root.ctx(), control, page, &from, self.page_area.min, actions);
        controls.into_iter().filter_map(show).collect()
    }

    /// The short message, at the top of the page. Someone can click through it.
    fn show_notice(&mut self, ctx: &Context) {
        let Some((text, until)) = &self.notice else { return };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.notice = None;
            return;
        }
        ctx.request_repaint_after(left);
        let corners = CornerRadius { sw: CARD, se: CARD, ..CornerRadius::ZERO };
        let frame = Frame::new().fill(ground()).corner_radius(corners);
        egui::Area::new(Id::new("notice"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(self.page_area.center_top())
            .show(ctx, |ui| {
                frame.inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                    ui.set_max_width(self.page_area.width() - 48.0);
                    ui.label(RichText::new(text).color(ink()));
                });
            });
    }
}

impl AddressField {
    /// How many letters someone typed so far.
    pub fn letters(&self) -> usize {
        self.text.chars().count()
    }

    /// Lets someone go on typing after they clicked on something else. Call it in the same drawing.
    pub fn keep_keyboard(&self, ui: &Ui) {
        let id = Id::new("address");
        ui.memory_mut(|memory| {
            if memory.had_focus_last_frame(id) {
                memory.request_focus(id);
            }
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        spot: Spot,
        memory: &Memory,
        sources: &Sources,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        let id = Id::new("address");
        // An agent can open a page while the cursor still waits here on the start page.
        if std::mem::take(&mut self.makes_way) && self.text.is_empty() {
            ui.memory_mut(|memory| memory.surrender_focus(id));
        }
        let editing = ui.memory(|memory| memory.has_focus(id));
        if editing {
            self.move_choice(ui);
        } else {
            self.stop_suggesting();
        }
        let current = match spot {
            Spot::StartPage => None,
            Spot::Toolbar(tab) | Spot::Sidebar(tab, _) => tab.address(),
        };
        let known_site = current.as_ref().and_then(site).map(str::to_owned);
        let whole = current.as_ref().map_or_else(String::new, ToString::to_string);
        let (corners, margin) = match spot {
            // Room for the magnifying glass.
            Spot::StartPage => (LARGE, Margin { left: 48, right: 18, top: 15, bottom: 15 }),
            // Room for the ribbon.
            Spot::Sidebar(..) if current.is_some() && !editing => {
                (CARD, Margin { left: 12, right: 32, top: 7, bottom: 7 })
            }
            Spot::Toolbar(_) | Spot::Sidebar(..) => (CARD, Margin::symmetric(12, 7)),
        };
        if !editing && self.error.is_none() {
            self.text = match (spot, &current) {
                (Spot::Sidebar(..), Some(address)) => {
                    let room = ui.available_width() - f32::from(margin.left + margin.right);
                    short_address(ui, address, room)
                }
                _ => whole.clone(),
            };
        }
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
            let job = address_text(text.as_str(), known_site.as_deref().filter(|_| !editing));
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let frame = Frame::new()
            .fill(paper())
            .corner_radius(corners)
            .inner_margin(margin)
            .stroke(Stroke::new(LINE, if editing { faded() } else { paper() }));
        ui.visuals_mut().weak_text_color = Some(faded());
        let needed = parts::width(ui, &self.text, look::body()) + 12.0;
        let field = TextEdit::singleline(&mut self.text)
            .id(id)
            .hint_text("Search or type an address")
            .frame(frame)
            .desired_width(f32::INFINITY)
            .layouter(&mut layouter);
        let output = if let Spot::Sidebar(_, space) = spot {
            let size = vec2(ui.available_width(), FIELD_HEIGHT);
            let (place, _) = ui.allocate_exact_size(size, Sense::hover());
            let window = ui.ctx().content_rect().shrink(8.0);
            let is_left = place.center().x < window.center().x;
            let room =
                if is_left { window.right() - place.left() } else { place.right() - window.left() };
            // What someone types would hardly fit into the sidebar, so the field grows with it.
            let wide = if editing { needed + f32::from(margin.left + margin.right) } else { 0.0 };
            let wide = wide.min(WIDEST_FIELD).min(room).max(place.width());
            let left = if is_left { place.left() } else { place.right() - wide };
            let area = egui::Area::new(id.with("area"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos2(left, place.top()))
                .constrain(false);
            let area = area.show(ui.ctx(), |ui| {
                ui.set_width(wide);
                let output = field.show(ui);
                if let Some(address) = current.filter(|_| !editing) {
                    let end = output.response.response.rect.right_center();
                    let place = Rect::from_center_size(end - vec2(18.0, 0.0), Vec2::splat(BUTTON));
                    let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
                    ribbon(&mut ui, &address, space, memory, actions);
                }
                output
            });
            self.area = area.response.rect;
            area.inner
        } else {
            field.show(ui)
        };
        let response = output.response.response;
        response.widget_info(|| WidgetInfo::text_edit(true, "", &self.text, "Address"));
        if let Spot::StartPage = spot {
            let glass = pos2(response.rect.left() + 26.0, response.rect.center().y);
            dots::draw(ui.painter(), glass, faded(), dots::SEARCH);
        }

        if std::mem::take(&mut self.wants_keyboard) {
            response.request_focus();
        }
        if response.gained_focus() {
            if !editing && self.error.is_none() {
                // The sidebar showed only a part of it.
                self.text = whole;
            }
            select_everything(ui, id, &self.text);
        }
        if field_menu(ui, &response, &mut self.text, false) || response.changed() {
            self.error = None;
            self.suggest(memory, sources.keeper);
            // Now the field may need another width.
            ui.ctx().request_repaint();
        }
        self.suggestions(ui, &response, letters, actions);
        if response.lost_focus() {
            self.error = None;
            if ui.input(|input| input.key_pressed(Key::Enter)) {
                let chosen = self.chosen.and_then(|index| self.found.get(index));
                if let Some(page) = chosen {
                    actions.push(Action::Open(page.address.clone()));
                    return;
                }
                match parse_address(&self.text, memory.contents().search) {
                    Ok(url) => actions.push(Action::Open(url)),
                    Err(AddressError::Empty) => {}
                    Err(error) => {
                        self.error = Some(error);
                        self.wants_keyboard = true;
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
}

/// The pages that the browser suggests while someone types.
impl AddressField {
    fn suggest(&mut self, memory: &Memory, keeper: &Keeper) {
        self.chosen = None;
        self.found.clear();
        if memory.is_open() {
            // It is in a file, so it is read only once.
            let history = self.history.get_or_insert_with(|| keeper.history());
            self.found = suggest::find(&self.text, memory.contents(), history);
        }
    }

    fn stop_suggesting(&mut self) {
        self.found.clear();
        self.chosen = None;
        self.history = None;
    }

    /// Goes through the list with the arrow keys. Before the first page and after the last one, what
    /// the person typed counts.
    fn move_choice(&mut self, ui: &Ui) {
        let count = self.found.len();
        if count == 0 {
            return;
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let (down, up) = (pressed(Key::ArrowDown), pressed(Key::ArrowUp));
        let place = self.chosen.unwrap_or(count);
        let place = match (down, up) {
            (true, false) => (place + 1) % (count + 1),
            (false, true) => (place + count) % (count + 1),
            _ => place,
        };
        self.chosen = Some(place).filter(|place| *place < count);
    }

    fn suggestions(
        &mut self,
        ui: &Ui,
        field: &Response,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        if self.found.is_empty() || self.error.is_some() || Popup::is_any_open(ui.ctx()) {
            return;
        }
        let popup = Popup::from_response(field)
            .id(field.id.with("suggestions"))
            .open(true)
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .frame(Frame::popup(ui.style()).inner_margin(6))
            .gap(6.0)
            .width(field.rect.width().max(LEAST_SUGGESTION));
        let mut wanted = None;
        popup.show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (index, page) in self.found.iter().enumerate() {
                letters.load_for(ui.ctx(), &page.title);
                // The field loses the keyboard as soon as someone lets go, and the list with it.
                if show_suggestion(ui, page, self.chosen == Some(index)) {
                    wanted = Some(page.address.clone());
                }
            }
        });
        if let Some(address) = wanted {
            actions.push(Action::Open(address));
            field.surrender_focus();
            self.stop_suggesting();
        }
    }
}

/// Returns whether someone presses on it.
fn show_suggestion(ui: &mut Ui, page: &Suggestion, is_chosen: bool) -> bool {
    let address = page.address.as_str();
    let name = if page.title.is_empty() { address } else { &page.title };
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, row) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{name}, {address}");
    row.widget_info(|| WidgetInfo::selected(WidgetType::Link, true, is_chosen, &label));
    let fill = (is_chosen || row.hovered()).then_some(shade());
    parts::row_background(ui, &row, rect, fill);
    let center = pos2(rect.left() + 18.0, rect.center().y);
    let site = site(&page.address);
    sidebar::icon(ui, center, page.icon.as_ref(), site);
    let mut place = rect.with_min_x(rect.left() + 36.0).with_max_x(rect.right() - 10.0);
    if page.is_bookmark {
        place.max.x -= 14.0;
        let center = pos2(rect.right() - 15.0, rect.center().y);
        dots::draw(ui.painter(), center, faded(), dots::FULL_RIBBON);
    }
    // The address gets what the title leaves, but always enough to see whose page it is.
    let least = parts::width(ui, site.unwrap_or_default(), look::small()) + 12.0;
    let room = place.with_max_x((place.right() - least).max(place.center().x));
    let end = parts::text(ui, room, name, look::row(), ink());
    if !page.title.is_empty() {
        let address = address.split_once("://").map_or(address, |(_, address)| address);
        let address = address.strip_suffix('/').unwrap_or(address);
        let place = place.with_min_x(end + 10.0);
        parts::text(ui, place, address, look::small(), faded());
    }
    row.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_pressed())
}

impl FindBar {
    fn show(&mut self, ctx: &Context, page: Rect, found: Option<Found>, actions: &mut Vec<Action>) {
        let area = egui::Area::new(Id::new("find"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(page.right_top() + vec2(-16.0, 0.0));
        let corners = CornerRadius { sw: CARD, se: CARD, ..CornerRadius::ZERO };
        let frame = Frame::new().fill(ground()).corner_radius(corners).inner_margin(8);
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
                        |ui| ui.label(RichText::new(count).color(ink())),
                    );
                    let can_move = found.is_some_and(|found| found.total > 0);
                    if icon_button(ui, "Previous (Shift+F3)", can_move, dots::UP).clicked() {
                        actions.push(Action::FindNext(false));
                    }
                    if icon_button(ui, "Next (F3)", can_move, dots::DOWN).clicked() {
                        actions.push(Action::FindNext(true));
                    }
                    if icon_button(ui, "Close (Esc)", true, dots::CROSS).clicked() {
                        actions.push(Action::StopFinding);
                    }
                });
            });
        });
        self.area = area.response.rect;
    }

    fn field(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let id = Id::new("find text");
        let frame =
            Frame::new().fill(paper()).corner_radius(CONTROL).inner_margin(Margin::symmetric(9, 5));
        ui.visuals_mut().weak_text_color = Some(faded());
        let field = TextEdit::singleline(&mut self.text)
            .id(id)
            .hint_text("Find in page")
            .text_color(ink())
            .frame(frame)
            .desired_width(200.0);
        let response = ui.add(field);
        response.widget_info(|| WidgetInfo::text_edit(true, "", &self.text, "Find in page"));
        if std::mem::take(&mut self.wants_keyboard) {
            response.request_focus();
            select_everything(ui, id, &self.text);
        }
        if field_menu(ui, &response, &mut self.text, false) || response.changed() {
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
pub fn select_everything(ui: &Ui, id: Id, text: &str) {
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let everything = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(everything));
    state.store(ui.ctx(), id);
}

/// The part of the window that a page gets in a hidden window. Many people have the same one,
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

/// Everything about the page in front on one card, for the sidebar: its address, the buttons for it,
/// and what was blocked. It has the same height without a page, so that nothing below it moves.
pub fn side_controls(
    ui: &mut Ui,
    address: &mut AddressField,
    (tab, space): (&Tab, u32),
    memory: &Memory,
    sources: &Sources,
    letters: &mut look::MoreLetters,
    actions: &mut Vec<Action>,
) {
    let page = tab.page.as_ref();
    let back = ui.painter().add(Shape::Noop);
    let card = ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        address.show(ui, Spot::Sidebar(tab, space), memory, sources, letters, actions);
        let row = ui.horizontal(|ui| {
            ui.add_space(2.0);
            move_buttons(ui, page, [0, 1, 2], actions);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(2.0);
                let current = tab.address();
                let more = icon_button(ui, "More", current.is_some(), dots::MORE);
                if let Some(address) = &current {
                    menu(Popup::from_toggle_button_response(&more), ui).width(320.0).show(|ui| {
                        more_choices(ui, address, page, memory, actions);
                        if let Some(site) = site(address).filter(|_| !memory.is_hidden()) {
                            ui.separator();
                            fast_scripts_choice(ui, site, memory, actions);
                        }
                    });
                }
                zoomed(ui, page, actions);
                if page.is_some() {
                    shield::button(ui, true, tab, memory, actions);
                }
            });
        });
        let width = row.response.rect.width();
        let (row, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
        if page.is_some() {
            ticks(ui.painter(), row.shrink2(vec2(12.0, 0.0)), tab.requests().latest(), 4.0);
        }
    });
    ui.painter().set(back, Shape::rect_filled(card.response.rect, CARD, paper()));
}

/// Back, forward and reload. `order` says in which order to add them.
fn move_buttons(ui: &mut Ui, page: Option<&Page>, order: [usize; 3], actions: &mut Vec<Action>) {
    let buttons = [
        ("Back (Alt+Left)", page.is_some_and(Page::can_go_back), dots::BACK, Action::Back),
        (
            "Forward (Alt+Right)",
            page.is_some_and(Page::can_go_forward),
            dots::FORWARD,
            Action::Forward,
        ),
        ("Reload (Ctrl+R)", page.is_some(), dots::RELOAD, Action::Reload),
    ];
    for (name, is_enabled, icon, action) in order.map(|index| buttons[index].clone()) {
        if icon_button(ui, name, is_enabled, icon).clicked() {
            actions.push(action);
        }
    }
}

/// The button that adds a page to the bookmarks, or removes it.
fn ribbon(ui: &mut Ui, address: &Url, space: u32, memory: &Memory, actions: &mut Vec<Action>) {
    let (name, icon) = if memory.contents().has_bookmark(space, address) {
        ("Remove from bookmarks (Ctrl+D)", dots::FULL_RIBBON)
    } else {
        ("Add to bookmarks (Ctrl+D)", dots::RIBBON)
    };
    if icon_button(ui, name, true, icon).clicked() {
        actions.push(Action::Bookmark);
    }
}

/// What someone can do with a page and that they don't need all the time.
fn more_choices(
    ui: &mut Ui,
    address: &Url,
    page: Option<&Page>,
    memory: &Memory,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 1.0;
    if menu_item(ui, "Hidden window", "Ctrl+Shift+N", true) {
        actions.push(Action::OpenHidden(None));
    }
    for (name, keys, action) in [
        ("Find in the page", "Ctrl+F", Action::StartFinding),
        ("Save the page", "Ctrl+S", Action::SavePage),
        ("Copy address", "", Action::CopyAddress(address.clone())),
        ("Full screen", "F11", Action::FillScreen),
        ("Downloads", "Ctrl+J", Action::Downloads),
        ("Developer", "F12", Action::Developer),
        ("Open in system browser", "", Action::OpenInSystemBrowser),
    ] {
        // From a hidden window, no way leads to a program that goes to the internet directly.
        let is_out = memory.is_hidden() && matches!(action, Action::OpenInSystemBrowser);
        if !is_out && menu_item(ui, name, keys, page.is_some()) {
            actions.push(action);
        }
    }
    let Some(page) = page else { return };
    ui.separator();
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label("Zoom");
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, "Larger (Ctrl+Plus)", true, dots::PLUS).clicked() {
                actions.push(Action::Zoom(Zoom::Larger));
            }
            let usual = ui.button(percent(page)).on_hover_text("Usual size (Ctrl+0)");
            if usual.clicked() {
                actions.push(Action::Zoom(Zoom::Usual));
            }
            if icon_button(ui, "Smaller (Ctrl+Minus)", true, dots::MINUS).clicked() {
                actions.push(Action::Zoom(Zoom::Smaller));
            }
        });
    });
}

/// Says that the page is larger or smaller than usual. A click ends that.
fn zoomed(ui: &mut Ui, page: Option<&Page>, actions: &mut Vec<Action>) {
    let Some(page) = page.filter(|page| page.zoom() != 1.0) else { return };
    let text = RichText::new(percent(page)).font(look::small());
    if ui.button(text).on_hover_text("Back to the usual size (Ctrl+0)").clicked() {
        actions.push(Action::Zoom(Zoom::Usual));
    }
}

fn percent(page: &Page) -> String {
    format!("{:.0}%", page.zoom() * 100.0)
}

/// The address in few letters. Where not even the site fits, its end counts: everyone can choose
/// the beginning, and it can look like the name of another site.
fn short_address(ui: &Ui, address: &Url, room: f32) -> String {
    let (Some(host), Some(site)) = (address.host_str(), site(address)) else {
        return address.to_string();
    };
    let start = if address.scheme() == "https" { "" } else { "http://" };
    let port = address.port().map_or_else(String::new, |port| format!(":{port}"));
    let fits = |text: &String| parts::width(ui, text, look::bold(look::body())) <= room;
    [host, site]
        .map(|name| format!("{start}{name}{port}"))
        .into_iter()
        .find(fits)
        .or_else(|| {
            let letters = site.char_indices().skip(1);
            letters.map(|(index, _)| format!("…{}{port}", &site[index..])).find(fits)
        })
        .unwrap_or_default()
}

/// The button for the JIT, and what it says about it.
fn fast_scripts(ui: &mut Ui, site: &str, memory: &Memory, actions: &mut Vec<Action>) {
    let is_on = memory.has_fast_scripts(site);
    let (name, icon) = if is_on {
        ("Faster scripts are on", dots::FULL_BOLT)
    } else {
        ("Faster scripts are off", dots::BOLT)
    };
    let button = icon_button(ui, name, true, icon);
    popup(&button, ui).show(|ui| fast_scripts_choice(ui, site, memory, actions));
}

fn fast_scripts_choice(ui: &mut Ui, site: &str, memory: &Memory, actions: &mut Vec<Action>) {
    let is_on = memory.has_fast_scripts(site);
    let title = if is_on { "on" } else { "off" };
    let title = format!("Faster scripts are {title} for {site}");
    ui.label(look::heading(title));
    ui.label(
        "Heavy pages need them to run well, and some don't work without them. They also give an \
         attacker more to work with, so they come on by themselves only when you come back to \
         a site. On the first visit, turn them on if you trust it.",
    );
    ui.add_space(6.0);
    if ui.button(if is_on { "Turn off and reload" } else { "Turn on and reload" }).clicked() {
        actions.push(Action::FastScripts(!is_on));
        ui.close();
    }
}

/// One tick for every request, in order: up if it was sent, down and in the accent if it was blocked.
fn ticks(painter: &Painter, row: Rect, requests: &[bool], spacing: f32) {
    let middle = row.center().y;
    painter.hline(row.x_range(), middle, Stroke::new(1.0, shade()));
    let spacing = spacing.min(row.width() / requests.len().max(1) as f32).max(1.0);
    let shown = (row.width() / spacing) as usize;
    let latest = &requests[requests.len().saturating_sub(shown)..];
    let width = (spacing * 0.4).max(1.0);
    for (index, blocked) in latest.iter().enumerate() {
        let x = row.left() + (index as f32 + 0.5) * spacing;
        if *blocked {
            painter.vline(x, middle..=row.bottom() - 1.0, Stroke::new(width, accent()));
        } else {
            painter.vline(x, row.top() + 2.0..=middle, Stroke::new(width, faded()));
        }
    }
}

/// Why a tab shows a message from the browser and not a page.
enum Trouble {
    Crashed,
    Failed(Failure),
    /// The address exists only inside the Tor network, and this isn't a hidden window.
    Elsewhere,
}

impl Trouble {
    fn with(tab: &Tab) -> Option<Self> {
        if tab.crashed { Some(Self::Crashed) } else { tab.failure().map(Self::Failed) }
    }

    fn show(&self, root: &mut Ui, tab: &Tab, is_hidden: bool, actions: &mut Vec<Action>) {
        let address = tab.address();
        let site = address.as_ref().and_then(site).unwrap_or("The site");
        let is_elsewhere = !is_hidden && !matches!(self, Self::Crashed) && is_onion(site);
        let (title, text) = match if is_elsewhere { &Self::Elsewhere } else { self } {
            Self::Elsewhere => (
                "This address opens in a hidden window".to_owned(),
                format!(
                    "{site} exists only inside the Tor network, and this window goes to the \
                     internet directly. Nobody was asked for the address."
                ),
            ),
            Self::Failed(Failure::NoAnswer) if is_hidden => (
                format!("{site} didn't answer"),
                "The site may be down, or it refuses visitors from the Tor network, or a relay on \
                 the way was too slow. Reload to try again."
                    .to_owned(),
            ),
            Self::Crashed => (
                "This page crashed".to_owned(),
                "Your other tabs still work. Reload to try again, or open the page in another \
                 browser."
                    .to_owned(),
            ),
            // There is no way around this one, because people take it when they are in a hurry.
            Self::Failed(Failure::Certificate) => (
                format!("{site} can't prove who it is"),
                "Someone could be pretending to be this site to read what you type, or its \
                 certificate ran out or was never made public. Hedgewren can't tell which, so it \
                 doesn't open the page. Try again later, or from another network."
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
            Self::Failed(Failure::Escape) => (
                "Hedgewren stopped this page".to_owned(),
                format!(
                    "An AI agent ran a script in the page before, and that page now wanted to take \
                     you to {site}, where it had never been. Somebody may have tricked the agent \
                     into sending something along. Nothing was sent there. If you were on your way \
                     there yourself, open it."
                ),
            ),
            Self::Failed(Failure::Harmful) => (
                format!("{site} is known to do harm"),
                "It is on a list of websites that cheat people, or that spread harmful programs. \
                 Nothing was sent there. If you came here from a message, somebody may be trying \
                 to trick you."
                    .to_owned(),
            ),
        };
        CentralPanel::default().frame(Frame::new().fill(ground()).inner_margin(48)).show(
            root,
            |ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(620.0);
                    ui.heading(title);
                    ui.label(text);
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let mut offers = vec![("Reload", Action::Reload)];
                    if is_elsewhere {
                        offers =
                            vec![("Open a hidden window", Action::OpenHidden(address.clone()))];
                    }
                    let is_stopped = matches!(
                        self,
                        Self::Failed(Failure::Blocked | Failure::Harmful | Failure::Escape)
                    );
                    if is_stopped {
                        offers = vec![("Open anyway", Action::OpenAnyway)];
                    }
                    if tab.page.as_ref().is_some_and(|page| page.can_go_back()) {
                        offers.push(("Go back", Action::Back));
                    }
                    // The better way out comes first.
                    if matches!(self, Self::Failed(Failure::Harmful)) {
                        offers.reverse();
                    }
                    for (name, action) in offers {
                        if ui.button(name).clicked() {
                            actions.push(action);
                        }
                    }
                    if matches!(self, Self::Crashed)
                        && !is_hidden
                        && ui.button("Open in system browser").clicked()
                    {
                        actions.push(Action::OpenInSystemBrowser);
                    }
                });
            },
        );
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
    painter.rect_filled(rect, CornerRadius { ne: CARD, ..CornerRadius::ZERO }, paper());
    painter.galley(rect.min + vec2(10.0, 5.0), text, ink());
    motion::mark(ui.ctx(), layer.id, rect, egui::epaint::util::hash(status));
}

/// Lays out an address so that the part that says whose site it is stands out.
fn address_text(text: &str, site: Option<&str>) -> LayoutJob {
    let part = |color, font_id| TextFormat { color, font_id, ..TextFormat::default() };
    let quiet = part(faded(), look::body());
    let mut job = LayoutJob::default();
    // The site is the last thing before the port or path, so look for it from the end of the host.
    let host_start = text.find("://").map_or(0, |index| index + 3);
    let host_end = text[host_start..].find(['/', '?', '#']).map_or(text.len(), |i| host_start + i);
    match site.and_then(|site| Some((text[..host_end].rfind(site)?, site.len()))) {
        Some((start, length)) => {
            job.append(&text[..start], 0.0, quiet.clone());
            job.append(&text[start..start + length], 0.0, part(ink(), look::bold(look::body())));
            job.append(&text[start + length..], 0.0, quiet);
        }
        None => job.append(text, 0.0, part(ink(), look::body())),
    }
    job.wrap.max_rows = 1;
    job
}

/// Shows or hides the sidebar. On a picture, the button has the colour of the sidebar.
pub fn sidebar_button(ui: &mut Ui, has_scene: bool, actions: &mut Vec<Action>) {
    let back = ui.painter().add(Shape::Noop);
    let button = icon_button(ui, "Sidebar (F9)", true, dots::SIDEBAR);
    if has_scene && !button.hovered() {
        ui.painter().set(back, Shape::rect_filled(button.rect, CONTROL, ground()));
    }
    if button.clicked() {
        actions.push(Action::ToggleSidebar);
    }
}

/// Whether the browser's own parts need the pointer at `position`, rather than the page.
pub fn wants_pointer(ctx: &Context, chrome: &Chrome, tab: Option<&Tab>, position: Pos2) -> bool {
    let page_shown = tab.is_some_and(Tab::shows_page);
    let covered = tab.is_some_and(|tab| !tab.controls.is_empty()) || ctx.any_popup_open();
    // Someone who makes the sidebar wider drags its edge across the page.
    let dragging = ctx.dragged_id().is_some();
    !page_shown
        || covered
        || dragging
        || !chrome.page_area.contains(position)
        || chrome.find.area.contains(position)
        || chrome.address.area.contains(position)
        || chrome.agent.area().contains(position)
}

#[cfg(test)]
mod tests {
    use hedgewren_engine::EventLoopWaker;

    use super::*;
    use crate::memory::Look;

    struct Waker;

    impl EventLoopWaker for Waker {
        fn clone_box(&self) -> Box<dyn EventLoopWaker> {
            Box::new(Self)
        }

        fn wake(&self) {}
    }

    /// The start page has a picture whatever the settings are, and nothing may cover it. Only the
    /// small parts of the page are on top.
    #[test]
    fn nothing_covers_the_picture_on_the_start_page() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1240.0, 765.0));
        let presets = [Preset::Standard, Preset::Strict].into_iter();
        for (preset, bar) in presets.flat_map(|preset| [(preset, Bar::Top), (preset, Bar::Sidebar)])
        {
            let folder = tempfile::tempdir().unwrap();
            let mut memory = Memory::open_at(folder.path().to_owned());
            memory.set_preset(preset);
            memory.set_look(Look { bar, ..Look::default() });
            // On Windows, the news would be next to the page.
            memory.set_news(crate::news::latest());
            let ctx = Context::default();
            look::apply(&ctx);
            let (mut chrome, mut tabs) = (Chrome::default(), Tabs::new(Tab::default()));
            let sources = Sources {
                downloads: &Downloads::new(Box::new(Waker)),
                updates: &Updates::new(Box::new(Waker)),
                keeper: &Keeper::new(),
                hidden: None,
                remote: None,
                sight: Sight::default(),
                meter: &Meter::new(Box::new(Waker)),
                copy_page: &|| None,
            };
            let mut show = || {
                let input = egui::RawInput { screen_rect: Some(window), ..Default::default() };
                let mut output = ctx.run_ui(input, |root| {
                    chrome.show(root, &mut tabs, &mut memory, &sources);
                });
                // Nobody draws it, and egui checks that.
                output.textures_delta.clear();
                output
            };
            show();
            let output = show();
            // A sidebar must not be wider than its room, because the page pays for that.
            assert_eq!(chrome.page_area.width(), 1000.0, "{preset:?}, {bar:?}");

            let shapes: Vec<_> = output.shapes.into_iter().map(|shape| shape.shape).collect();
            // Letters and icons are all in the default texture.
            // The sidebar has a smaller one.
            let is_picture = |shape: &Shape| {
                let covers = shape.visual_bounding_rect().contains_rect(chrome.page_area);
                covers && shape.texture_id() != Default::default()
            };
            let picture = shapes.iter().position(is_picture).expect("there is no picture");
            for shape in &shapes[picture + 1..] {
                // An empty text has no size at all. The sidebar has a ground of its own.
                let shape = shape.visual_bounding_rect();
                let area = shape.intersect(chrome.page_area);
                let is_small = !shape.is_positive() || !area.is_positive() || area.area() < 1e5;
                assert!(is_small, "{preset:?}, {bar:?}: {area:?} covers the picture");
            }
        }
    }

    /// Whatever the width is, someone sees whose page it is, and not only what that site chose to
    /// put in front of its name.
    #[test]
    fn a_short_address_ends_with_the_site() {
        let ctx = Context::default();
        look::apply(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let short =
                |address: &str, room| short_address(ui, &Url::parse(address).unwrap(), room);
            let address = "https://www.bank.com.evil.example/bank.com?q=1";
            assert_eq!(short(address, 500.0), "www.bank.com.evil.example");
            assert_eq!(short(address, 120.0), "evil.example");
            assert_eq!(short("http://evil.example:8080/", 500.0), "http://evil.example:8080");
            let end = short("https://www-bank-com-sign-in-here.example/", 120.0);
            assert!(end.starts_with('…') && end.ends_with("here.example"), "{end}");
        });
        output.textures_delta.clear();
    }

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
        let strong = job.sections.iter().find(|part| part.format.color == ink()).unwrap();
        let range = &strong.byte_range;
        job.text[range.start.0..range.end.0].to_owned()
    }

    #[test]
    fn pages_of_hidden_windows_have_round_sizes() {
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
