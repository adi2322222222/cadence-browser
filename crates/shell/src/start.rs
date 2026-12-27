//! What a tab without a page shows: the start page, the settings, the history and the files. The
//! browser draws them itself, so they load nothing.

use std::time::Duration;

use egui::layers::ShapeIdx;
use egui::{
    Align, CentralPanel, Context, Frame, Id, Layout, Margin, Painter, Panel, Pos2, Rect, RichText,
    ScrollArea, TextStyle, TextWrapMode, Ui, WidgetText, pos2, vec2,
};
use hedgewren_vault::Error;
use zeroize::Zeroizing;

use crate::birds::{self, Birds, Stage};
use crate::break_in_page::BreakInPage;
use crate::chrome::{Action, AddressField, Sources, Spot};
use crate::customise;
use crate::dots;
use crate::downloads_page;
use crate::hidden;
use crate::history_page::HistoryPage;
use crate::keeper::Keeper;
use crate::look::{self, LARGE, ground, ink};
use crate::memory::{Flock, Light, Look, Memory, Title};
use crate::motion;
use crate::news::{self, Version};
use crate::parts::{chip, forget_typing, note, secret, side_panel};
use crate::scenery::{SCENES, Scenery};
use crate::settings::{Settings, Wish};
use crate::thornwall::{ThornwallPage, number};

/// From here on, the lower edge has room for everything in one row.
const WIDTH: f32 = 760.0;
/// How wide the address is.
const FIELD_WIDTH: f32 = 560.0;
/// The name of the field that opens the file.
const PASSPHRASE: &str = "Passphrase";

#[derive(Default)]
pub struct StartPage {
    front: Front,
    aside: Aside,
    /// Whether the lower edge has two rows, because the window is narrow.
    has_two_rows: bool,
    scenery: Scenery,
    birds: Birds,
    /// Where the birds stand if the address isn't here: the left end and the right end of the
    /// lower edge.
    ledge: Option<[Pos2; 2]>,
    /// Everything that the picture is behind, apart from the sidebar.
    area: Option<Rect>,
    passphrase: Zeroizing<String>,
    is_wrong: bool,
    /// Whether the passphrase had the keyboard already.
    has_asked: bool,
}

/// What is in a tab without a page.
#[derive(Default)]
pub enum Front {
    #[default]
    Start,
    Settings(Settings),
    History(HistoryPage),
    Downloads,
    Thornwall(ThornwallPage),
    BreakIn(BreakInPage),
}

impl Front {
    pub fn settings() -> Self {
        Self::Settings(Settings::default())
    }

    /// The settings, with the page about what is blocked.
    pub fn protection() -> Self {
        Self::Settings(Settings::protection())
    }

    pub fn history(keeper: &Keeper) -> Self {
        Self::History(HistoryPage::new(keeper))
    }

    fn is_start(&self) -> bool {
        matches!(self, Self::Start)
    }
}

/// What is next to the start page.
#[derive(Default)]
enum Aside {
    #[default]
    Nothing,
    /// The choices for the look of the window.
    Look,
    News(&'static [Version]),
}

impl StartPage {
    pub fn bring_to_front(&mut self, front: Front) {
        self.front = front;
        self.aside = Aside::Nothing;
    }

    /// `space` is the place of the current space among all of them.
    pub fn set_colours(&mut self, ctx: &Context, look: &Look, space: usize, is_dark: bool) {
        self.scenery.space = space;
        let is_night = match look.light {
            Light::Day => false,
            Light::Night => true,
            Light::Computer => is_dark,
        };
        look::set(ctx, self.scenery.inks(look), is_night);
    }

    /// Called when the window shows something else.
    pub fn put_away(&mut self) {
        self.scenery.put_away();
        self.birds.put_away();
    }

    pub fn has_scene(&self) -> bool {
        self.scenery.title().is_some()
    }

    /// The scene of the current space, if there is one.
    pub fn scene(&self, memory: &Memory) -> Option<usize> {
        self.scenery.scene(&memory.contents().look)
    }

    /// Draws a wide view of the scene, for the top of the sidebar.
    pub fn show_strip(&mut self, painter: &Painter, area: Rect, memory: &Memory) {
        if let Some(scene) = self.scene(memory) {
            self.scenery.show_strip(painter, area, scene, look::colours());
        }
    }

    /// Draws the scenery behind everything else that `show` puts there, and behind `strip`, which
    /// is the top of the sidebar. `back` is the place for it below what is already drawn.
    pub fn show_scene(&mut self, root: &Ui, back: ShapeIdx, strip: Option<Rect>, memory: &Memory) {
        let area = root.available_rect_before_wrap();
        self.area = Some(area);
        match self.scene(memory).filter(|_| self.is_start(memory)) {
            Some(scene) => {
                let all = strip.map_or(area, |strip| area.union(strip));
                let painter = root.painter().with_clip_rect(all);
                if let Some(scene) = self.scenery.show(&painter, all, scene, look::colours()) {
                    painter.set(back, scene);
                }
                // The colour of what is next to the picture runs out into it.
                let window = root.ctx().content_rect();
                for from_left in [true, false] {
                    let is_there = if from_left {
                        area.left() > window.left()
                    } else {
                        area.right() < window.right()
                    };
                    let is_strip = strip
                        .is_some_and(|strip| (strip.center().x < area.center().x) == from_left);
                    let top =
                        if is_strip { strip.map_or(0.0, |strip| strip.bottom()) } else { 0.0 };
                    if is_there {
                        let area = area.with_min_y(area.top().max(top));
                        dots::edge(root.painter(), area, from_left, ground());
                    }
                }
            }
            None => {
                // The settings show the small ones.
                self.scenery.put_large_away();
                root.painter().rect_filled(area, 0.0, ground());
            }
        }
    }

    /// Shows what is next to the start page, which has to come before the picture.
    pub fn show_aside(&mut self, root: &mut Ui, memory: &mut Memory) {
        // While the file is locked, nothing can be kept.
        if !memory.is_open() || !self.front.is_start() {
            self.aside = Aside::Nothing;
        } else if memory.lasts() && memory.contents().news != news::latest() {
            // Once after every update, and not again if someone closes it without reading.
            self.aside = Aside::News(news::since(&memory.contents().news));
            memory.set_news(news::latest());
        }
        match self.aside {
            Aside::Nothing => {}
            Aside::Look => {
                if !customise::show(root, memory, &mut self.scenery) {
                    self.aside = Aside::Nothing;
                }
            }
            Aside::News(versions) => {
                let mut wants_look = false;
                let stays = side_panel(root, "What's new", |ui| {
                    wants_look = news::show(ui, versions);
                });
                if wants_look {
                    self.aside = Aside::Look;
                    root.ctx().request_repaint();
                } else if !stays {
                    self.aside = Aside::Nothing;
                }
            }
        }
        if !matches!(self.aside, Aside::Look) && !matches!(self.front, Front::Settings(_)) {
            self.scenery.put_small_away();
        }
    }

    /// Decides whether the address gets the keyboard, wherever it is. Called before anything is
    /// drawn.
    pub fn share_keyboard(&mut self, ctx: &Context, memory: &Memory, address: &mut AddressField) {
        if !self.is_start(memory) {
            address.wants_keyboard = false;
        } else if !memory.is_open() && !std::mem::replace(&mut self.has_asked, true) {
            // Whoever types the passphrase right away must not send it to a search engine.
            address.wants_keyboard = false;
            ctx.memory_mut(|memory| memory.request_focus(Id::new(PASSPHRASE)));
        }
    }

    /// Until the file is open, the start page asks for the passphrase.
    fn is_start(&self, memory: &Memory) -> bool {
        self.front.is_start() || !memory.is_open() && !self.is_downloads()
    }

    /// Whether the page with all files is in front.
    pub fn is_downloads(&self) -> bool {
        matches!(self.front, Front::Downloads)
    }

    /// The name of what is in front.
    pub fn name(&self, memory: &Memory) -> &'static str {
        match self.front {
            Front::Settings(_) if memory.is_open() => "Settings",
            Front::History(_) if memory.is_open() => "History",
            Front::Downloads => "Downloads",
            Front::Thornwall(_) if memory.is_open() => "Thornwall",
            Front::BreakIn(_) if memory.is_open() => "Break-in test",
            _ => "Start page",
        }
    }

    pub fn show(
        &mut self,
        root: &mut Ui,
        memory: &mut Memory,
        sources: &Sources,
        address: &mut AddressField,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        if !self.is_start(memory) || !memory.is_open() {
            self.birds.put_away();
        }
        match &mut self.front {
            Front::Downloads => {
                if downloads_page::show(root, sources.downloads, letters, actions) {
                    self.bring_to_front(Front::Start);
                }
                return;
            }
            _ if !memory.is_open() => {}
            Front::Start => {}
            Front::Settings(settings) => {
                match settings.show(root, memory, &mut self.scenery, sources) {
                    Wish::Stay => {}
                    Wish::Leave => self.bring_to_front(Front::Start),
                    Wish::ReadNews => {
                        self.bring_to_front(Front::Start);
                        self.aside = Aside::News(news::VERSIONS);
                    }
                    Wish::Do(action) => actions.push(action),
                }
                return;
            }
            Front::History(page) => {
                if page.show(root, memory, sources.keeper, letters, actions) {
                    self.bring_to_front(Front::Start);
                }
                return;
            }
            Front::Thornwall(page) => {
                if page.show(root, memory, actions) {
                    self.bring_to_front(Front::Start);
                }
                return;
            }
            Front::BreakIn(page) => {
                if page.show(root, actions) {
                    self.bring_to_front(Front::Start);
                }
                return;
            }
        }
        self.bottom(root, memory, actions);
        CentralPanel::default().frame(Frame::new()).show(root, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.start(ui, memory, sources, address, letters, actions);
            });
        });
    }

    /// The name with the birds beside it, the address, and at most one line about what was blocked.
    fn start(
        &mut self,
        ui: &mut Ui,
        memory: &mut Memory,
        sources: &Sources,
        address: &mut AddressField,
        letters: &mut look::MoreLetters,
        actions: &mut Vec<Action>,
    ) {
        // The upper part of every scene is calm.
        ui.add_space((ui.available_height() * 0.03).max(4.0));
        let look = &memory.contents().look;
        let has_birds = memory.is_open() && look.birds != Flock::Nobody;
        let title = match look.title {
            Title::Name if memory.is_hidden() => Some(hidden::NAME.to_owned()),
            Title::Name => Some(hedgewren_core::NAME.to_owned()),
            Title::Time => Some(time(ui)),
            Title::Nothing => None,
        };
        let title = title.map(|title| look::title(title, 2.0));
        let mut width = FIELD_WIDTH;
        if let Some(title) = title.clone().filter(|_| has_birds) {
            // The name of the test version is so long that the birds would stand on it.
            let title = WidgetText::from(title).into_galley(
                ui,
                Some(TextWrapMode::Extend),
                f32::INFINITY,
                TextStyle::Body,
            );
            width = width.max(title.size().x + 2.0 * birds::REACH);
        }
        let width = width.min(ui.available_width() - 48.0);
        let side = (ui.available_width() - width) / 2.0;
        let (mut name, mut field) = (None, None);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                if let Some(title) = title {
                    let color = self.scenery.title().unwrap_or(ink());
                    name = Some(ui.label(title.color(color)).rect);
                    ui.add_space(4.0);
                } else if has_birds && !address.is_in_sidebar {
                    ui.add_space(birds::HEIGHT);
                }
                if !address.is_in_sidebar {
                    field = Some(ui.available_rect_before_wrap());
                    address.show(ui, Spot::StartPage, memory, sources, letters, actions);
                }
                if let Some(hidden) = sources.hidden {
                    hidden.show(ui, actions);
                }
                let blocked = memory.tally().total();
                if memory.is_open() && blocked > 0 {
                    let text = match blocked {
                        1 => "Thornwall blocked 1 ad or tracker".to_owned(),
                        _ => format!("Thornwall blocked {} ads and trackers", number(blocked)),
                    };
                    if chip(ui, &text, "Shows what it blocked", dots::SHIELD, 14.0) {
                        actions.push(Action::Thornwall);
                    }
                }
                if let Some(problem) = memory.problem().filter(|_| memory.is_open()) {
                    note(ui, |ui| ui.label(RichText::new(not_saved(problem)).small().color(ink())));
                }
                if let Some(error) = memory.leftover() {
                    let text = format!(
                        "Hedgewren couldn't delete everything from the last time, and tries again \
                         when you close it. {error}"
                    );
                    note(ui, |ui| ui.label(RichText::new(text).small().color(ink())));
                }
                if !memory.is_open() {
                    ui.add_space(6.0);
                    let frame = Frame::new().fill(ground()).corner_radius(LARGE).inner_margin(18);
                    frame.show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let layout = Layout::top_down(Align::Min);
                        ui.with_layout(layout, |ui| self.closed(ui, memory, address));
                    });
                }
            });
        });
        // They stand on the address, unless they would cover the name.
        let places = field.map_or(self.ledge, |field| {
            // The name can be a little off its place, because it starts at a whole pixel.
            let reach = birds::REACH - 2.0;
            let has_room = name.is_none_or(|name| name.left() - field.left() >= reach);
            let ends = [field.left() + birds::EDGE, field.right() - birds::EDGE];
            has_room.then(|| ends.map(|x| pos2(x, field.top())))
        });
        match places.zip(self.area).filter(|_| has_birds) {
            Some((places, area)) => {
                let look = &memory.contents().look;
                let stage = Stage {
                    // They come from beside the part that scrolls.
                    painter: &Painter::new(ui.ctx().clone(), ui.layer_id(), area),
                    places,
                    flock: look.birds,
                    letters: address.letters(),
                    ink: self.scenery.title().unwrap_or(ink()),
                    is_still: motion::is_still(look),
                };
                if self.birds.show(ui, &stage) {
                    address.keep_keyboard(ui);
                }
            }
            None => self.birds.put_away(),
        }
    }

    /// A warning that stays until someone outside has checked the browser, and what can be changed.
    fn bottom(&mut self, root: &mut Ui, memory: &mut Memory, actions: &mut Vec<Action>) {
        let frame = Frame::new().inner_margin(Margin::symmetric(14, 12));
        let panel = Panel::bottom("bottom").frame(frame).show_separator_line(false);
        panel.resizable(false).show(root, |ui| {
            let warning = "Early version. Don't use it for banking or important accounts yet.";
            let warning = RichText::new(warning).small().color(ink());
            let has_two_rows = ui.available_width() < WIDTH;
            if std::mem::replace(&mut self.has_two_rows, has_two_rows) != has_two_rows {
                // The panel only knows how high it has to be after it was drawn once.
                ui.ctx().request_discard("the lower edge has another height");
            }
            let row = if has_two_rows {
                let row = ui.vertical_centered(|ui| note(ui, |ui| ui.label(warning)));
                ui.horizontal(|ui| {
                    let layout = Layout::right_to_left(Align::Center);
                    ui.with_layout(layout, |ui| self.choices(ui, memory, actions));
                });
                row.response.rect
            } else {
                let row = ui.horizontal(|ui| {
                    note(ui, |ui| ui.label(warning));
                    let layout = Layout::right_to_left(Align::Center);
                    ui.with_layout(layout, |ui| self.choices(ui, memory, actions));
                });
                row.response.rect
            };
            let ends = [row.left() + birds::HALF, row.right() - birds::HALF];
            let has_room = ends[1] - ends[0] > 2.0 * birds::HALF;
            self.ledge = has_room.then(|| ends.map(|x| pos2(x, row.top())));
        });
    }

    /// Opens the choices for the look, and says what the scene shows.
    fn choices(&mut self, ui: &mut Ui, memory: &mut Memory, actions: &mut Vec<Action>) {
        if !matches!(self.aside, Aside::Look)
            && memory.is_open()
            && chip(ui, "Customise", "Choose the picture and the colours", dots::BRUSH, 22.0)
        {
            self.aside = Aside::Look;
        }
        if memory.is_hidden() {
            let help = "Closes this window and opens a new one, which no website has seen";
            if chip(ui, "Start afresh", help, dots::RELOAD, 22.0) {
                actions.push(Action::StartAfresh);
            }
        } else if chip(ui, "Hidden window", hidden::HELP, dots::MOON, 20.0) {
            actions.push(Action::OpenHidden(None));
        }
        let look = &memory.contents().look;
        if let Some(scene) = self.scenery.scene(look) {
            let help = "Show another picture";
            if chip(ui, SCENES[scene].name, help, dots::SMALL_RIGHT, 10.0) {
                let look = self.scenery.next(look);
                if look != memory.contents().look {
                    memory.set_look(look);
                }
                ui.ctx().request_repaint();
            }
        }
    }

    /// Shown in place of the bookmarks when their file can't be opened.
    fn closed(&mut self, ui: &mut Ui, memory: &mut Memory, address: &mut AddressField) {
        let text = match memory.problem() {
            None | Some(Error::Locked | Error::Unprotected) => {
                ui.label("Your bookmarks and settings are locked. What is the passphrase?");
                let enter = secret(ui, PASSPHRASE, &mut self.passphrase);
                if ui.button("Unlock").clicked() || enter {
                    memory.unlock(&self.passphrase);
                    self.passphrase = Zeroizing::default();
                    forget_typing(ui, PASSPHRASE);
                    self.is_wrong = !memory.is_open();
                    if self.is_wrong {
                        ui.memory_mut(|memory| memory.request_focus(Id::new(PASSPHRASE)));
                    } else {
                        address.wants_keyboard = true;
                    }
                }
                if !self.is_wrong {
                    return;
                }
                ui.label("That isn't the passphrase.");
                "If you forgot it, nobody can open the file. You can begin with a new one, and the \
                 locked file stays next to it."
                    .to_owned()
            }
            Some(Error::Damaged) => "The file with your bookmarks and settings is damaged, so \
                                     Hedgewren doesn't use it. You can begin with a new one, and the \
                                     damaged file stays next to it."
                .to_owned(),
            Some(Error::OtherAccount) => {
                "Windows doesn't open the file with your bookmarks and settings. That happens \
                 when another account made it, or when someone reset your Windows password. You \
                 can begin with a new one, and this file stays next to it."
                    .to_owned()
            }
            Some(Error::File(error)) => {
                format!("Hedgewren can't read the file with your bookmarks and settings: {error}")
            }
        };
        ui.label(text);
        ui.label("Your sign-ins and your history need the old file, so they are deleted then.");
        if ui.button("Begin with a new file").clicked() {
            memory.start_over();
        }
    }
}

/// The time of day. The window is drawn again when it changes, and not before.
fn time(ui: &Ui) -> String {
    let now = jiff::ZonedDateTime::now();
    let left = 60 - now.second().unsigned_abs().min(59);
    ui.ctx().request_repaint_after(Duration::from_secs(left.into()));
    now.strftime("%H:%M").to_string()
}

pub fn not_saved(problem: &Error) -> String {
    match problem {
        Error::Unprotected => {
            "Hedgewren forgets your bookmarks and settings when it closes, because \
                               nothing protects their file here. Set a passphrase in the settings \
                               to keep them."
                .to_owned()
        }
        problem => format!("Your last change isn't saved. {problem}"),
    }
}
