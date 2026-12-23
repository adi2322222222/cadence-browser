//! A window in which the person can watch what an agent does, and stop it.
//!
//! It shows pictures of the page that the agent uses. A click on them does nothing, because two who
//! use one page at the same time would only confuse each other. The browser of the agent works the
//! same without this window, for example if there is no screen.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use egui::{
    Align, CentralPanel, Color32, ColorImage, Frame, Layout, Margin, Panel, Rect, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use egui_glow::EguiGlow;
use egui_winit::accesskit_winit;
use hedgewren_core::NAME;
use hedgewren_engine::{EventLoopWaker, Picture, SurfaceError, WindowSurface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::platform::pump_events::EventLoopExtPumpEvents;
use winit::window::{Theme, Window, WindowId};

use crate::inks::Inks;
use crate::look::{self, faded, ground, ink};
use crate::window::Signal;
use crate::{check, dots, parts};

const TITLE: &str = "AI agent";
const EDGE: i8 = 12;

/// Wakes the browser of an agent, with or without a window.
#[derive(Clone)]
pub struct Waker {
    always: check::Waker,
    window: Arc<OnceLock<EventLoopProxy<Signal>>>,
}

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        self.always.wake();
        if let Some(window) = self.window.get() {
            let _ = window.send_event(Signal::Work);
        }
    }
}

/// What the person sees of an agent.
#[derive(Default)]
struct Scene {
    /// What the agent does at the moment.
    doing: &'static str,
    address: String,
    picture: Option<ColorImage>,
    /// Where the agent pointed last, in pixels of the page.
    pointer: Option<(f32, f32)>,
}

pub struct Watcher {
    wakeups: Receiver<()>,
    /// This has to be dropped before the loop that it came from.
    view: View,
    /// There can be only one of these in the life of a program. Most never need one.
    event_loop: Option<EventLoop<Signal>>,
}

/// The part that hears about the window.
#[derive(Default)]
struct View {
    is_wanted: bool,
    /// Whether there is no way to open a window here.
    is_impossible: bool,
    proxy: Arc<OnceLock<EventLoopProxy<Signal>>>,
    window: Option<Shown>,
    scene: Scene,
    has_stopped: bool,
}

impl Watcher {
    pub fn new() -> (Self, Waker) {
        let (always, wakeups) = check::Waker::new();
        let window = Arc::new(OnceLock::new());
        let view = View { proxy: window.clone(), ..View::default() };
        let watcher = Self { wakeups, view, event_loop: None };
        (watcher, Waker { always, window })
    }

    /// Waits until something happens, but not longer than `most`.
    pub fn wait(&mut self, most: Option<Duration>) {
        let Some(event_loop) = &mut self.event_loop else {
            let _ = match most {
                Some(most) => self.wakeups.recv_timeout(most).ok(),
                None => self.wakeups.recv().ok(),
            };
            return;
        };
        // Every wish is in both places, so none gets lost between these two lines.
        let most = if self.wakeups.try_recv().is_ok() { Some(Duration::ZERO) } else { most };
        event_loop.pump_app_events(most, &mut self.view);
        let _ = self.wakeups.try_recv();
    }

    /// Opens the window or closes it.
    pub fn show(&mut self, wanted: bool) {
        if wanted && self.event_loop.is_none() && !self.view.is_impossible {
            match EventLoop::<Signal>::with_user_event().build() {
                Ok(event_loop) => {
                    let _ = self.view.proxy.set(event_loop.create_proxy());
                    self.event_loop = Some(event_loop);
                }
                Err(error) => {
                    eprintln!("hedgewren: nobody can watch the agent: {error}");
                    self.view.is_impossible = true;
                }
            }
        }
        if std::mem::replace(&mut self.view.is_wanted, wanted) != wanted {
            self.view.scene = Scene::default();
            if let Some(event_loop) = &mut self.event_loop {
                event_loop.pump_app_events(Some(Duration::ZERO), &mut self.view);
            }
        }
    }

    /// Whether someone may see a picture of the page now.
    pub fn is_open(&self) -> bool {
        self.view.window.as_ref().is_some_and(|window| window.is_visible)
    }

    pub fn say(&mut self, doing: &'static str) {
        if self.view.scene.doing != doing {
            self.view.scene.doing = doing;
            self.view.request_redraw();
        }
    }

    pub fn point(&mut self, place: Option<(f32, f32)>) {
        self.view.scene.pointer = place;
        self.view.request_redraw();
    }

    pub fn show_page(&mut self, address: String, picture: Picture) {
        let Picture { size, pixels } = picture;
        self.view.scene.address = address;
        self.view.scene.picture = Some(ColorImage::from_rgba_premultiplied(size, &pixels));
        self.view.request_redraw();
    }

    /// Whether the person closed the window since the last question.
    pub fn has_stopped(&mut self) -> bool {
        std::mem::take(&mut self.view.has_stopped)
    }
}

impl View {
    fn request_redraw(&self) {
        if let Some(shown) = self.window.as_ref().filter(|shown| shown.is_visible) {
            shown.window.request_redraw();
        }
    }

    fn stop(&mut self) {
        self.window = None;
        self.is_wanted = false;
        self.has_stopped = true;
    }
}

impl ApplicationHandler<Signal> for View {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn user_event(&mut self, _: &ActiveEventLoop, signal: Signal) {
        if let (Signal::ScreenReader(event), Some(shown)) = (signal, &mut self.window) {
            shown.screen_reader(event.window_event);
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(shown) = self.window.as_mut().filter(|shown| shown.window.id() == id) else {
            return;
        };
        let stops = match event {
            WindowEvent::CloseRequested => true,
            WindowEvent::RedrawRequested => shown.draw(&mut self.scene),
            event => {
                shown.hear(&event);
                false
            }
        };
        if stops {
            self.stop();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !self.is_wanted {
            self.window = None;
        } else if self.window.is_none()
            && !self.is_impossible
            && let Some(proxy) = self.proxy.get()
        {
            match Shown::open(event_loop, proxy) {
                Ok(shown) => self.window = Some(shown),
                Err(error) => {
                    eprintln!("hedgewren: nobody can watch the agent: {error}");
                    self.is_impossible = true;
                }
            }
        }
    }
}

/// The open window. Fields are dropped in this order, and what draws has to go before the window.
struct Shown {
    texture: Option<TextureHandle>,
    ui: EguiGlow,
    surface: WindowSurface,
    letters: look::MoreLetters,
    is_visible: bool,
    window: Window,
}

impl Shown {
    fn open(
        event_loop: &ActiveEventLoop,
        proxy: &EventLoopProxy<Signal>,
    ) -> Result<Self, SurfaceError> {
        let attributes = Window::default_attributes()
            .with_title(format!("{TITLE} - {NAME}"))
            .with_inner_size(LogicalSize::new(960.0, 652.0))
            .with_min_inner_size(LogicalSize::new(420.0, 320.0))
            // The person may be typing somewhere else.
            .with_active(false)
            .with_visible(false);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::IconExtWindows;
            attributes.with_window_icon(winit::window::Icon::from_resource(1, None).ok())
        };
        let window = event_loop.create_window(attributes)?;
        let surface = WindowSurface::new(&window, window.inner_size())?;
        let mut ui = EguiGlow::new(event_loop, surface.gl(), None, None, false);
        // Screen readers have to be connected before the window appears.
        ui.egui_winit.init_accesskit(event_loop, &window, proxy.clone());
        look::apply(&ui.egui_ctx);
        window.set_visible(true);
        window.request_redraw();
        let letters = look::MoreLetters::default();
        Ok(Self { texture: None, ui, surface, letters, is_visible: true, window })
    }

    fn screen_reader(&mut self, event: accesskit_winit::WindowEvent) {
        use accesskit_winit::WindowEvent::*;
        match event {
            InitialTreeRequested => self.ui.egui_ctx.enable_accesskit(),
            AccessibilityDeactivated => self.ui.egui_ctx.disable_accesskit(),
            ActionRequested(request) => self.ui.egui_winit.on_accesskit_action_request(request),
        }
        self.window.request_redraw();
    }

    fn hear(&mut self, event: &WindowEvent) {
        match event {
            // Windows gives a minimized window no size. Other systems say that it is covered.
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => {
                self.is_visible = false;
                return;
            }
            WindowEvent::Resized(size) => {
                self.surface.resize(*size);
                self.is_visible = true;
                self.window.request_redraw();
            }
            WindowEvent::Occluded(covered) => {
                self.is_visible = !covered;
                self.window.request_redraw();
            }
            _ => {}
        }
        if self.ui.on_window_event(&self.window, event).repaint {
            self.window.request_redraw();
        }
    }

    /// Returns whether the person wants the agent to stop.
    fn draw(&mut self, scene: &mut Scene) -> bool {
        let is_night = self.window.theme() == Some(Theme::Dark);
        // The choice of the person is in a file that agents never open.
        look::set(&self.ui.egui_ctx, Inks::default(), is_night);
        self.surface.activate();
        if let Some(picture) = scene.picture.take() {
            let options = TextureOptions::LINEAR;
            match &mut self.texture {
                Some(texture) => texture.set(picture, options),
                None => {
                    self.texture = Some(self.ui.egui_ctx.load_texture("page", picture, options));
                }
            }
        }
        let mut stops = false;
        let Self { ui, letters, texture, window, .. } = self;
        ui.run(window, |root| {
            letters.load_for(root.ctx(), &scene.address);
            stops = bar(root, scene);
            page(root, scene, texture.as_ref());
        });
        self.surface.prepare();
        self.ui.paint(&self.window);
        self.surface.present();
        if self.ui.egui_ctx.has_requested_repaint() {
            self.window.request_redraw();
        }
        stops
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.texture = None;
        self.surface.activate();
        self.ui.destroy();
    }
}

/// Says what happens, with a button that stops it. Returns whether someone pressed that.
fn bar(root: &mut Ui, scene: &Scene) -> bool {
    let mut stops = false;
    let frame = Frame::new().fill(ground()).inner_margin(Margin::symmetric(EDGE, 10));
    Panel::top("bar").frame(frame).show_separator_line(false).resizable(false).show(root, |ui| {
        let size = vec2(ui.available_width(), parts::BUTTON);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            stops = ui.button("Stop the agent").clicked();
            ui.add_space(8.0);
            let (rect, response) =
                ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
            let icon = pos2(rect.left() + 9.0, rect.center().y);
            dots::draw(ui.painter(), icon, ink(), dots::ROBOT);
            let font = look::bold(look::body());
            let end =
                parts::text(ui, rect.with_min_x(rect.left() + 28.0), scene.doing, font, ink());
            let place = rect.with_min_x(end + 14.0);
            parts::text(ui, place, &scene.address, look::body(), faded());
            let label = format!("{}. {}", scene.doing, scene.address);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label.as_str())
            });
        });
    });
    stops
}

/// Shows the page as large as it fits.
fn page(root: &mut Ui, scene: &Scene, texture: Option<&TextureHandle>) {
    CentralPanel::default().frame(Frame::new().fill(ground())).show(root, |ui| {
        let Some(texture) = texture else { return };
        let (room, size) = (ui.max_rect(), texture.size_vec2());
        let scale = (room.width() / size.x).min(room.height() / size.y);
        let area = Rect::from_center_size(room.center(), size * scale);
        let whole = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.0));
        ui.painter().image(texture.id(), area, whole, Color32::WHITE);
        if let Some((x, y)) = scene.pointer {
            let place = area.min + vec2(x, y) * scale;
            dots::pointer(&ui.painter().with_clip_rect(area), place);
        }
    });
}
