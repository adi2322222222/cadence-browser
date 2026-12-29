//! The browser window: it passes events to the page or to the browser's own parts.

use std::cell::Cell;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use std::{fs, process, thread};

use egui_winit::accesskit_winit;
use hedgewren_core::{Route, Tabs, Url, site};
use hedgewren_engine::{
    Control, ControlId, Download, Engine, Errand, EventLoopWaker, Failure, FilePicker,
    InputMethodControl, Page, PageEvent, SurfaceError, WindowSurface, site_name,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::error::EventLoopError;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Theme, Window, WindowId};

use crate::aside::Aside;
use crate::break_in_page::BreakInPage;
use crate::canvas::Canvas;
use crate::chrome::{Action, Chrome, Sources, Zoom, wants_pointer};
use crate::dialogs::{Dialogs, Purpose};
use crate::downloads::{self, Downloads, State};
use crate::errands::{Errands, Outcome};
use crate::guest::Guests;
use crate::hidden::{self, Hidden};
use crate::icon::Icon;
use crate::keeper::Keeper;
use crate::left::{LeftTab, MOST_KEPT};
use crate::memory::{Light, Memory};
use crate::meter::Meter;
use crate::recent::is_same;
use crate::rules::Shield;
use crate::start::Front;
use crate::tab::{Counted, Tab};
use crate::thornwall::ThornwallPage;
use crate::tidy::Tidy;
use crate::updates::Updates;
use crate::{controls, ending, look, sidebar};

/// How far one notch of a mouse wheel scrolls.
const PIXELS_PER_LINE: f64 = 76.0;
/// The sizes that a page can have, where 1 is the usual one.
const ZOOMS: [f32; 15] =
    [0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
/// How long a click or key can wait until the agent lets go of the page. After that, it would only
/// surprise the person.
const LATE: Duration = Duration::from_secs(2);
/// How many of them can wait.
const MOST_WAITING: usize = 100;
/// How long pages may take to end once the window is closed.
const CLOSING_TIME: Duration = Duration::from_secs(5);

/// How long the pointer rests before egui hears of moves that change nothing. Tips wait for that.
const REST: Duration = Duration::from_millis(50);

/// The time between two layouts, if no new picture makes the window wait for the screen.
const PAUSE: Duration = Duration::from_micros(16_600);
/// Coalesce toolbar request-tick and background-tab redraws so subresource bursts don't stall behind VSync.
const TICK_REDRAW_DELAY: Duration = Duration::from_millis(100);

/// If this is set, the window writes a line for each layout and each picture. Tests count them.
const REPORT_DRAWINGS: &str = "HEDGEWREN_REPORT_DRAWINGS";

/// How long nobody has to look at a tab until its page ends.
const UNSEEN_UNTIL_SLEEP: Duration = Duration::from_secs(5 * 60);
/// Another number of seconds for that. Tests use it.
const SLEEP_AFTER: &str = "HEDGEWREN_SLEEP_AFTER";

/// Shows the window until the person closes it. Without a `url` it opens the start page.
pub fn run(
    url: Option<Url>,
    memory: Memory,
    temporary_folder: &Path,
) -> Result<(), EventLoopError> {
    let event_loop = EventLoop::<Signal>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let folder = temporary_folder.to_owned();
    event_loop.run_app(&mut App { url, memory: Some(memory), folder, proxy, browser: None })
}

struct App {
    /// The address to open first.
    url: Option<Url>,
    memory: Option<Memory>,
    folder: PathBuf,
    proxy: EventLoopProxy<Signal>,
    browser: Option<Browser>,
}

/// What a page wants from the window that shows it.
pub enum Shown {
    /// It has the cursor in a text field.
    Field(InputMethodControl),
    /// A menu or a field is gone.
    Gone(ControlId),
    /// It asks for files. The address says who asks.
    Picker(FilePicker, Option<Url>),
    /// It wants to fill the screen, or doesn't any more.
    Full(bool, Option<Url>),
}

/// Something that the person did in a page while an agent pointed or typed there.
struct Waiting {
    event: WindowEvent,
    /// Where the pointer was.
    pointer: PhysicalPosition<f64>,
    since: Instant,
}

/// Everything that exists only while the window is open.
///
/// Fields are dropped in this order: pages have to go before the engine, and everything before
/// the window they draw on.
pub struct Browser {
    pub tabs: Tabs<Tab>,
    pub aside: Aside,
    pub engine: Engine,
    /// What the network asks about every request.
    shield: Arc<Shield>,
    /// The way to the internet, as the engine knows it.
    route: Route,
    /// The sites whose scripts may use the JIT, as the engine knows them.
    fast_sites: Vec<String>,
    /// Whether the title bar is light or dark.
    light: Light,
    /// Whether the pages know that it is night.
    is_night: bool,
    ui: Canvas,
    pub surface: WindowSurface,
    pub window: Window,
    /// The title that the window has now. Changing it is work for the whole desktop.
    title: String,
    /// The colours that the title bar has.
    #[cfg(windows)]
    title_bar: Option<crate::inks::Colours>,
    /// Whether someone can see the window. If not, the page rests, unless an agent uses it.
    pub is_visible: bool,
    /// Whether the page in front goes on.
    is_awake: bool,
    chrome: Chrome,
    /// All requests since the browser opened.
    downloads: Downloads,
    dialogs: Dialogs,
    errands: Errands,
    pub memory: Memory,
    pub keeper: Keeper,
    updates: Updates,
    meter: Meter,
    /// The connection, if this is a hidden window.
    hidden: Option<Hidden>,
    pub tidy: Tidy,
    pub guests: Guests,
    /// Whether the window closes as soon as possible.
    closes: bool,
    /// Whether a new version opens again once it is installed.
    starts_again: bool,
    /// Where the pointer is, or where it was when it left the window.
    pointer: PhysicalPosition<f64>,
    pointer_left: bool,
    modifiers: ModifiersState,
    /// Whether typing goes to the page or to the browser's own parts.
    page_has_keyboard: bool,
    /// The button that went down on the page. The page also gets it when it goes up elsewhere.
    pressed_on_page: Option<MouseButton>,
    /// Whether the last thing that someone did in the page was a click with the middle button.
    used_middle_button: bool,
    /// How far the person turned the wheel to zoom, since the last step.
    zoom_notches: f32,
    /// Who wants the page to fill the whole screen.
    full_screen: FullScreen,
    /// The tabs that the keeper knows about, if they open again the next time.
    kept_tabs: Vec<LeftTab>,
    pointer_on_page: bool,
    /// The text field in the page that receives text from an input method.
    text_field: Option<ControlId>,
    /// What the person did in the page while the agent pointed or typed there.
    waiting: Vec<Waiting>,
    /// When egui wants to lay out the window again.
    next_drawing: Arc<Mutex<Option<Instant>>>,
    /// When egui hears of the last moves of the pointer, if they changed nothing.
    rests: Option<Instant>,
    /// Not before this time, if the last layout changed nothing.
    earliest: Option<Instant>,
    /// Whether the window needs a new layout, and not only the next step of what moves or the next
    /// picture of the page.
    has_news: Cell<bool>,
    /// Whether the page or something that moves has its next picture.
    has_picture: Cell<bool>,
    reports: bool,
    /// How long nobody has to look at a tab until it sleeps.
    sleep_after: Duration,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct FullScreen {
    for_person: bool,
    for_page: bool,
}

impl Browser {
    fn open(
        event_loop: &ActiveEventLoop,
        proxy: &EventLoopProxy<Signal>,
        folder: &Path,
        memory: Memory,
    ) -> Result<Self, SurfaceError> {
        // Reading the lists of what to block takes a while, and nothing else needs them until then.
        let shield = thread::spawn(|| Arc::new(Shield::default()));
        // Screen readers have to be connected before the window appears.
        let attributes = Window::default_attributes()
            .with_title(hedgewren_core::NAME)
            // This leaves 1000 by 700 for the page.
            .with_inner_size(LogicalSize::new(1240.0, 765.0))
            .with_min_inner_size(LogicalSize::new(420.0, 320.0))
            .with_visible(false);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::IconExtWindows;
            // `build.rs` puts the picture there.
            attributes.with_window_icon(winit::window::Icon::from_resource(1, None).ok())
        };
        let window = event_loop.create_window(attributes)?;
        let surface = WindowSurface::new(&window, window.inner_size())?;
        let mut ui = Canvas::new(event_loop, surface.gl())?;
        let reports = std::env::var_os(REPORT_DRAWINGS);
        ui.checks = reports.as_ref().is_some_and(|reports| reports == "check");
        ui.egui_winit.init_accesskit(event_loop, &window, proxy.clone());
        look::apply(&ui.egui_ctx);

        let next_drawing = Arc::new(Mutex::new(None::<Instant>));
        let next = next_drawing.clone();
        ui.egui_ctx.set_request_repaint_callback(move |request| {
            let time = Instant::now().checked_add(request.delay);
            let mut next = next.lock().unwrap_or_else(|error| error.into_inner());
            *next = match (*next, time) {
                (Some(earlier), Some(time)) => Some(earlier.min(time)),
                (earlier, time) => earlier.or(time),
            };
        });

        let is_hidden = memory.is_hidden();
        let shield = shield.join().unwrap_or_else(|panic| resume_unwind(panic));
        let engine = Engine::start(Box::new(Waker(proxy.clone())), folder, shield.clone());
        window.set_visible(true);
        let mut browser = Self {
            tabs: Tabs::new(Tab::default()),
            aside: Aside::default(),
            engine,
            shield: shield.clone(),
            route: Route::default(),
            fast_sites: Vec::new(),
            light: Light::default(),
            is_night: false,
            ui,
            surface,
            window,
            title: String::new(),
            #[cfg(windows)]
            title_bar: None,
            is_visible: true,
            is_awake: true,
            chrome: Chrome::default(),
            downloads: Downloads::new(Box::new(Waker(proxy.clone()))),
            dialogs: Dialogs::new(Box::new(Waker(proxy.clone()))),
            errands: Errands::new(Box::new(Waker(proxy.clone()))),
            memory,
            keeper: Keeper::new(),
            updates: Updates::new(Box::new(Waker(proxy.clone()))).with_lists(shield.clone()),
            meter: Meter::new(Box::new(Waker(proxy.clone()))),
            hidden: is_hidden.then(|| Hidden::new(Box::new(Waker(proxy.clone())))),
            tidy: Tidy::default(),
            // An agent would send what it reads to its company, and not through the Tor network.
            guests: Guests::new(proxy.clone(), (!is_hidden).then_some(folder)),
            closes: false,
            starts_again: false,
            pointer: PhysicalPosition::default(),
            pointer_left: false,
            modifiers: ModifiersState::empty(),
            page_has_keyboard: false,
            pressed_on_page: None,
            used_middle_button: false,
            zoom_notches: 0.0,
            full_screen: FullScreen::default(),
            kept_tabs: Vec::new(),
            pointer_on_page: false,
            text_field: None,
            waiting: Vec::new(),
            next_drawing,
            rests: None,
            earliest: None,
            has_news: Cell::new(true),
            has_picture: Cell::new(false),
            reports: reports.is_some(),
            sleep_after: sleep_after(),
        };
        browser.engine.keep_sites(Some(browser.keeper.store()));
        // The first page opens before the window is drawn.
        browser.apply_settings();
        Ok(browser)
    }

    /// What the person sees and uses: the page of an agent that they watch, or the tab in front.
    fn seen(&self) -> Option<&Tab> {
        if self.aside.watch.is_some() { self.aside.watched() } else { self.tabs.front() }
    }

    fn seen_mut(&mut self) -> Option<&mut Tab> {
        if self.aside.watch.is_some() { self.aside.watched_mut() } else { self.tabs.front_mut() }
    }

    /// The page there, if there is one.
    fn page(&self) -> Option<&Page> {
        self.seen().filter(|tab| tab.shows_page())?.page.as_ref()
    }

    /// How large a page in the window is, and its scale.
    pub fn room(&self) -> (PhysicalSize<u32>, f32) {
        let scale = self.window.scale_factor() as f32;
        (self.chrome.page_size(scale), scale)
    }

    /// Where the first tab like this is.
    pub fn find_tab(&self, is_it: impl Fn(&Tab) -> bool) -> Option<usize> {
        self.tabs.iter().position(is_it)
    }

    /// Opens `url` in the tab in front.
    fn go_to(&mut self, url: Url) {
        self.stop_watching();
        if self.page().is_none()
            && let Some(hidden) = self.hidden.as_mut().filter(|hidden| !hidden.is_open())
        {
            hidden.next = Some(url);
            self.request_redraw();
            return;
        }
        if let Some(tab) = self.tabs.front_mut() {
            // Whoever goes somewhere else there wants the tab for themselves.
            tab.take_back();
        }
        // No page can get here by itself, so this can be a second visit. Then the page that loads now
        // has faster scripts already.
        self.keeper.come_back(&url);
        self.use_familiar();
        self.load(self.tabs.front_index(), url);
        self.show_new_page();
    }

    /// Opens `url` in a tab.
    pub fn load(&mut self, index: usize, url: Url) {
        let scale = self.window.scale_factor() as f32;
        let is_front = index == self.tabs.front_index();
        if is_front && self.page().is_none() && self.aside.watch.is_none() {
            self.turn_page();
        }
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.ask_for(url.clone());
        if let Some(page) = &tab.page {
            page.load(url);
        } else {
            // An agent opened this tab for itself, and works there also while another one is in front.
            let page = if tab.agent.as_ref().is_some_and(|held| held.is_own) {
                let surface = self.surface.aside(self.chrome.page_size(scale));
                self.engine.open_away_from_home(url, &surface, scale)
            } else {
                self.engine.open(url, &self.surface.pages(), scale)
            };
            page.set_night(self.is_night);
            // Otherwise the page would see the size of the whole window first.
            page.resize(self.chrome.page_size(scale));
            tab.page = Some(page);
            if is_front {
                self.wake_front_page();
            }
        }
        self.request_redraw();
    }

    /// Notes which websites are in a tab, because the files of the others go after a while.
    pub fn note_sites(&mut self) {
        let pages = self.tabs.iter().filter(|tab| tab.page.is_some());
        let addresses = pages.filter_map(Tab::address).chain(self.aside.addresses());
        let sites: Vec<_> = addresses.filter_map(|address| site_name(&address)).collect();
        self.keeper.look_at(sites.iter().cloned());
        self.tidy.look_at(sites, Instant::now());
    }

    /// When there is memory to give back. While something moves in the window, that has to wait.
    fn next_tidying(&self) -> Option<Instant> {
        let is_moving = self.is_visible && self.ui.next_step().is_some();
        self.tidy.next().filter(|_| !is_moving)
    }

    /// Gives memory back that closed tabs needed, if that is due.
    fn tidy_if_due(&mut self) {
        let now = Instant::now();
        if self.next_tidying().is_none_or(|time| now < time) {
            return;
        }
        let due = self.tidy.begin(now);
        if let Some(sites) = due.files {
            self.engine.forget_files_except(&sites);
        }
        if due.sheets {
            self.engine.renew_sheets();
        }
        if due.memory {
            self.surface.tidy_up();
        }
        if self.reports {
            eprintln!("hedgewren: tidied up in {:.1} ms", now.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Lets the pages sleep that nobody has looked at for a while. Returns when to look again.
    fn let_tabs_sleep(&mut self) -> Option<Instant> {
        let after = self.memory.contents().tabs_sleep.then_some(self.sleep_after)?;
        let now = Instant::now();
        let front = self.tabs.front_index();
        let tabs = self.tabs.iter_mut().enumerate();
        tabs.filter_map(|(index, tab)| tab.rest(index == front, after, now)).min()
    }

    /// Gives the keyboard to the page that was just opened in front.
    pub fn show_new_page(&mut self) {
        self.page_has_keyboard = true;
        self.ui.egui_ctx.memory_mut(|memory| memory.stop_text_input());
        // A new tab asks for the keyboard before it gets this page.
        self.chrome.stay_out_of_address();
        self.request_redraw();
    }

    /// Opens a bookmark in the tab in front, which belongs to it from then on.
    fn open_bookmark(&mut self, url: Url) {
        self.go_to(url.clone());
        if let Some(tab) = self.tabs.front_mut() {
            tab.opened_by = Some(url);
        }
    }

    pub fn select_tab(&mut self, choose: impl FnOnce(&mut Tabs<Tab>)) {
        self.stop_watching();
        self.turn_page();
        self.leave_front_tab();
        choose(&mut self.tabs);
        // A start page is there only as long as someone looks at it.
        self.tabs.close_empty(Tab::is_start);
        self.show_front_tab();
        self.keep_tabs();
    }

    /// Goes to the tab that is `steps` further down in the sidebar.
    fn move_through_tabs(&mut self, steps: isize) {
        let order = sidebar::order(&self.tabs, self.memory.contents());
        let front = order.iter().position(|&index| index == self.tabs.front_index());
        // From the start page, it goes to the first tab, or back to the last one.
        let next = match front {
            Some(front) => front as isize + steps,
            None => steps.min(0),
        };
        if !order.is_empty() {
            let index = order[next.rem_euclid(order.len() as isize) as usize];
            self.select_tab(|tabs| tabs.select(index));
        }
    }

    pub fn close_tab(&mut self, index: usize) {
        let is_last = self.tabs.places().eq([index]);
        if is_last && self.tabs.get(index).is_some_and(|tab| !tab.is_start()) {
            // The window stays, and so does the space.
            self.act(Action::NewTab);
        }
        let space = self.tabs.space_of(index).unwrap_or_default();
        let left = self.tabs.get(index).and_then(|tab| LeftTab::new(tab, space, false));
        if let Some(left) = left {
            self.keeper.add_closed(left);
        }
        // The picture of a page can be in the memory of the graphics card.
        self.surface.activate();
        self.select_tab(|tabs| drop(tabs.close(index)));
        self.tidy.page_ended(Instant::now());
        self.note_sites();
    }

    fn leave_front_tab(&mut self) {
        self.let_go_of_page();
        if let Some(tab) = self.tabs.front_mut()
            && let Some(page) = &tab.page
        {
            page.hide();
            tab.goes_on_behind = false;
        }
    }

    /// Ends everything that someone does in the page in front, before they see another one.
    pub fn let_go_of_page(&mut self) {
        self.leave_full_page();
        if let Some(page) = self.page().filter(|_| self.pointer_on_page) {
            // Otherwise a link that was under the pointer still counts later.
            page.pointer_left();
        }
        self.pressed_on_page = None;
        self.pointer_on_page = false;
        self.waiting.clear();
        self.stop_text_input();
        self.stop_finding();
    }

    fn show_front_tab(&mut self) {
        // Give up what was typed in the address field, since it belongs to the other tab.
        self.ui.egui_ctx.memory_mut(|memory| memory.stop_text_input());
        if let Some(left) = self.tabs.front_mut().and_then(Tab::wake) {
            self.go_to(left.address);
            if let Some(tab) = self.tabs.front_mut() {
                tab.opened_by = left.opened_by;
                tab.icon = left.icon;
            }
        } else {
            self.wake_front_page();
        }
        self.come_back();
    }

    /// Someone sees the tab in front again, or another one that is there now.
    pub fn come_back(&mut self) {
        // The window may show another page at the same place.
        self.chrome.is_page_new = true;
        self.page_has_keyboard = self.tabs.front().is_some_and(|tab| tab.page.is_some());
        if !self.page_has_keyboard {
            self.chrome.go_to_address();
        }
        self.request_redraw();
    }

    /// Gives the keyboard of the engine back to the tab in front, after another page had it.
    pub fn focus_front(&self) {
        if let Some(page) = self.tabs.front().and_then(|tab| tab.page.as_ref())
            && self.is_awake
        {
            page.show();
        }
    }

    /// Shows the page that just came to the front, unless it rests.
    fn wake_front_page(&mut self) {
        self.is_awake = self.is_front_in_sight() || self.agent_needs_front();
        let is_awake = self.is_awake;
        let Some(tab) = self.tabs.front_mut() else { return };
        let was_awake = std::mem::take(&mut tab.goes_on_behind);
        match &tab.page {
            Some(page) if is_awake => page.show(),
            Some(page) if was_awake => page.hide(),
            _ => {}
        }
    }

    /// Whether someone can see the tab in front.
    fn is_front_in_sight(&self) -> bool {
        self.is_visible && self.aside.watch.is_none()
    }

    /// Lets the page in front go on or rest. Nobody can see a minimized window, so its page rests like
    /// one in another tab, but an agent can still use it.
    pub fn rouse(&mut self) {
        self.rouse_behind();
        let is_awake = self.is_front_in_sight() || self.agent_needs_front();
        if std::mem::replace(&mut self.is_awake, is_awake) == is_awake {
            return;
        }
        if let Some(page) = self.tabs.front().and_then(|tab| tab.page.as_ref()) {
            if is_awake { page.show() } else { page.hide() }
        }
    }

    fn set_visible(&mut self, visible: bool) {
        if std::mem::replace(&mut self.is_visible, visible) != visible {
            self.rouse();
            self.ui.lose_picture();
            self.request_redraw();
        }
    }

    /// Lays out the window soon, if someone can see it, and draws what looks different then.
    ///
    /// The system isn't asked for a drawing. If it wants one, it may have lost some of the window,
    /// and X11 doesn't say which of the two it was.
    pub fn request_redraw(&self) {
        if self.is_visible {
            self.has_news.set(true);
        }
    }

    /// The same for something that can wait a moment, because it may come often.
    pub fn redraw_soon(&self) {
        self.schedule_redraw(TICK_REDRAW_DELAY);
    }

    /// Shows the next picture of the page that the person sees.
    pub fn show_picture(&self) {
        self.has_picture.set(true);
    }

    pub fn tell(&mut self, text: &str) {
        self.chrome.tell(text);
        self.request_redraw();
    }

    /// Schedules a layout after `delay` unless one is already scheduled sooner.
    fn schedule_redraw(&self, delay: Duration) {
        if !self.is_visible || self.has_news.get() {
            return;
        }
        let target = Instant::now() + delay;
        let mut next = self.next_drawing();
        if next.is_none_or(|earlier| target < earlier) {
            *next = Some(target);
        }
    }

    fn next_drawing(&self) -> MutexGuard<'_, Option<Instant>> {
        self.next_drawing.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// When the window is laid out again.
    fn next_layout(&self) -> Option<Instant> {
        if self.has_news.get() {
            return Some(Instant::now());
        }
        let next = self.next_drawing().into_iter().chain(self.rests).min()?;
        Some(self.earliest.map_or(next, |earliest| next.max(earliest)))
    }

    /// When the page or something that moves shows its next picture. Everything else stays as it is
    /// then, so nobody has to lay it out.
    fn next_picture(&self) -> Option<Instant> {
        if self.has_picture.get() {
            return Some(Instant::now());
        }
        self.ui.next_step()
    }

    /// When there is something to draw.
    fn next(&self) -> Option<Instant> {
        self.next_layout().into_iter().chain(self.next_picture()).min().filter(|_| self.is_visible)
    }

    /// Lets the whole window turn into what it shows next. Call this before the page changes.
    pub fn turn_page(&mut self) {
        if self.is_visible && self.ui.motion.turn_window(&self.ui.egui_ctx, None) {
            self.prepare();
            self.ui.keep(&self.window);
            self.request_redraw();
        }
    }

    /// Where the page is, unless the window shows something of its own there.
    fn page_place(&self) -> Option<egui::Rect> {
        let is_there = self.aside.watch.is_some() || self.page().is_some();
        is_there.then(|| self.chrome.page_area())
    }

    fn act(&mut self, action: Action) {
        // Some of these come from the keyboard, and egui doesn't hear of that.
        let page = self.page_place();
        if self.is_visible && self.ui.motion.turn_window(&self.ui.egui_ctx, page) {
            self.prepare();
            self.ui.keep(&self.window);
        }
        if action.needs_own_page() {
            self.stop_watching();
        }
        match action {
            Action::Open(url) => self.go_to(url),
            Action::NewTab => {
                self.chrome.bring_to_front(Front::Start);
                self.select_tab(|tabs| tabs.open_last(Tab::default()));
            }
            Action::OpenBookmark(url) => {
                let find = |is_it: &dyn Fn(&Tab) -> bool| {
                    self.tabs.places().find(|&index| self.tabs.get(index).is_some_and(is_it))
                };
                let place = find(&|tab| tab.opened_by.as_ref() == Some(&url))
                    .or_else(|| find(&|tab| tab.address().as_ref() == Some(&url)));
                if let Some(index) = place {
                    self.select_tab(|tabs| tabs.select(index));
                    if let Some(tab) = self.tabs.front_mut() {
                        tab.opened_by = Some(url);
                    }
                } else if self.tabs.front().is_some_and(|tab| tab.page.is_some()) {
                    self.act(Action::OpenInNewTab(url));
                } else {
                    self.open_bookmark(url);
                }
            }
            Action::OpenInNewTab(url) => {
                self.select_tab(|tabs| tabs.open_last(Tab::default()));
                self.open_bookmark(url);
            }
            Action::OpenRecent(url) => {
                let is_there = |tab: &Tab| tab.address().is_some_and(|other| is_same(&other, &url));
                let front = Some(self.tabs.front_index());
                let mut places = front.into_iter().chain(self.tabs.places());
                let place = places.find(|&index| self.tabs.get(index).is_some_and(is_there));
                drop(places);
                if let Some(index) = place {
                    self.select_tab(|tabs| tabs.select(index));
                } else {
                    if self.tabs.front().is_some_and(|tab| tab.page.is_some()) {
                        self.act(Action::NewTab);
                    }
                    self.go_to(url);
                }
            }
            Action::ForgetRecent(url) => self.keeper.forget_recent(&url),
            Action::Keep { page, folder, tab } => {
                self.memory.keep(self.tabs.space(), &page, &folder);
                // From now on, the tab belongs to the bookmark.
                if let Some(tab) = tab.and_then(|index| self.tabs.get_mut(index)) {
                    tab.opened_by = Some(page.address);
                }
            }
            Action::GoToSpace(space) => {
                self.chrome.bring_to_front(Front::Start);
                self.select_tab(|tabs| tabs.go_to_space(space, Tab::default));
            }
            Action::NewSpace => {
                if let Some(space) = self.memory.add_space() {
                    self.act(Action::GoToSpace(space));
                    self.chrome.name_space();
                }
            }
            Action::ToggleSidebar => {
                self.turn_page();
                let width = self.window.inner_size().to_logical(self.window.scale_factor()).width;
                self.chrome.toggle_sidebar(width);
            }
            Action::Settings => self.bring_to_front(Front::settings()),
            Action::Protection => self.bring_to_front(Front::protection()),
            Action::Developer => self.bring_to_front(Front::developer()),
            Action::History if self.memory.is_open() => {
                self.bring_to_front(Front::history(&self.keeper));
            }
            Action::Thornwall if self.memory.is_open() => {
                self.bring_to_front(Front::Thornwall(ThornwallPage::default()));
            }
            // It goes to the internet directly, which nothing in a hidden window may.
            Action::BreakIn if self.memory.is_hidden() => {}
            Action::BreakIn if self.memory.is_open() => {
                self.bring_to_front(Front::BreakIn(BreakInPage::default()));
            }
            // The start page asks for the passphrase.
            Action::History | Action::Thornwall | Action::BreakIn => self.act(Action::NewTab),
            Action::ForgetSites => self.keeper.forget_sites(&self.engine),
            Action::SelectTab(index) => self.select_tab(|tabs| tabs.select(index)),
            Action::CloseTab(index) => self.close_tab(index),
            Action::CloseOthers(index) => {
                self.select_tab(|tabs| tabs.select(index));
                let others: Vec<_> = self.tabs.places().collect();
                // Closing one moves the ones after it.
                for other in others.into_iter().rev() {
                    if other != self.tabs.front_index() {
                        self.close_tab(other);
                    }
                }
            }
            Action::ReopenTab => {
                if let Some(left) = self.keeper.take_closed() {
                    let spaces = self.memory.contents().spaces();
                    let space = left.space;
                    if spaces.iter().any(|other| other.id == space) {
                        self.select_tab(|tabs| tabs.go_to_space(space, Tab::default));
                    }
                    self.select_tab(|tabs| tabs.open_last(Tab::asleep(left)));
                }
            }
            Action::CopyTab(index) => {
                if let Some(url) = self.tabs.get(index).and_then(Tab::address) {
                    self.select_tab(|tabs| {
                        tabs.select(index);
                        tabs.open(Tab::default());
                    });
                    self.go_to(url);
                }
            }
            Action::MuteTab(index) => {
                if let Some(page) = self.tabs.get(index).and_then(|tab| tab.page.as_ref()) {
                    page.mute(!page.is_muted());
                }
            }
            Action::ReloadTab(index) if index == self.tabs.front_index() => {
                self.act(Action::Reload);
            }
            Action::ReloadTab(index) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.load_again();
                }
            }
            Action::CopyAddress(url) => self.ui.egui_ctx.copy_text(url.into()),
            Action::Back => self.move_in_tab(Page::go_back),
            Action::Forward => self.move_in_tab(Page::go_forward),
            Action::Reload => self.move_in_tab(Page::reload),
            Action::OpenAnyway => {
                if let Some(tab) = self.tabs.front()
                    && tab.failure() == Some(Failure::Harmful)
                    && let Some(address) = tab.address()
                {
                    self.shield.trust(&address);
                }
                self.move_in_tab(Page::open_anyway);
            }
            Action::Shield { site, is_off } => {
                self.memory.set_open(&site, is_off);
                self.apply_settings();
                self.move_in_tab(Page::reload);
            }
            Action::Protect(preset) => {
                self.memory.set_preset(preset);
                self.apply_settings();
                self.move_in_tab(Page::reload);
            }
            Action::OpenHidden(address) => {
                if let Err(error) = hidden::open(address.as_ref()) {
                    eprintln!("hedgewren: can't open a hidden window: {error}");
                    self.chrome.tell("The hidden window didn't open.");
                }
            }
            Action::StartAfresh => {
                self.act(Action::OpenHidden(None));
                self.may_close();
            }
            Action::JoinAgain => {
                if let Some(hidden) = &mut self.hidden {
                    hidden.join();
                }
                self.apply_settings();
            }
            // Another browser would go there directly.
            Action::OpenInSystemBrowser if self.hidden.is_some() => {}
            Action::OpenInSystemBrowser => {
                if let Some(url) = self.tabs.front().and_then(Tab::address) {
                    open_in_system_browser(&url);
                }
            }
            Action::Bookmark => {
                if !self.memory.is_open() {
                    // The start page asks for the passphrase.
                    self.act(Action::NewTab);
                } else if let Some(tab) = self.tabs.front()
                    && let Some(address) = tab.address()
                {
                    let icon = tab.icon().cloned();
                    self.memory.toggle_bookmark(self.tabs.space(), &tab.label(), &address, icon);
                    if let Some(tab) = self.tabs.front_mut() {
                        tab.opened_by = Some(address);
                    }
                }
            }
            Action::Zoom(zoom) => self.zoom(zoom),
            Action::FillScreen => {
                let is_full = self.full_screen != FullScreen::default();
                self.leave_full_page();
                let for_person = !is_full && self.page().is_some();
                self.fill_screen(FullScreen { for_person, for_page: false });
                if for_person {
                    self.chrome.tell("Press F11 to leave the full screen.");
                }
            }
            Action::StartFinding => self.start_finding(),
            Action::Find(text) => self.with_page(|page| page.find(&text)),
            Action::FindNext(forward) => self.with_page(|page| page.find_next(forward)),
            Action::StopFinding => self.stop_finding(),
            Action::FastScripts(allowed) => {
                if !self.memory.is_open() {
                    // The start page asks for the passphrase.
                    self.act(Action::NewTab);
                } else if let Some(address) = self.tabs.front().and_then(Tab::address)
                    && let Some(site) = site(&address)
                {
                    self.memory.set_fast_scripts(site, allowed);
                    self.apply_settings();
                    if allowed {
                        self.move_in_tab(Page::reload);
                    }
                }
            }
            Action::LeaveAddress => self.page_has_keyboard = self.page().is_some(),
            Action::SavePage => self.save_page(),
            Action::SaveLink(url) => {
                if let Some(download) = self.fetch(url, false) {
                    self.save(download);
                }
            }
            Action::SaveImage(url) => {
                if let Some(download) = self.fetch(url, true) {
                    self.save(download);
                }
            }
            Action::CopyImage(url) => {
                if let Some(download) = self.fetch(url, true) {
                    self.errands.copy_picture(download);
                }
            }
            Action::Downloads => self.bring_to_front(Front::Downloads),
            Action::SaveFile(index) => {
                if let Some(download) = self.answer_offer(index) {
                    self.save(download);
                }
            }
            Action::SaveFileAs(index) => {
                if let Some(download) = self.answer_offer(index) {
                    self.downloads.save(download, true);
                }
            }
            Action::RefuseFile(index) => drop(self.answer_offer(index)),
            Action::DropFile(index) => self.downloads.remove(index),
            Action::ShowFile(index) => {
                if let State::Saved(file) = &self.downloads.items()[index].state
                    && let Err(error) = downloads::show_in_folder(file)
                {
                    eprintln!("hedgewren: can't show the folder: {error}");
                }
            }
            Action::PutAwayFile(index) => self.downloads.put_away(index),
            Action::OpenFile(index) if self.hidden.is_some() => {
                self.act(Action::ShowFile(index));
                self.chrome.tell(
                    "Other programs don't use the connection of this window, so Hedgewren only \
                     shows where the file is.",
                );
            }
            Action::OpenFile(index) => {
                if let State::Saved(file) = &self.downloads.items()[index].state
                    && let Err(error) = downloads::open_file(file)
                {
                    eprintln!("hedgewren: can't open a file: {error}");
                    self.chrome.tell("No program on this computer opens that file.");
                }
            }
            Action::TryFile(index) => self.try_file(index),
            Action::ClearFiles => self.downloads.clear(),
            Action::OpenFolder => {
                if let Some(folder) = downloads::usual_folder()
                    && let Err(error) = downloads::open_file(&folder)
                {
                    eprintln!("hedgewren: can't open the Downloads folder: {error}");
                }
            }
            Action::CloseNow => self.closes = true,
            Action::KeepOpen => {
                self.chrome.wants_to_close = false;
                self.starts_again = false;
            }
            Action::AnswerAgent(answer) => self.answer_agent(answer),
            Action::AgentStop => {
                self.stop_watching();
                self.stop_agent();
            }
            Action::Remote(wish) => self.change_remote(wish),
            Action::CloseCleanPages => {
                self.stop_watching();
                self.close_aside(|_| true);
            }
            Action::CloseCleanPage(id) => {
                if self.aside.watch.is_some_and(|watch| watch.id == id) {
                    self.stop_watching();
                }
                self.close_aside(|held| held.id == id);
            }
            Action::Watch(id) => self.watch(id),
            Action::StopWatching => self.stop_watching(),
            Action::GoToAgent => self.go_to_agent(),
            Action::Update => {
                self.starts_again = true;
                self.may_close();
            }
        }
        self.request_redraw();
    }

    /// Asks the website of the page in front for a file.
    fn fetch(&self, address: Url, is_picture: bool) -> Option<Download> {
        let page = self.page()?;
        page.fetch(Errand { address, page: page.address(), is_picture, name: None })
    }

    fn save(&mut self, download: Download) {
        self.downloads.save(download, self.memory.contents().asks_where);
    }

    fn save_page(&mut self) {
        let title = self.tabs.front().map(Tab::label).unwrap_or_default();
        let page = self.page().and_then(|page| Some((page.address()?, page.contents())));
        if let Some((address, contents)) = page {
            self.errands.save_page(contents, address, title);
        }
    }

    /// Gets a file once more. Any page can ask for it, because the errand says whose it is.
    fn try_file(&mut self, index: usize) {
        let Some(errand) = self.downloads.items()[index].again.clone() else { return };
        let address = errand.address.clone();
        let page = self.tabs.front().into_iter().chain(self.tabs.iter());
        let page = page.filter_map(|tab| tab.page.as_ref()).next();
        match page.and_then(|page| page.fetch(*errand)) {
            Some(download) => self.downloads.start_again(index, download),
            None => {
                self.downloads.remove(index);
                self.act(Action::OpenInNewTab(address));
            }
        }
    }

    /// Opens the window in which someone chooses where a file goes, if one is waiting for that.
    fn ask_for_places(&mut self) {
        if let Some((purpose, answer)) = self.dialogs.answer() {
            let files = answer.unwrap_or_else(|_| {
                let text = "This computer has no window for choosing files. Install zenity.";
                self.chrome.tell(text);
                Vec::new()
            });
            match purpose {
                Purpose::Save(number) => self.downloads.answer(number, files.into_iter().next()),
                Purpose::Upload(picker) if files.is_empty() => picker.dismiss(),
                Purpose::Upload(mut picker) => {
                    picker.select(&files);
                    picker.submit();
                }
            }
            self.request_redraw();
        }
        if !self.dialogs.is_open()
            && let Some((number, name)) = self.downloads.next_question()
        {
            self.dialogs.ask_where(&self.window, number, name);
        }
    }

    /// Goes on with what the browser does for the person besides showing pages.
    fn run_errands(&mut self) {
        for outcome in self.errands.work() {
            match outcome {
                Outcome::Page(download) => self.save(download),
                Outcome::Other(address) => {
                    if let Some(download) = self.fetch(address, false) {
                        self.save(download);
                    }
                }
                Outcome::Tell(text) => self.chrome.tell(text),
            }
            self.request_redraw();
        }
    }

    /// Gives the whole screen to the page, or takes it back.
    fn fill_screen(&mut self, wanted: FullScreen) {
        self.full_screen = wanted;
        let is_full = wanted != FullScreen::default();
        if self.chrome.fills_screen != is_full {
            self.chrome.fills_screen = is_full;
            // It may still say how to leave.
            self.chrome.forget_notice();
            self.window.set_fullscreen(is_full.then_some(Fullscreen::Borderless(None)));
            self.request_redraw();
        }
    }

    /// Ends every full screen.
    pub fn fill_window(&mut self) {
        self.fill_screen(FullScreen::default());
    }

    /// Ends the full screen that a page asked for. The one of the person stays.
    fn leave_full_page(&mut self) {
        if !self.full_screen.for_page {
            return;
        }
        if let Some(page) = self.seen().and_then(|tab| tab.page.as_ref()) {
            page.leave_full_screen();
        }
        self.fill_screen(FullScreen { for_page: false, ..self.full_screen });
    }

    /// Remembers the open tabs for the next start, if the person wants that.
    fn keep_tabs(&mut self) {
        let mut tabs = Vec::new();
        if self.memory.keeps_tabs() {
            let front = self.tabs.front_index();
            let all = self.tabs.iter().enumerate().filter_map(|(index, tab)| {
                LeftTab::new(tab, self.tabs.space_of(index)?, index == front)
            });
            tabs = all.take(MOST_KEPT).collect();
        }
        if self.kept_tabs != tabs {
            self.kept_tabs.clone_from(&tabs);
            self.keeper.keep_tabs(tabs);
        }
    }

    /// Lets the websites that the person comes back to have faster scripts, unless they said no.
    fn use_familiar(&mut self) {
        self.memory.set_familiar(self.keeper.familiar());
        let (usually, except) = self.memory.checks();
        self.engine.allow_checks(usually, except, &[]);
        let fast_sites = self.memory.fast_sites();
        if self.fast_sites == fast_sites {
            return;
        }
        let before = std::mem::replace(&mut self.fast_sites, fast_sites);
        self.engine.allow_fast_scripts(self.fast_sites.iter().map(String::as_str));
        // An open page keeps its JIT until it loads again. That is now if the person said no, but not
        // if they only deleted the history, or they would lose what they typed there.
        let lost: Vec<_> =
            before.into_iter().filter(|site| self.memory.refuses_fast_scripts(site)).collect();
        for tab in self.tabs.iter_mut().filter(|tab| tab.may_be_of(&lost)) {
            tab.load_again();
        }
    }

    /// Brings back the tabs of the last time. Only the one in front loads its page now.
    fn open_last_tabs(&mut self) {
        let mut front = None;
        let is_new = self.tabs.iter().all(Tab::is_start);
        for left in self.keeper.last_tabs() {
            if left.is_front && is_new {
                front = Some(self.tabs.len());
            }
            self.tabs.add_to_space(left.space, Tab::asleep(left));
        }
        if let Some(front) = front {
            self.select_tab(|tabs| tabs.select(front));
        }
    }

    /// Shows something of the browser's own in a tab without a page.
    fn bring_to_front(&mut self, front: Front) {
        self.stop_watching();
        if self.tabs.front().is_some_and(|tab| tab.page.is_some()) {
            self.act(Action::NewTab);
        }
        self.chrome.bring_to_front(front);
    }

    fn start_finding(&mut self) {
        if self.page().is_none() {
            self.chrome.start_finding_settings();
            return self.request_redraw();
        }
        self.page_has_keyboard = false;
        let text = self.chrome.start_finding().to_owned();
        self.act(Action::Find(text));
    }

    fn stop_finding(&mut self) {
        if self.chrome.is_finding() {
            self.chrome.stop_finding();
            self.ui.egui_ctx.memory_mut(|memory| memory.stop_text_input());
            self.page_has_keyboard = self.page().is_some();
        }
    }

    /// Does what the person allows.
    fn apply_settings(&mut self) {
        if self.keeper.set(self.memory.place(), self.memory.mode()) {
            // Websites may have stored something there before.
            self.engine.keep_sites(Some(self.keeper.store()));
            if self.memory.keeps_tabs() {
                self.open_last_tabs();
            }
        }
        self.use_familiar();
        let contents = self.memory.contents();
        self.ui.motion.set_still(contents.look.is_still);
        let spaces: Vec<_> = contents.spaces().iter().map(|space| space.id).collect();
        if self.tabs.keep_spaces(&spaces) {
            self.request_redraw();
        }
        if self.light != contents.look.light {
            self.light = contents.look.light;
            // The title bar follows, where it isn't ours.
            self.window.set_theme(match self.light {
                Light::Day => Some(Theme::Light),
                Light::Night => Some(Theme::Dark),
                Light::Computer => None,
            });
        }
        let is_night = self.light.is_night(self.is_dark());
        if self.is_night != is_night {
            self.is_night = is_night;
            for page in self.tabs.iter().filter_map(|tab| tab.page.as_ref()) {
                page.set_night(is_night);
            }
        }
        self.shield.set(contents.preset, contents.open_sites());
        let route = self.hidden.as_ref().map_or_else(|| contents.route.clone(), Hidden::route);
        if self.route != route {
            self.engine.use_route(&route);
            self.route = route;
        }
        // Until the file is open, nobody knows whether the person wants updates. The question about
        // them would go around a proxy.
        let may_ask = contents.updates && contents.route.proxy.is_none();
        self.updates.allow(self.memory.is_open() && may_ask);
        if self.memory.is_open() && !contents.updates {
            self.updates.forget_next();
        }
    }

    /// Goes back, forward or reloads, whether the tab shows a page or a message about it.
    fn move_in_tab(&mut self, act: impl FnOnce(&Page)) {
        let Some(tab) = self.tabs.front_mut() else { return };
        tab.crashed = false;
        if let Some(page) = &tab.page {
            act(page);
        }
    }

    /// Takes a file out of the questions of the page that the person sees.
    fn answer_offer(&mut self, index: usize) -> Option<Download> {
        let is_watching = self.aside.watch.is_some();
        let tab = self.seen_mut()?;
        let download = tab.offers.remove(index);
        if !is_watching && tab.is_empty() && tab.offers.is_empty() {
            // The tab opened only for this file.
            *tab = Tab::default();
            if self.tabs.len() > 1 {
                self.close_tab(self.tabs.front_index());
            } else {
                self.show_front_tab();
            }
        }
        Some(download)
    }

    /// Whether the window can close now. If not, it asks the person.
    fn may_close(&mut self) -> bool {
        self.closes |= self.downloads.unfinished() == 0;
        self.chrome.wants_to_close = !self.closes;
        self.request_redraw();
        self.closes
    }

    fn with_page(&self, act: impl FnOnce(&Page)) {
        if let Some(page) = self.page() {
            act(page);
        }
    }

    /// Lets Servo work and takes in what changed.
    fn update(&mut self) {
        self.serve_guests();
        self.serve_person();
        self.engine.work();
        if self.downloads.work() | self.updates.work() | self.meter.work() {
            self.request_redraw();
        }
        self.follow_relay();
        self.run_errands();
        self.ask_for_places();
        if self.chrome.wants_to_close && self.downloads.unfinished() == 0 {
            self.chrome.wants_to_close = false;
            self.closes = !self.downloads.has_failures();
        }
        self.take_page_events();
        self.take_aside_events();
        self.rouse();
    }

    /// Uses the connection of a hidden window as soon as it is there, and no longer than that.
    fn follow_relay(&mut self) {
        let Some(hidden) = &mut self.hidden else { return };
        if !hidden.work() {
            return;
        }
        let next = if hidden.is_open() { hidden.next.take() } else { None };
        let has_ended = hidden.has_ended();
        self.apply_settings();
        if let Some(url) = next {
            self.go_to(url);
        } else if has_ended && self.page().is_some() {
            self.chrome.tell("The connection ended. The start page can connect again.");
        }
        self.request_redraw();
    }

    /// Takes in what happened in all pages.
    pub fn take_page_events(&mut self) {
        let front = self.tabs.front_index();
        // The menus and pickers of a page are for the one who opened them.
        let works_in = self.guests.works_in();
        let mut redraw = false;
        let mut ticks_changed = false;
        let mut cursor_changed = false;
        let mut has_picture = false;
        let mut has_left = false;
        let mut has_new_visit = false;
        let mut has_new_address = false;
        let mut shown = Vec::new();
        // Behind the page of an agent, nobody sees this tab.
        let is_watching = self.aside.watch.is_some();
        let mut from_afar = Vec::new();
        let front_has_page = self.page().is_some();
        let is_in_sight = self.is_front_in_sight();
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let events = tab.page.as_ref().map(Page::take_events).unwrap_or_default();
            for event in events {
                if let Some(held) = &mut tab.agent {
                    held.take_in(&event);
                    if works_in == Some(held.id)
                        && !held.is_persons_turn()
                        && let PageEvent::Control(control) = &event
                        && held.declines(control)
                    {
                        continue;
                    }
                }
                // These come often and are handled individually below.
                redraw |= !matches!(
                    event,
                    PageEvent::NewFrame
                        | PageEvent::CursorChanged
                        | PageEvent::Changed
                        | PageEvent::Requested { .. }
                );
                let has_moved = matches!(event, PageEvent::Changed | PageEvent::Loaded);
                match event {
                    PageEvent::NewFrame => {
                        has_picture |= index == front && is_in_sight;
                        if index == front
                            && self.is_awake
                            && !is_in_sight
                            && let Some(page) = &tab.page
                        {
                            // Nothing else draws it now, and it goes on only after that.
                            page.paint();
                        }
                        if index != front
                            && tab.goes_on_behind
                            && let Some(page) = &tab.page
                        {
                            page.paint();
                        }
                    }
                    PageEvent::Changed => {
                        tab.page_changed();
                        if index == front {
                            redraw = true;
                        } else {
                            ticks_changed = true;
                        }
                    }
                    PageEvent::CursorChanged => cursor_changed |= index == front && !is_watching,
                    PageEvent::Icon { address, icon } => {
                        tab.icon = icon.and_then(Icon::new);
                        if let (Some(address), Some(icon)) = (address, &tab.icon) {
                            self.memory.add_icon(&address, icon);
                            self.keeper.add_icon(&address, icon);
                        }
                    }
                    PageEvent::Loaded => {
                        tab.arrived();
                        self.tidy.page_loaded(Instant::now());
                    }
                    PageEvent::FellAsleep => {
                        tab.fell_asleep();
                        self.tidy.page_ended(Instant::now());
                        redraw = true;
                    }
                    PageEvent::Leaving(address) => {
                        tab.leave(&address);
                        has_left |= index == front && !is_watching;
                        if let Some(held) = &tab.agent {
                            from_afar.push((held.seat.session, address));
                        }
                    }
                    PageEvent::Failed { address, why } => tab.failed(address, why),
                    PageEvent::File { download, in_tab } => {
                        if in_tab {
                            tab.stay();
                        }
                        tab.offer(download);
                    }
                    PageEvent::Requested { url, blocked, is_page } => {
                        let counts = self.memory.counts();
                        let counted = tab.add_request(url, blocked, is_page, counts);
                        // The start page shows the requests of all tabs.
                        ticks_changed |=
                            counted != Counted::Again && (index == front || !front_has_page);
                        if blocked.is_some() {
                            self.memory.write_tally_if_due();
                        }
                    }
                    PageEvent::Crashed(reason) => {
                        eprintln!("hedgewren: a page crashed: {reason}");
                        tab.crashed = true;
                        self.tidy.page_ended(Instant::now());
                        tab.controls.clear();
                    }
                    PageEvent::Opened(page) => {
                        page.set_night(self.is_night);
                        tab.opened.push(page);
                    }
                    PageEvent::Closed => tab.closes = true,
                    PageEvent::Control(Control::InputMethod(field)) => {
                        if index == front && !is_watching {
                            shown.push(Shown::Field(field));
                        }
                    }
                    // Nobody would know which page asks if it were in another tab.
                    PageEvent::Control(Control::FilePicker(wanted))
                        if index == front && !is_watching =>
                    {
                        shown.push(Shown::Picker(wanted, tab.address()));
                    }
                    // An agent has no use for that, and the person would wonder what happened.
                    PageEvent::FullScreen(is_full)
                        if index == front
                            && !is_watching
                            && tab.agent.as_ref().is_none_or(|held| {
                                works_in != Some(held.id) || held.is_persons_turn()
                            }) =>
                    {
                        shown.push(Shown::Full(is_full, tab.address()));
                    }
                    PageEvent::FullScreen(_) => {
                        if let Some(page) = &tab.page {
                            page.leave_full_screen();
                        }
                    }
                    PageEvent::Control(control) => {
                        if controls::is_supported(&control) {
                            tab.controls.push(control);
                        }
                    }
                    PageEvent::ControlGone(id) => {
                        tab.controls.retain(|control| control.id() != id);
                        shown.push(Shown::Gone(id));
                    }
                }
                has_new_address |= has_moved;
                if has_moved && let Some(visit) = tab.new_visit() {
                    self.keeper.visit(visit);
                    has_new_visit = true;
                }
            }
        }
        for (session, address) in from_afar {
            self.agent_visits(session, &address);
        }
        for shown in shown {
            self.take_in(shown);
        }
        if has_new_address {
            self.note_sites();
        }
        if has_new_visit {
            self.keep_tabs();
        }
        if has_left {
            self.leaves_page();
        }
        if cursor_changed {
            self.update_cursor();
        }
        // Each of these moves other tabs.
        while let Some(index) = self.find_tab(|tab| !tab.opened.is_empty()) {
            let page = self.tabs.get_mut(index).map(|tab| tab.opened.remove(0));
            let Some(page) = page.and_then(|page| self.agent_follows(index, page)) else {
                continue;
            };
            // Someone who opens a link this way wants to stay where they are for now.
            if self.opens_behind() {
                page.resize(self.chrome.page_size(self.window.scale_factor() as f32));
                page.hide();
                self.tabs.open_behind(index, Tab::with_page(page));
                self.request_redraw();
            } else {
                self.select_tab(|tabs| tabs.open(Tab::with_page(page)));
            }
        }
        while let Some(index) = self.find_tab(|tab| tab.closes) {
            self.agent_leaves(index);
            self.close_tab(index);
        }
        if redraw {
            self.request_redraw();
        } else {
            if ticks_changed {
                self.schedule_redraw(TICK_REDRAW_DELAY);
            }
            if has_picture {
                self.has_picture.set(true);
            }
        }
    }

    /// Whether the person clicked in a way that opens a link behind the page where they are.
    pub fn opens_behind(&self) -> bool {
        self.modifiers.control_key() || self.used_middle_button
    }

    /// The page that the person sees goes to another address.
    pub fn leaves_page(&mut self) {
        self.stop_finding();
        self.leave_full_page();
    }

    /// Does what the page that the person sees wants from the window.
    pub fn take_in(&mut self, shown: Shown) {
        let name = |address: Option<Url>| {
            let site = address.as_ref().and_then(site);
            site.unwrap_or("this page").to_owned()
        };
        match shown {
            Shown::Field(field) => {
                let place = field.position();
                let corner = self.chrome.page_area().min * self.window.scale_factor() as f32;
                self.text_field = Some(field.id());
                self.window.set_ime_allowed(true);
                self.window.set_ime_cursor_area(
                    PhysicalPosition::new(
                        place.min.x + corner.x as i32,
                        place.min.y + corner.y as i32,
                    ),
                    PhysicalSize::new(place.width(), place.height()),
                );
            }
            Shown::Gone(id) => {
                if self.text_field == Some(id) {
                    self.stop_text_input();
                }
            }
            Shown::Picker(picker, address) => {
                self.dialogs.upload(&self.window, picker, &name(address));
            }
            Shown::Full(for_page, address) => {
                self.fill_screen(FullScreen { for_page, ..self.full_screen });
                if for_page {
                    let text = format!("{} fills the screen. Press Esc to leave.", name(address));
                    self.chrome.tell(text);
                }
            }
        }
    }

    fn stop_text_input(&mut self) {
        if self.text_field.take().is_some() {
            self.window.set_ime_allowed(false);
        }
    }

    /// Draws the window whatever it shows now, because the system may have lost some of that.
    fn draw(&mut self) {
        self.ui.lose_picture();
        self.lay_out();
    }

    /// Draws what is different in the window, if that is due.
    fn draw_if_due(&mut self) {
        let is_due = |time: Option<Instant>| time.is_some_and(|time| time <= Instant::now());
        if !self.is_visible {
            return;
        }
        if is_due(self.next_layout()) {
            self.lay_out();
        } else if is_due(self.next_picture()) {
            self.has_picture.set(false);
            let is_page_new = std::mem::take(&mut self.chrome.is_page_new);
            let is_page_new = is_page_new | self.page().is_some_and(Page::paint);
            self.prepare();
            if self.ui.paint_again(&self.window, is_page_new) {
                self.present();
            }
        }
    }

    fn prepare(&mut self) {
        let is_there = self.surface.prepare();
        self.ui.begin(is_there);
    }

    /// Lays out the browser's own parts, and draws what looks different then.
    fn lay_out(&mut self) {
        let begins = Instant::now();
        self.has_news.set(false);
        self.has_picture.set(false);
        self.rests = None;
        *self.next_drawing() = None;
        let title = self.seen().filter(|tab| tab.page.is_some()).map(Tab::label);
        let name = if self.hidden.is_some() { hidden::NAME } else { hedgewren_core::NAME };
        let title = title.unwrap_or_else(|| name.to_owned());
        if self.title != title {
            self.window.set_title(&title);
            self.title = title;
        }

        let space = self.tabs.space();
        self.chrome.set_colours(&self.ui.egui_ctx, &self.memory, space, self.is_dark());
        #[cfg(windows)]
        self.colour_title_bar();

        // Paint the active page on its offscreen context before activating the window context,
        // avoiding an extra EGL/OpenGL context switch during steady-state layout frames.
        // The window has to know that this picture is new, or it would keep showing the old one.
        self.chrome.is_page_new |= self.page().is_some_and(Page::paint);
        self.surface.activate();
        let mut actions = Vec::new();
        self.meter.arrange(self.tabs.iter(), self.aside.tabs());
        let controls = self.aside.watched_mut().map(|tab| std::mem::take(&mut tab.controls));
        let mut sight = self.guests.sight(
            self.tabs.front(),
            self.aside.in_sight(),
            self.aside.watch.map(|watch| watch.id),
        );
        sight.controls = controls.unwrap_or_default().into();
        let sources = Sources {
            downloads: &self.downloads,
            updates: &self.updates,
            keeper: &self.keeper,
            hidden: self.hidden.as_ref(),
            sight,
            remote: self.guests.remote.as_ref(),
            meter: &self.meter,
            copy_page: &|| self.surface.copy_page(),
        };
        self.ui.run(&self.window, |root| {
            actions = self.chrome.show(root, &mut self.tabs, &mut self.memory, &sources);
        });
        let controls = sources.sight.controls.take();
        if let Some(tab) = self.aside.watched_mut() {
            tab.controls = controls;
        }
        let relay = self.hidden.as_ref().and_then(Hidden::relay);
        if let Some(time) = self.meter.go_on(&self.engine, relay) {
            let pause = time.saturating_duration_since(Instant::now());
            self.ui.egui_ctx.request_repaint_after(pause);
        }
        if self.reports {
            eprintln!("hedgewren: layout");
        }
        self.prepare();
        let is_page_new = std::mem::take(&mut self.chrome.is_page_new);
        let is_new = self.ui.paint(&self.window, self.page_place(), is_page_new);
        if is_new {
            self.present();
        }
        self.earliest = (!is_new).then(|| begins + PAUSE);
        // The person may have changed a setting or opened the file with them.
        self.apply_settings();
        for action in actions {
            self.act(action);
        }
        self.update_cursor();
    }

    fn present(&mut self) {
        let part = self.ui.take_drawn(&self.window);
        self.surface.present(part);
        if self.reports {
            eprintln!("hedgewren: picture");
            let size = self.window.inner_size();
            let share = part.map_or(1.0, |[_, _, width, height]| {
                f64::from(width) * f64::from(height) / f64::from(size.width * size.height)
            });
            eprintln!("hedgewren: {:.1} % of the window", share * 100.0);
        }
    }

    /// Gives the title bar, which belongs to Windows, the colours of the window. Windows 10 can't
    /// do that and leaves it as it is.
    #[cfg(windows)]
    fn colour_title_bar(&mut self) {
        use winit::platform::windows::{Color, WindowExtWindows};
        let colours = look::colours();
        if self.title_bar == Some(colours) {
            return;
        }
        let color = |color: egui::Color32| Color::from_rgb(color.r(), color.g(), color.b());
        self.window.set_title_background_color(Some(color(colours.ground)));
        self.window.set_title_text_color(color(colours.ink));
        self.window.set_border_color(Some(color(colours.shade)));
        self.title_bar = Some(colours);
    }

    /// Whether other programs on this computer are dark.
    fn is_dark(&self) -> bool {
        self.window.theme() == Some(Theme::Dark)
    }

    /// Lets the page choose the pointer while it is over the page.
    pub fn update_cursor(&self) {
        if !self.pointer_on_page {
            self.window.set_cursor_visible(true);
            return;
        }
        let Some(page) = self.page() else { return };
        let cursor = page.cursor();
        self.window.set_cursor_visible(cursor.is_some());
        if let Some(cursor) = cursor {
            self.window.set_cursor(cursor);
        }
    }

    /// Whether the pointer is over the page and nothing covers it there.
    fn is_over_page(&self) -> bool {
        let position = self.pointer_place();
        !wants_pointer(&self.ui.egui_ctx, &self.chrome, self.seen(), position)
    }

    /// The pointer's place in the window, in egui's units.
    fn pointer_place(&self) -> egui::Pos2 {
        let place = self.pointer.to_logical::<f32>(self.window.scale_factor());
        egui::pos2(place.x, place.y)
    }

    /// The pointer's place in the page, in pixels.
    fn place_in_page(&self) -> (f32, f32) {
        let area = self.chrome.page_area().min * self.window.scale_factor() as f32;
        (self.pointer.x as f32 - area.x, self.pointer.y as f32 - area.y)
    }

    fn window_event(&mut self, event: &WindowEvent) {
        let what = event;
        match event {
            WindowEvent::KeyboardInput { is_synthetic: false, .. } => {
                self.ui.motion.is_typing = true;
            }
            WindowEvent::MouseInput { .. } | WindowEvent::CursorMoved { .. } => {
                self.ui.motion.is_typing = false;
            }
            _ => {}
        }
        if matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { is_synthetic: false, .. }
        ) {
            self.guests.person_acted();
        }
        if self.pointer_left
            && let WindowEvent::MouseInput { device_id, .. }
            | WindowEvent::MouseWheel { device_id, .. } = event
        {
            // Another window was above this one and is gone. As long as nobody moves the pointer,
            // Windows doesn't say that it is here again.
            let position = self.pointer;
            self.window_event(&WindowEvent::CursorMoved { device_id: *device_id, position });
        }
        match event {
            WindowEvent::RedrawRequested => return self.draw(),
            // Windows gives a minimized window no size. Other systems say that it is covered.
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => {
                self.set_visible(false);
            }
            WindowEvent::Resized(size) => {
                self.surface.resize(*size);
                self.ui.motion.stop();
                self.set_visible(true);
                // While someone drags an edge of the window, Windows lets nothing else through.
                self.window.request_redraw();
            }
            WindowEvent::Focused(true) => {
                self.guests.show_door();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let pages = self.tabs.iter().filter_map(|tab| tab.page.as_ref());
                pages.for_each(|page| page.set_scale(*scale_factor as f32));
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = *position;
                self.pointer_left = false;
                let was_on_page = self.pointer_on_page;
                self.move_pointer();
                let is_dragging = self.ui.egui_ctx.egui_is_using_pointer();
                if was_on_page && self.pointer_on_page && !is_dragging {
                    // None of the browser's own parts is under the pointer, and egui draws them
                    // again for every movement it hears of. If the page changes, it says so.
                    return;
                }
                let stays =
                    !was_on_page && !self.pointer_on_page && self.ui.stays(self.pointer_place());
                self.ui.pointer_moved(&self.window, event);
                if stays {
                    self.rests = Some(Instant::now() + REST);
                } else {
                    // Several moves can arrive before the next layout.
                    *self.next_drawing() = Some(Instant::now());
                }
                return;
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer_left = true;
                if self.pointer_on_page {
                    self.pointer_on_page = false;
                    self.with_page(Page::pointer_left);
                }
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
                if self.waits_for_agent(event) =>
            {
                return;
            }
            WindowEvent::MouseInput { state, button, .. } if self.mouse_button(*button, *state) => {
                return;
            }
            WindowEvent::MouseWheel { delta, .. }
                if self.modifiers == ModifiersState::CONTROL && self.is_over_page() =>
            {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(delta) => (delta.y / PIXELS_PER_LINE) as f32,
                };
                // A touchpad sends many small parts of a notch.
                self.zoom_notches += notches;
                let zoom = if notches > 0.0 { Zoom::Larger } else { Zoom::Smaller };
                while self.zoom_notches.abs() >= 1.0 {
                    self.zoom_notches -= self.zoom_notches.signum();
                    self.zoom(zoom);
                }
                return;
            }
            WindowEvent::MouseWheel { delta, .. } if self.is_over_page() => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (f64::from(*x) * PIXELS_PER_LINE, f64::from(*y) * PIXELS_PER_LINE)
                    }
                    MouseScrollDelta::PixelDelta(delta) => (delta.x, delta.y),
                };
                let place = self.place_in_page();
                return self.with_page(|page| page.scroll(delta, place, self.modifiers));
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if event.state == ElementState::Pressed && self.shortcut(event) {
                    return;
                }
                if self.waits_for_agent(what) {
                    return;
                }
                if self.is_typing_in_page() {
                    self.count_visit();
                    return self.with_page(|page| page.key(event, self.modifiers));
                }
            }
            WindowEvent::Ime(_) if self.waits_for_agent(event) => return,
            WindowEvent::Ime(event) if self.is_typing_in_page() => {
                if self.text_field.is_some() || !matches!(event, Ime::Enabled) {
                    self.with_page(|page| page.input_method(event));
                }
                return;
            }
            _ => {}
        }
        if self.ui.on_window_event(&self.window, event).repaint {
            self.request_redraw();
        }
    }

    /// Keeps a click or key for the page until the agent lets go of it, because two who use the same
    /// pointer would only confuse the page. That takes a moment. Returns whether it has to wait.
    fn waits_for_agent(&mut self, event: &WindowEvent) -> bool {
        if self.waiting.is_empty() && !self.agent_has_hands() {
            return false;
        }
        let is_for_page = match event {
            WindowEvent::MouseInput { button: MouseButton::Back | MouseButton::Forward, .. } => {
                false
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, .. }
            | WindowEvent::MouseWheel { .. } => self.is_over_page(),
            // It belongs to a press that waits too.
            WindowEvent::MouseInput { button, .. } => self.waiting.iter().any(|waiting| {
                matches!(&waiting.event, WindowEvent::MouseInput { button: other, .. } if other == button)
            }),
            _ => self.is_typing_in_page(),
        };
        if is_for_page && self.waiting.len() < MOST_WAITING {
            let (event, pointer, since) = (event.clone(), self.pointer, Instant::now());
            self.waiting.push(Waiting { event, pointer, since });
        }
        is_for_page
    }

    /// Does what the person wanted while the agent pointed or typed in the same page.
    fn serve_person(&mut self) {
        if self.waiting.is_empty() || self.agent_has_hands() {
            return;
        }
        let pointer = self.pointer;
        for Waiting { event, pointer, since } in std::mem::take(&mut self.waiting) {
            // A button that is down has to come up again, however late that is.
            let ends = matches!(event, WindowEvent::MouseInput { button, .. }
                if self.pressed_on_page == Some(button));
            if since.elapsed() < LATE || ends {
                self.pointer = pointer;
                self.move_pointer();
                self.window_event(&event);
            }
        }
        self.pointer = pointer;
        self.move_pointer();
    }

    /// Notes that the person uses the page in front. Only a click or a key counts, because a page can
    /// open others by itself. The history hears nothing of clean pages.
    fn count_visit(&mut self) {
        if let Some(held) = self.seen_mut().and_then(|tab| tab.agent.as_mut()) {
            held.person_uses();
        }
        if self.aside.watch.is_some() {
            return;
        }
        if let Some(address) = self.tabs.front().and_then(Tab::page_address) {
            self.keeper.count_visit(&address);
        }
    }

    fn is_typing_in_page(&self) -> bool {
        let covered = self.seen().is_some_and(|tab| !tab.controls.is_empty());
        self.page_has_keyboard && self.page().is_some() && !covered
    }

    fn move_pointer(&mut self) {
        // While an agent points at something, that is where the pointer of the page has to stay.
        let is_taken = self.agent_has_hands();
        let over_page = self.is_over_page() && !is_taken || self.pressed_on_page.is_some();
        let place = self.place_in_page();
        if over_page {
            self.with_page(|page| page.pointer_moved(place));
        } else if self.pointer_on_page && !is_taken {
            self.with_page(Page::pointer_left);
        }
        if over_page != self.pointer_on_page {
            self.pointer_on_page = over_page;
            self.update_cursor();
        }
    }

    /// Handles a mouse button. Returns whether it was for the page.
    fn mouse_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        match (button, state) {
            (MouseButton::Back, ElementState::Pressed) => self.move_in_page(Action::Back),
            (MouseButton::Forward, ElementState::Pressed) => self.move_in_page(Action::Forward),
            (MouseButton::Back | MouseButton::Forward, ElementState::Released) => {}
            (_, ElementState::Pressed) if self.is_over_page() => {
                self.pressed_on_page = Some(button);
                self.used_middle_button = button == MouseButton::Middle;
                self.page_has_keyboard = true;
                self.ui.egui_ctx.memory_mut(|memory| memory.stop_text_input());
                let place = self.place_in_page();
                self.with_page(|page| page.mouse_button(button, state, place));
                self.count_visit();
                self.request_redraw();
            }
            (_, ElementState::Released) if self.pressed_on_page == Some(button) => {
                self.pressed_on_page = None;
                let place = self.place_in_page();
                self.with_page(|page| page.mouse_button(button, state, place));
            }
            (_, ElementState::Pressed) => {
                // A click on the browser's own parts takes the keyboard away from the page.
                if self.seen().is_none_or(|tab| tab.controls.is_empty()) {
                    self.page_has_keyboard = false;
                }
                return false;
            }
            _ => return false,
        }
        true
    }

    /// Runs a keyboard shortcut of the browser. Pages can't see or change these.
    fn shortcut(&mut self, event: &KeyEvent) -> bool {
        let control = self.modifiers == ModifiersState::CONTROL;
        let control_shift = self.modifiers == ModifiersState::CONTROL | ModifiersState::SHIFT;
        let alt = self.modifiers == ModifiersState::ALT;
        let plain = self.modifiers.is_empty();
        let front = self.tabs.front_index();
        self.used_middle_button = false;
        match &event.logical_key {
            // A page can't take this away.
            Key::Named(NamedKey::Escape) if self.full_screen.for_page => self.leave_full_page(),
            Key::Named(NamedKey::F11) if plain => self.act(Action::FillScreen),
            Key::Named(NamedKey::F4) if control => self.act(self.closing(front)),
            Key::Named(NamedKey::PageDown) if control => self.move_through_tabs(1),
            Key::Named(NamedKey::PageUp) if control => self.move_through_tabs(-1),
            Key::Character(text) if alt && text.eq_ignore_ascii_case("d") => self.edit_address(),
            Key::Named(NamedKey::Tab) if control => self.move_through_tabs(1),
            Key::Named(NamedKey::Tab) if control_shift => self.move_through_tabs(-1),
            Key::Named(NamedKey::ArrowLeft) if alt => self.move_in_page(Action::Back),
            Key::Named(NamedKey::ArrowRight) if alt => self.move_in_page(Action::Forward),
            Key::Named(NamedKey::BrowserBack) => self.move_in_page(Action::Back),
            Key::Named(NamedKey::BrowserForward) => self.move_in_page(Action::Forward),
            Key::Named(NamedKey::F5) if plain => self.move_in_page(Action::Reload),
            Key::Named(NamedKey::F3) if plain || self.modifiers == ModifiersState::SHIFT => {
                if self.chrome.is_finding() {
                    self.act(Action::FindNext(plain));
                } else {
                    self.start_finding();
                }
            }
            Key::Named(NamedKey::F6) if plain => self.edit_address(),
            Key::Named(NamedKey::F12) if plain => self.act(Action::Developer),
            Key::Named(NamedKey::F9) if plain => self.act(Action::ToggleSidebar),
            Key::Character(text) if control || control_shift => {
                match text.to_lowercase().as_str() {
                    "t" if control => self.act(Action::NewTab),
                    "t" => self.act(Action::ReopenTab),
                    "n" if control_shift => self.act(Action::OpenHidden(None)),
                    "s" if control => self.act(Action::SavePage),
                    "j" if control => self.act(Action::Downloads),
                    "p" if control && self.page().is_some() => {
                        self.chrome.tell(
                            "Hedgewren can't print yet. The menu with the dots opens this page in \
                             your system browser, which can.",
                        );
                        self.request_redraw();
                    }
                    "w" if control => self.act(self.closing(front)),
                    "l" if control => self.edit_address(),
                    "f" if control => self.start_finding(),
                    "d" if control => self.act(Action::Bookmark),
                    "h" if control => self.act(Action::History),
                    "," if control => self.act(Action::Settings),
                    "r" => self.move_in_page(Action::Reload),
                    "+" | "=" => self.zoom(Zoom::Larger),
                    "-" => self.zoom(Zoom::Smaller),
                    "0" if control => self.zoom(Zoom::Usual),
                    "9" if control => {
                        let order = sidebar::order(&self.tabs, self.memory.contents());
                        if let Some(&last) = order.last() {
                            self.act(Action::SelectTab(last));
                        }
                    }
                    _ => match digit(event.physical_key).filter(|_| control) {
                        Some(number) => {
                            let order = sidebar::order(&self.tabs, self.memory.contents());
                            if let Some(&index) = order.get(number - 1) {
                                self.act(Action::SelectTab(index));
                            }
                        }
                        None => return false,
                    },
                }
            }
            _ => return false,
        }
        true
    }

    /// Goes back, forward or reloads with a key or the mouse, in the page that the person sees. The
    /// buttons in the window are always about their own tab.
    fn move_in_page(&mut self, action: Action) {
        let Some(tab) = self.aside.watched_mut() else { return self.act(action) };
        tab.crashed = false;
        if let Some(page) = &tab.page {
            match action {
                Action::Back => page.go_back(),
                Action::Forward => page.go_forward(),
                _ => page.reload(),
            };
        }
        if let Some(held) = &mut tab.agent {
            held.failure = None;
            held.pointer = None;
            held.person_uses();
        }
        self.request_redraw();
    }

    /// What Ctrl+W does. Someone who watches an agent wants to be done with that, and not to lose the
    /// tab behind it.
    fn closing(&self, front: usize) -> Action {
        if self.aside.watch.is_some() { Action::StopWatching } else { Action::CloseTab(front) }
    }

    fn zoom(&self, zoom: Zoom) {
        self.with_page(|page| page.set_zoom(next_zoom(page.zoom(), zoom)));
        // The toolbar shows it.
        self.request_redraw();
    }

    fn edit_address(&mut self) {
        self.stop_watching();
        self.page_has_keyboard = false;
        // Otherwise there would be no address to see.
        self.leave_full_page();
        self.fill_screen(FullScreen::default());
        // On an empty tab, the field is on the start page.
        self.chrome.bring_to_front(Front::Start);
        self.chrome.go_to_address();
        self.request_redraw();
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.surface.activate();
        self.ui.destroy();
    }
}

/// The digit from 1 to 8 on this key, whatever the keyboard layout writes there.
fn digit(key: PhysicalKey) -> Option<usize> {
    let PhysicalKey::Code(code) = key else { return None };
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
    ];
    digits.iter().position(|digit| *digit == code).map(|index| index + 1)
}

/// The next size of a page.
fn next_zoom(now: f32, zoom: Zoom) -> f32 {
    let mut sizes = ZOOMS.into_iter();
    // What Servo gives back may be a tiny bit different.
    let next = match zoom {
        Zoom::Larger => sizes.find(|&size| size > now + 0.01),
        Zoom::Smaller => sizes.rfind(|&size| size < now - 0.01),
        Zoom::Usual => Some(1.0),
    };
    next.unwrap_or(now)
}

fn open_in_system_browser(url: &Url) {
    // Windows starts a program for some other kinds of address.
    if matches!(url.scheme(), "http" | "https")
        && let Err(error) = open::that_detached(url.as_str())
    {
        eprintln!("hedgewren: can't open the system browser: {error}");
    }
}

impl ApplicationHandler<Signal> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.is_some() {
            return;
        }
        let Some(memory) = self.memory.take() else { return };
        match Browser::open(event_loop, &self.proxy, &self.folder, memory) {
            Ok(mut browser) => {
                match self.url.take() {
                    Some(url) => browser.go_to(url),
                    None if browser.page().is_some() => {}
                    None => browser.edit_address(),
                }
                self.browser = Some(browser);
            }
            Err(error) => {
                eprintln!("hedgewren: {error}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, signal: Signal) {
        let Some(browser) = &mut self.browser else { return };
        if let Signal::ScreenReader(event) = signal {
            let ctx = &browser.ui.egui_ctx;
            match event.window_event {
                accesskit_winit::WindowEvent::InitialTreeRequested => ctx.enable_accesskit(),
                accesskit_winit::WindowEvent::AccessibilityDeactivated => ctx.disable_accesskit(),
                accesskit_winit::WindowEvent::ActionRequested(request) => {
                    browser.ui.egui_winit.on_accesskit_action_request(request);
                }
            }
            browser.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(browser) = &mut self.browser else { return };
        if event == WindowEvent::CloseRequested {
            if browser.may_close() {
                event_loop.exit();
            }
            return;
        }
        browser.window_event(&event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(browser) = &mut self.browser else { return };
        browser.draw_if_due();
        browser.update();
        browser.tidy_if_due();
        if browser.tabs.is_empty() && !browser.may_close() {
            // The question needs a tab to be in.
            browser.select_tab(|tabs| tabs.open_last(Tab::default()));
        }
        if browser.closes {
            event_loop.exit();
            return;
        }
        let aside = browser.look_after_aside();
        let sleep = browser.let_tabs_sleep();
        let next = browser.next().into_iter().chain(browser.next_tidying());
        let next = next.chain(aside).chain(sleep).min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(browser) = &self.browser {
            browser.window.set_visible(false);
        }
        end_soon(self.folder.clone());
        if let Some(browser) = &mut self.browser {
            // Closing the window isn't the same as closing its tabs.
            browser.keep_tabs();
            // The engine still knows what websites stored.
            browser.keeper.finish();
            browser.memory.write_tally();
            browser.memory.end();
            if browser.starts_again {
                ending::start_again();
            }
        }
        // Close every page before the program goes on to delete the temporary files.
        self.browser = None;
    }
}

/// How long nobody has to look at a tab until it sleeps. The tests don't want to wait that long.
fn sleep_after() -> Duration {
    let seconds = std::env::var(SLEEP_AFTER).ok().and_then(|seconds| seconds.parse().ok());
    seconds.map_or(UNSEEN_UNTIL_SLEEP, Duration::from_secs)
}

/// Ends the program even if a page never does. The engine waits for every page, however long one
/// takes, and nobody would notice that the program is still there without its window.
pub fn end_soon(temporary_folder: PathBuf) {
    thread::spawn(move || {
        thread::sleep(CLOSING_TIME);
        eprintln!("hedgewren: a page didn't end, so the browser ends without it");
        // What can't be deleted now, the next browser deletes when it starts.
        let _ = fs::remove_dir_all(temporary_folder);
        ending::finish();
        process::exit(0);
    });
}

/// Wakes the event loop.
#[derive(Debug)]
pub enum Signal {
    /// Servo has work to do.
    Work,
    ScreenReader(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Signal {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::ScreenReader(event)
    }
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Signal>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // This fails only once the window is closed, when there is nothing left to do.
        let _ = self.0.send_event(Signal::Work);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gets_larger_and_smaller_in_steps() {
        let mut zoom = 1.0;
        for _ in 0..3 {
            zoom = next_zoom(zoom, Zoom::Larger);
        }
        assert_eq!(zoom, 1.5);
        assert_eq!(next_zoom(1.099_999, Zoom::Smaller), 1.0);
        assert_eq!(next_zoom(0.3, Zoom::Smaller), 0.3);
        assert_eq!(next_zoom(5.0, Zoom::Larger), 5.0);
        assert_eq!(next_zoom(zoom, Zoom::Usual), 1.0);
    }
}
