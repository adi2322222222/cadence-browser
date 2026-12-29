//! One open page: what it tells the browser and what the browser can do with it.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use hedgewren_core::{Unwanted, Url};
use hedgewren_gate::fence;
use hedgewren_gate::{
    Asker, Decision, Download, Errand, Failure, Mailbox, News, Purpose, Rules, Traffic, is_errand,
};
use hedgewren_sound::mixer;
use image::RgbaImage;
use servo::{
    CompositionEvent, CompositionState, ConsoleLogLevel, ContextMenuAction,
    CreateNewWebViewRequest, Cursor, DeviceIntPoint, DeviceIntRect, DevicePoint, EmbedderControl,
    EmbedderControlId, ImeEvent, InputEvent, InputEventId, InputEventResult, LoadStatus,
    MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, NavigationRequest,
    RenderingContext, ScreenGeometry, Theme, WebResourceLoad, WebView, WebViewBuilder,
    WebViewDelegate, WheelDelta, WheelEvent, WheelMode,
};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::CursorIcon;

use crate::Surface;
use crate::clipboard::PageClipboard;
use crate::find::{Finder, Found};
use crate::helper::file_in;
use crate::icon::shrink;
use crate::keys::{keyboard_event_from_winit, keyboard_modifiers_from_winit_modifiers};
use crate::requests::{carry_out, judge};
use crate::script::{Console, Trial, error_in_script};
use crate::sleep::Sleep;
use crate::surface::{self, CopyPage};

/// How long after a click or key press a page may open another tab. Without a limit, any page
/// could open one at any time. The web's own rules use the same five seconds.
const NEW_TAB_TIME: Duration = Duration::from_secs(5);

/// How soon after a press a drop-down menu has to close for us to think that Servo closed it.
const MENU_TIME: Duration = Duration::from_millis(500);

pub type Control = EmbedderControl;
pub type ControlId = EmbedderControlId;

/// Something that happened to a page.
pub enum PageEvent {
    /// There is something new to draw. Call [`Page::paint`].
    NewFrame,
    /// The title, address, history or loading state is different now.
    Changed,
    /// Only the pointer shape over the page changed.
    CursorChanged,
    /// The page has another icon, or none. See [`ICON_SIZE`](crate::ICON_SIZE).
    Icon {
        /// The page that it belongs to.
        address: Option<Url>,
        icon: Option<Vec<u8>>,
    },
    Loaded,
    /// The page takes almost no memory any more, until someone looks at it. See [`Page::fall_asleep`].
    FellAsleep,
    Crashed(String),
    /// The page starts to load another address.
    Leaving(Url),
    /// The page at this address couldn't be loaded, so Servo shows an error page there.
    Failed {
        address: Url,
        why: Failure,
    },
    /// A website sent a file. If it came in place of a page, the tab stays where it was.
    File {
        download: Download,
        in_tab: bool,
    },
    /// The page asked for something from the internet.
    Requested {
        url: Url,
        /// Why it was blocked, if it was.
        blocked: Option<Unwanted>,
        /// Whether this is the page itself and not a part of it.
        is_page: bool,
    },
    /// The page opened another page, which needs a tab of its own.
    Opened(Page),
    /// The page closed itself.
    Closed,
    /// The page wants to fill the whole screen, or doesn't any more. The person clicked in it
    /// shortly before.
    FullScreen(bool),
    /// The page wants to show a menu or a message, or to receive text.
    Control(Control),
    ControlGone(ControlId),
}

/// What a page is still busy with, as far as one can tell from outside.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pulse {
    /// When the last click or key went to the page, if the page isn't done with it yet.
    pub input: Option<Instant>,
    /// When there was something new to draw.
    pub drawn: Option<Instant>,
    pub traffic: Traffic,
}

/// One open page.
pub struct Page {
    view: WebView,
    surface: Rc<dyn RenderingContext>,
    /// Whether no other page draws there.
    has_own_surface: bool,
    listener: Rc<Listener>,
    finder: Finder,
    /// Whether the surface can hold something else than the last picture of this page.
    is_outdated: Cell<bool>,
}

impl Page {
    pub(crate) fn build(
        builder: WebViewBuilder,
        surface: &Surface,
        scale: f32,
        rules: Rules,
    ) -> Self {
        let listener = Rc::new(Listener {
            events: RefCell::default(),
            has_new_picture: Cell::default(),
            drawn: Cell::default(),
            sent: Cell::default(),
            news: OnceCell::new(),
            shown: RefCell::default(),
            allowed: RefCell::default(),
            moving_on: Cell::default(),
            stayed: Cell::default(),
            last_input: Cell::default(),
            clipboard: Rc::default(),
            press: Cell::default(),
            is_pressed: Cell::default(),
            menu: Cell::default(),
            press_again: Cell::default(),
            scale: Cell::new(scale),
            surface: surface.clone(),
            rules,
            console: RefCell::default(),
            trial: RefCell::default(),
            is_running: Cell::default(),
            sleep: Sleep::default(),
            was_sounding: Cell::default(),
        });
        let view = builder
            .hidpi_scale_factor(euclid::Scale::new(scale))
            .delegate(listener.clone())
            .clipboard_delegate(listener.clipboard.clone())
            .build();
        let _ = listener.news.set(Mailbox::new(view.id()));
        Self {
            view,
            surface: surface.context.clone(),
            has_own_surface: surface.is_own,
            listener,
            finder: Finder::default(),
            is_outdated: Cell::new(true),
        }
    }

    /// Whether sound comes from the page, also if nobody hears it because of [`Page::mute`].
    pub fn is_sounding(&self) -> bool {
        mixer::is_sounding(self.view.id())
    }

    pub fn is_muted(&self) -> bool {
        mixer::is_muted(self.view.id())
    }

    /// Keeps the page quiet, whatever it opens next.
    pub fn mute(&self, mute: bool) {
        mixer::mute(self.view.id(), mute);
    }

    /// Takes everything that happened since the last call.
    pub fn take_events(&self) -> Vec<PageEvent> {
        if let Some(point) = self.listener.press_again.take() {
            self.primary_button(MouseButtonAction::Down, point);
            if !self.listener.is_pressed.get() {
                self.primary_button(MouseButtonAction::Up, point);
            }
        }
        self.listener.read_news();
        let mut events = self.listener.events.take();
        if events.iter().any(|event| matches!(event, PageEvent::Leaving(_))) {
            self.finder.forget();
        } else if events.iter().any(|event| matches!(event, PageEvent::Loaded)) {
            self.finder.complete(&self.view);
        }
        let is_sounding = self.is_sounding();
        if self.finder.work(&self.view)
            || self.listener.was_sounding.replace(is_sounding) != is_sounding
        {
            events.push(PageEvent::Changed);
        }
        events
    }

    /// Looks for text in the page and selects the first match. [`PageEvent::Changed`] comes
    /// when there is a result.
    pub fn find(&self, text: &str) {
        self.finder.find(&self.view, text);
    }

    /// Selects the next match, or the one before.
    pub fn find_next(&self, forward: bool) {
        self.finder.step(&self.view, forward);
    }

    /// Which match is selected, or nothing as long as the page hasn't answered.
    pub fn found(&self) -> Option<Found> {
        self.finder.found()
    }

    fn primary_button(&self, action: MouseButtonAction, point: DevicePoint) {
        let event = MouseButtonEvent::new(action, servo::MouseButton::Primary, point.into());
        self.send(InputEvent::MouseButton(event));
    }

    pub fn title(&self) -> Option<String> {
        self.view.page_title().filter(|title| !title.is_empty())
    }

    pub fn address(&self) -> Option<Url> {
        self.view.url()
    }

    /// Where the link under the pointer leads.
    pub fn status(&self) -> Option<String> {
        self.view.status_text().filter(|status| !status.is_empty())
    }

    pub fn is_loading(&self) -> bool {
        // Servo doesn't notice when a file comes in place of a page.
        !self.listener.stayed.get()
            && matches!(self.view.load_status(), LoadStatus::Started | LoadStatus::HeadParsed)
    }

    pub fn can_go_back(&self) -> bool {
        self.view.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.view.can_go_forward()
    }

    pub fn go_back(&self) {
        if self.can_go_back() {
            self.view.go_back(1);
        }
    }

    pub fn go_forward(&self) {
        if self.can_go_forward() {
            self.view.go_forward(1);
        }
    }

    /// Loads the page that [`Failure::Blocked`] is about after all, just this once.
    pub fn open_anyway(&self) {
        self.listener.allowed.replace(self.address().map(|address| (address, Asker::Person)));
        self.view.reload();
    }

    pub fn reload(&self) {
        self.view.reload();
    }

    /// Brings a file for the person, whatever it is. The page doesn't hear of it. The file goes on
    /// arriving even if the page closes.
    pub fn fetch(&self, errand: Errand) -> Option<Download> {
        self.listener.fetch(&self.view, errand)
    }

    /// Tells the page that it doesn't fill the whole screen any more.
    pub fn leave_full_screen(&self) {
        self.view.exit_fullscreen();
    }

    pub fn load(&self, url: Url) {
        self.view.load(url);
    }

    /// Puts the page in front and gives it the keyboard.
    pub fn show(&self) {
        // Another page may have drawn on the surface.
        self.is_outdated.set(true);
        self.view.show();
        self.view.set_focused(true);
    }

    pub fn hide(&self) {
        self.view.set_focused(false);
        self.view.hide();
    }

    /// Draws the page, unless its last picture is still good. The window also draws itself when
    /// only its own buttons change. Returns whether there is a new picture now.
    pub fn paint(&self) -> bool {
        let has_new_picture = self.listener.has_new_picture.replace(false);
        if !self.is_outdated.replace(false) && !has_new_picture {
            return false;
        }
        if let Err(error) = self.surface.make_current() {
            log::error!("can't draw the page: {error:?}");
            // It has to try again the next time.
            self.is_outdated.set(true);
            return false;
        }
        self.view.paint();
        self.surface.present();
        true
    }

    /// Whether the page can be drawn while another one is in the window.
    pub fn has_own_surface(&self) -> bool {
        self.has_own_surface
    }

    /// Returns a function that copies the last picture of the page into the window, if the page has a
    /// surface of its own there.
    pub fn copy_own_picture(&self) -> Option<CopyPage> {
        self.has_own_surface.then(|| surface::copy_picture(&*self.surface, None))?
    }

    /// Returns a function that copies a part of the last picture of the page into the window. The
    /// four numbers are its left, top, width and height, in pixels from the top left corner of the
    /// page. The page has to have a surface of its own there.
    pub fn copy_picture(&self, part: [i32; 4]) -> Option<CopyPage> {
        surface::copy_picture(&*self.surface, Some(part))
    }

    /// How bright the last picture of the page is in each of `columns` by `rows` parts, row by row,
    /// from 0 to 1. The page has to have a surface of its own.
    pub fn brightness(&self, columns: usize, rows: usize) -> Option<Vec<f32>> {
        self.surface.make_current().ok()?;
        let size = self.surface.size2d().to_i32();
        let picture = self.surface.read_to_image(DeviceIntRect::from_size(size))?;
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let mut sums = vec![(0, 0); columns * rows];
        for (y, line) in picture.as_raw().chunks_exact(width * 4).enumerate() {
            let row = y * rows / height * columns;
            for (x, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
                let (sum, count) = &mut sums[row + x * columns / width];
                // The eye sees green best and blue least.
                *sum += 3 * u32::from(pixel[0]) + 6 * u32::from(pixel[1]) + u32::from(pixel[2]);
                *count += 1;
            }
        }
        let bright = |(sum, count): (u32, u32)| sum as f32 / (count.max(1) * 10 * 255) as f32;
        Some(sums.into_iter().map(bright).collect())
    }

    /// What the page looks like right now, even if some of its pictures are still missing. The page
    /// has to be the one that its surface shows.
    pub fn look(&self) -> Option<RgbaImage> {
        self.surface.make_current().ok()?;
        self.view.paint();
        // The window still has to show this too, so nothing here says that it did.
        let size = self.surface.size2d().to_i32();
        self.surface.read_to_image(DeviceIntRect::from_size(size))
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        let size = self.view.size();
        PhysicalSize::new(size.width as u32, size.height as u32)
    }

    pub fn resize(&self, size: PhysicalSize<u32>) {
        let current = self.view.size();
        let same = current.width == size.width as f32 && current.height == size.height as f32;
        // Servo refuses empty surfaces, and a minimized window has no size.
        if !same && size.width > 0 && size.height > 0 {
            self.is_outdated.set(true);
            self.view.resize(size);
        }
    }

    pub fn set_scale(&self, scale: f32) {
        self.listener.scale.set(scale);
        self.view.set_hidpi_scale_factor(euclid::Scale::new(scale));
    }

    /// How much the person zoomed in, where 1 is normal.
    pub fn zoom(&self) -> f32 {
        self.view.page_zoom()
    }

    pub fn set_zoom(&self, zoom: f32) {
        self.view.set_page_zoom(zoom);
    }

    /// Tells the page whether to look like night. Websites that have dark colours use them then.
    /// Until the first call, it is day, or as in the page that opened this one.
    pub fn set_night(&self, is_night: bool) {
        self.view.notify_theme_change(if is_night { Theme::Dark } else { Theme::Light });
    }

    /// The pointer that the page wants, or `None` if it hides it.
    pub fn cursor(&self) -> Option<CursorIcon> {
        cursor_icon(self.view.cursor())
    }

    // Positions are in pixels from the top left corner of the page.

    pub fn pointer_moved(&self, (x, y): (f32, f32)) {
        let point = DevicePoint::new(x, y).into();
        self.send(InputEvent::MouseMove(MouseMoveEvent::new(point)));
    }

    pub fn pointer_left(&self) {
        self.send(InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()));
    }

    pub fn mouse_button(&self, button: MouseButton, state: ElementState, (x, y): (f32, f32)) {
        let action = match state {
            ElementState::Pressed => MouseButtonAction::Down,
            ElementState::Released => MouseButtonAction::Up,
        };
        let button = match button {
            MouseButton::Left => servo::MouseButton::Primary,
            MouseButton::Right => servo::MouseButton::Secondary,
            MouseButton::Middle => servo::MouseButton::Auxiliary,
            MouseButton::Back => servo::MouseButton::Back,
            MouseButton::Forward => servo::MouseButton::Forward,
            MouseButton::Other(number) => servo::MouseButton::Other(number),
        };
        self.person_acted();
        self.send_button(action, button, DevicePoint::new(x, y));
    }

    pub(crate) fn send_button(
        &self,
        action: MouseButtonAction,
        button: servo::MouseButton,
        point: DevicePoint,
    ) {
        if button == servo::MouseButton::Primary {
            let is_pressed = action == MouseButtonAction::Down;
            self.listener.is_pressed.set(is_pressed);
            if is_pressed {
                self.listener.press.set(Some((Instant::now(), point)));
            }
        }
        self.send(InputEvent::MouseButton(MouseButtonEvent::new(action, button, point.into())));
    }

    /// Passes on what the person or an agent did.
    pub(crate) fn send(&self, event: InputEvent) {
        let only_looks = matches!(
            event,
            InputEvent::MouseMove(_) | InputEvent::MouseLeftViewport(_) | InputEvent::Wheel(_)
        );
        if !only_looks {
            self.listener.sleep.touched.set(true);
        }
        let event = self.view.notify_input_event(event);
        self.listener.sent.set(Some((event, Instant::now())));
    }

    pub fn pulse(&self) -> Pulse {
        Pulse {
            input: self.listener.sent.get().map(|(_, since)| since),
            drawn: self.listener.drawn.get(),
            traffic: self.listener.news.get().map(Mailbox::traffic).unwrap_or_default(),
        }
    }

    /// Tells the page that the person just did something on purpose. For a short time, it may then
    /// open a tab and copy something.
    fn person_acted(&self) {
        self.listener.last_input.set(Some(Instant::now()));
        fence::acted(self.view.id());
        self.listener.clipboard.person_acted();
    }

    /// Tells the page that the person chose something from its menu.
    pub fn person_chose(&self, action: ContextMenuAction) {
        self.person_acted();
        if action == ContextMenuAction::Paste {
            self.listener.clipboard.person_pasted();
        }
    }

    /// The same for an agent, which has a clipboard of its own.
    pub(crate) fn agent_acted(&self) {
        self.listener.last_input.set(Some(Instant::now()));
        fence::acted(self.view.id());
        self.listener.clipboard.agent_acted();
    }

    pub(crate) fn agent_pasted(&self) {
        self.listener.clipboard.person_pasted();
    }

    /// How many pixels of the window one pixel of the page takes.
    pub(crate) fn pixels(&self) -> f32 {
        self.listener.scale.get() * self.zoom()
    }

    /// Closes the person's own computer and home network to everyone in this tab, or opens them
    /// again. Meant for agents, because they open addresses that they found on websites.
    pub fn close_home(&self, closes: bool) {
        hedgewren_gate::close_home(self.view.id(), closes);
    }

    /// Whether this page is signed in nowhere. See [`Engine::open_clean`](crate::Engine::open_clean).
    pub fn is_clean(&self) -> bool {
        hedgewren_gate::is_clean(self.view.id())
    }

    pub(crate) fn view(&self) -> &WebView {
        &self.view
    }

    pub(crate) fn listener(&self) -> &Rc<Listener> {
        &self.listener
    }

    /// Scrolls by a number of pixels, with the pointer at the given position.
    pub fn scroll(&self, delta: (f64, f64), (x, y): (f32, f32), modifiers: ModifiersState) {
        self.send(InputEvent::Wheel(WheelEvent::new(
            WheelDelta { x: delta.0, y: delta.1, z: 0.0, mode: WheelMode::DeltaPixel },
            DevicePoint::new(x, y).into(),
            keyboard_modifiers_from_winit_modifiers(modifiers),
        )));
    }

    pub fn key(&self, event: &KeyEvent, modifiers: ModifiersState) {
        if event.state == ElementState::Pressed {
            self.person_acted();
            // People also scroll with the space bar.
            let writes = event.text.as_ref().is_some_and(|text| !text.trim().is_empty());
            if writes && !modifiers.control_key() || is_paste(event, modifiers) {
                self.listener.sleep.typed.set(true);
            }
            if is_paste(event, modifiers) {
                self.listener.clipboard.person_pasted();
            }
        }
        self.send(InputEvent::Keyboard(keyboard_event_from_winit(event, modifiers)));
    }

    /// Passes on text from an input method, which people use to type Chinese, for example.
    pub fn input_method(&self, event: &Ime) {
        let send = |state, data: &str| {
            self.listener.sleep.typed.set(true);
            let event = CompositionEvent { state, data: data.to_owned() };
            self.send(InputEvent::Ime(ImeEvent::Composition(event)));
        };
        match event {
            Ime::Enabled => send(CompositionState::Start, ""),
            Ime::Preedit(text, _) => send(CompositionState::Update, text),
            Ime::Commit(text) => {
                send(CompositionState::Update, text);
                send(CompositionState::End, text);
            }
            Ime::Disabled => {}
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.mute(false);
        hedgewren_gate::close_clean(self.view.id());
    }
}

/// Opens a page of the person's side for an agent that may not go home.
pub(crate) fn away_from_home(open: impl FnOnce() -> Page) -> Page {
    hedgewren_gate::open_away_from_home(|| {
        let page = open();
        (page.view.id(), page)
    })
}

/// Makes the page that `open` opens a clean one, before it can ask for anything.
pub(crate) fn clean(may_go_home: bool, purpose: Purpose, open: impl FnOnce() -> Page) -> Page {
    hedgewren_gate::open_clean(purpose, || {
        let page = open();
        page.close_home(!may_go_home);
        (page.view.id(), page)
    })
}

fn is_paste(event: &KeyEvent, modifiers: ModifiersState) -> bool {
    match &event.logical_key {
        Key::Character(letter) => modifiers.control_key() && letter.eq_ignore_ascii_case("v"),
        Key::Named(NamedKey::Insert) => modifiers.shift_key(),
        Key::Named(NamedKey::Paste) => true,
        _ => false,
    }
}

/// Collects what Servo tells us about a page until the browser asks for it.
pub(crate) struct Listener {
    events: RefCell<Vec<PageEvent>>,
    /// Whether Servo has something to draw that [`Page::paint`] hasn't drawn yet.
    has_new_picture: Cell<bool>,
    /// When there was something new to draw.
    drawn: Cell<Option<Instant>>,
    /// The last click, key or movement that went to the page, until the page is done with it.
    sent: Cell<Option<(InputEventId, Instant)>>,
    /// What the network says about this tab.
    pub(crate) news: OnceCell<Mailbox>,
    pub(crate) sleep: Sleep,
    /// What [`Page::is_sounding`] was when someone asked for news.
    was_sounding: Cell<bool>,
    /// The address of the page in the tab.
    shown: RefCell<Option<Url>>,
    /// The page that opens next, and who asked for it. If that was the person, it opens even if the
    /// rules are against it.
    allowed: RefCell<Option<(Url, Asker)>>,
    /// Whether the tab holds only the tiny page that leads to an address without tracking codes.
    moving_on: Cell<bool>,
    /// Whether a file came in place of the page that the tab was on its way to.
    stayed: Cell<bool>,
    /// When the person last clicked or typed in this page.
    last_input: Cell<Option<Instant>>,
    clipboard: Rc<PageClipboard>,
    /// When and where the main mouse button last went down, until a press is repeated.
    press: Cell<Option<(Instant, DevicePoint)>>,
    is_pressed: Cell<bool>,
    /// The drop-down menu that opened last.
    menu: Cell<Option<EmbedderControlId>>,
    /// Where to press the main mouse button again.
    press_again: Cell<Option<DevicePoint>>,
    scale: Cell<f32>,
    surface: Surface,
    rules: Rules,
    /// What the page wrote to its console, if someone wants to know.
    pub(crate) console: RefCell<Option<Console>>,
    pub(crate) trial: RefCell<Trial>,
    /// Whether the script of an agent has the page at the moment.
    pub(crate) is_running: Cell<bool>,
}

impl Listener {
    pub(crate) fn push(&self, event: PageEvent) {
        // The network was first, because Servo waits for it before it tells us anything.
        self.read_news();
        self.events.borrow_mut().push(event);
    }

    fn fetch(&self, view: &WebView, errand: Errand) -> Option<Download> {
        hedgewren_gate::fetch(view.id(), errand.without_codes(&self.rules))
    }

    /// What happens from now on doesn't come from a click or a key.
    pub(crate) fn forget_input(&self) {
        self.last_input.set(None);
        self.clipboard.forget();
    }

    /// Whether the person did something in the page just now.
    fn is_in_use(&self) -> bool {
        self.last_input.get().is_some_and(|time| time.elapsed() <= NEW_TAB_TIME)
    }

    fn read_news(&self) {
        for news in self.news.get().map(Mailbox::take).unwrap_or_default() {
            let event = match news {
                News::Failed { address, why } => {
                    PageEvent::Failed { address: address.into_url(), why }
                }
                News::File { download, in_tab } => {
                    if in_tab {
                        self.stayed.set(true);
                    }
                    PageEvent::File { download, in_tab }
                }
                News::Requested { url, blocked } => {
                    PageEvent::Requested { url, blocked, is_page: false }
                }
            };
            self.events.borrow_mut().push(event);
        }
    }
}

impl WebViewDelegate for Listener {
    /// Says that the page fills the whole screen. The real size of the screen and the place of the
    /// window would help websites to recognise the person.
    fn screen_geometry(&self, view: WebView) -> Option<ScreenGeometry> {
        let size = view.size().to_i32();
        Some(ScreenGeometry {
            size,
            available_size: size,
            window_rect: DeviceIntRect::from_origin_and_size(DeviceIntPoint::zero(), size),
        })
    }

    fn notify_new_frame_ready(&self, _: WebView) {
        self.has_new_picture.set(true);
        self.drawn.set(Some(Instant::now()));
        self.push(PageEvent::NewFrame);
    }

    /// The page gets everything in order, so it is done with all of it after the last one.
    fn notify_input_event_handled(&self, _: WebView, event: InputEventId, _: InputEventResult) {
        if self.sent.get().is_some_and(|(sent, _)| sent == event) {
            self.sent.set(None);
        }
    }

    fn notify_page_title_changed(&self, _: WebView, _: Option<String>) {
        self.push(PageEvent::Changed);
    }

    fn notify_favicon_changed(&self, view: WebView) {
        let address = self.shown.borrow().clone();
        self.push(PageEvent::Icon { address, icon: view.favicon().and_then(|icon| shrink(&icon)) });
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        if let Some(mailbox) = self.news.get() {
            mailbox.shows(url.clone());
        }
        self.shown.replace(Some(url));
        self.push(PageEvent::Changed);
    }

    fn notify_history_changed(&self, _: WebView, _: Vec<Url>, _: usize) {
        self.push(PageEvent::Changed);
    }

    fn notify_status_text_changed(&self, _: WebView, _: Option<String>) {
        self.push(PageEvent::Changed);
    }

    fn notify_cursor_changed(&self, _: WebView, _: Cursor) {
        self.push(PageEvent::CursorChanged);
    }

    fn notify_load_status_changed(&self, view: WebView, status: LoadStatus) {
        self.push(PageEvent::Changed);
        match status {
            LoadStatus::Started => self.sleep.starts(),
            LoadStatus::HeadParsed | LoadStatus::Stopped => {}
            LoadStatus::Complete if self.moving_on.get() => {}
            LoadStatus::Complete => {
                self.sleep.is_complete(&view);
                self.push(PageEvent::Loaded);
            }
        }
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        self.push(PageEvent::Crashed(reason));
    }

    fn notify_closed(&self, _: WebView) {
        self.push(PageEvent::Closed);
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        // Links to local files and to other programs don't work. The rules for requests would
        // stop them too, but this way the page stays instead of turning into an error.
        if !matches!(request.url.scheme(), "http" | "https" | "about" | "blob" | "data") {
            request.deny();
        }
    }

    fn request_create_new(&self, view: WebView, request: CreateNewWebViewRequest) {
        let may_open = self.is_in_use();
        // One click is good for one tab.
        self.last_input.take();
        if !may_open {
            return;
        }
        let is_clean = hedgewren_gate::is_clean(view.id());
        // What goes on behind the page in the window draws in a place of its own.
        let is_own = is_clean || self.surface.is_own;
        let surface = if is_own { self.surface.another() } else { Ok(self.surface.clone()) };
        let surface = match surface {
            Ok(surface) => surface,
            Err(error) => return log::error!("can't open another page: {error}"),
        };
        let open = || {
            let mut builder = request.builder(surface.context.clone());
            if let Some(additions) = view.user_content_manager() {
                builder = builder.user_content_manager(additions);
            }
            Page::build(builder, &surface, self.scale.get(), self.rules.clone())
        };
        let may_go_home = !hedgewren_gate::is_home_closed(view.id());
        let page = if is_clean { clean(may_go_home, Purpose::Use, open) } else { open() };
        self.push(PageEvent::Opened(page));
    }

    fn notify_fullscreen_state_changed(&self, view: WebView, is_full: bool) {
        // Otherwise a page could cover everything at any time, and look like another program.
        if is_full && !self.is_in_use() {
            view.exit_fullscreen();
        } else {
            self.push(PageEvent::FullScreen(is_full));
        }
    }

    fn show_console_message(&self, view: WebView, level: ConsoleLogLevel, message: String) {
        if let Some(errand) = file_in(&message, view.url().as_ref()) {
            if let Some(download) = self.fetch(&view, errand) {
                self.push(PageEvent::File { download, in_tab: false });
            }
            return;
        }
        let is_starting = !matches!(*self.trial.borrow(), Trial::Over);
        if let Some(mistake) = error_in_script(&message).filter(|_| is_starting) {
            self.trial.replace(Trial::Failed(mistake));
        } else if let Some(console) = &mut *self.console.borrow_mut() {
            console.add(&level, &message);
        }
    }

    /// Decides about the page in the tab and about files that the person asked for. The network
    /// decides about everything else and tells the [`Mailbox`].
    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let request = load.request();
        let asker = Asker::read(&request.headers);
        if is_errand(&request.headers) {
            // The page in the tab has nothing to do with it.
            let page = self.shown.borrow().clone();
            let decision = judge(&self.rules, request, page, asker);
            carry_out(load, &decision);
            return;
        }
        let url = request.url.clone().into_url();
        if !request.is_redirect {
            self.push(PageEvent::Leaving(url.clone()));
            if let Some(console) = &mut *self.console.borrow_mut() {
                console.clear();
            }
        }
        self.stayed.set(false);
        let allowed = self.allowed.take().filter(|(allowed, _)| *allowed == url);
        let asker = allowed.map_or(asker, |(_, asker)| asker);
        let decision = judge(&self.rules, request, Some(url.clone()), asker);
        self.moving_on.set(matches!(decision, Decision::OpenInstead(_)));
        if let Some(mailbox) = self.news.get() {
            mailbox.goes_to(url.clone(), decision != Decision::Send);
        }
        match &decision {
            Decision::Send => {
                self.push(PageEvent::Requested { url, blocked: None, is_page: true });
            }
            Decision::Block(unwanted, _) => {
                let why = Failure::of(*unwanted);
                self.push(PageEvent::Failed { address: url.clone(), why });
                self.push(PageEvent::Requested { url, blocked: Some(*unwanted), is_page: true });
            }
            Decision::OpenInstead(address) => {
                // The tiny page belongs to no site, so it would look like a stranger.
                if matches!(asker, Asker::Person | Asker::Neighbor) {
                    self.allowed.replace(Some((address.clone(), asker)));
                }
            }
            Decision::Internal | Decision::Skip => {}
        }
        // Last, because the parts of the page don't wait for this thread.
        carry_out(load, &decision);
    }

    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        if matches!(control, EmbedderControl::SelectElement(_)) {
            self.menu.set(Some(control.id()));
        }
        let is_window = matches!(control, EmbedderControl::FilePicker(_));
        if is_window && !self.is_in_use() {
            // Dropping it means that the person chose no file.
            return;
        }
        self.push(PageEvent::Control(control));
    }

    fn hide_embedder_control(&self, _: WebView, id: EmbedderControlId) {
        // A mistake in Servo 0.9.0: the first press on a drop-down menu opens it, but also selects
        // the field, which closes the menu again. Pressing once more opens it for good.
        if self.menu.take() == Some(id)
            && let Some((time, point)) = self.press.take()
            && time.elapsed() < MENU_TIME
        {
            self.press_again.set(Some(point));
        }
        self.push(PageEvent::ControlGone(id));
    }
}

fn cursor_icon(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::None => return None,
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    })
}
