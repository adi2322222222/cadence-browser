//! The only part of Cadence that talks to Servo.
//!
//! The rest of the browser uses [`Engine`] and [`Page`], so a breaking Servo release
//! should only need changes here.

mod page_process;
mod settings;

use std::cell::RefCell;
use std::rc::Rc;

pub use page_process::{page_process_token, run_page_process};
pub use servo::EventLoopWaker;
use servo::{
    DevicePoint, InputEvent, LoadStatus, RenderingContext, Servo, ServoBuilder,
    SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate, WheelDelta, WheelEvent,
    WheelMode, WindowRenderingContext,
};
pub use url::Url;
use winit::dpi::PhysicalSize;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};

/// Something that went wrong while setting up a place to draw.
pub type SurfaceError = Box<dyn std::error::Error>;

/// The running web engine. There is one per browser.
pub struct Engine {
    servo: Servo,
}

impl Engine {
    /// Starts Servo. `waker` has to make the event loop call [`Engine::work`] soon.
    pub fn start(waker: Box<dyn EventLoopWaker>) -> Self {
        // This fails only if a provider is already set, and we never set another one.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        page_process::report_panics();
        let servo = ServoBuilder::default()
            .opts(settings::options())
            .preferences(settings::preferences())
            .event_loop_waker(waker)
            .build();
        servo.setup_logging();
        Self { servo }
    }

    /// Handles everything Servo has queued up since the last call.
    pub fn work(&self) {
        self.servo.spin_event_loop();
    }

    /// Opens `url` as a new page that draws on `surface`.
    pub fn open(&self, url: Url, surface: &Surface, scale: f32) -> Page {
        let events = Rc::new(Events::default());
        let view = WebViewBuilder::new(&self.servo, surface.0.clone())
            .url(url)
            .hidpi_scale_factor(euclid::Scale::new(scale))
            .delegate(events.clone())
            .build();
        view.show();
        view.set_focused(true);
        Page { view, surface: surface.0.clone(), events }
    }
}

/// Something a page can draw on.
pub struct Surface(Rc<dyn RenderingContext>);

impl Surface {
    /// Draws straight to a window.
    pub fn window(
        window: &(impl HasWindowHandle + HasDisplayHandle),
        size: PhysicalSize<u32>,
    ) -> Result<Self, SurfaceError> {
        let context =
            WindowRenderingContext::new(window.display_handle()?, window.window_handle()?, size)
                .map_err(|error| format!("can't draw on this window: {error:?}"))?;
        Self::activate(Rc::new(context))
    }

    /// Draws in memory, without a window or a graphics card.
    pub fn offscreen(size: PhysicalSize<u32>) -> Result<Self, SurfaceError> {
        let context = SoftwareRenderingContext::new(size)
            .map_err(|error| format!("can't draw in memory: {error:?}"))?;
        Self::activate(Rc::new(context))
    }

    fn activate(context: Rc<dyn RenderingContext>) -> Result<Self, SurfaceError> {
        context.make_current().map_err(|error| format!("can't use this surface: {error:?}"))?;
        Ok(Self(context))
    }
}

/// Something that happened to a page.
#[derive(Clone, Debug, PartialEq)]
pub enum PageEvent {
    /// There is something new to draw. Call [`Page::paint`].
    NewFrame,
    TitleChanged(Option<String>),
    Loaded,
    Crashed(String),
}

/// One open page.
pub struct Page {
    view: WebView,
    surface: Rc<dyn RenderingContext>,
    events: Rc<Events>,
}

impl Page {
    /// Takes everything that happened since the last call.
    pub fn take_events(&self) -> Vec<PageEvent> {
        self.events.0.take()
    }

    pub fn title(&self) -> Option<String> {
        self.view.page_title()
    }

    pub fn paint(&self) {
        self.view.paint();
        self.surface.present();
    }

    pub fn resize(&self, size: PhysicalSize<u32>) {
        // Servo refuses empty surfaces, and a minimized window has no size.
        if size.width > 0 && size.height > 0 {
            self.view.resize(size);
        }
    }

    /// Scrolls by a number of pixels, with the pointer at `position`.
    pub fn scroll(&self, delta: (f64, f64), position: (f32, f32)) {
        self.view.notify_input_event(InputEvent::Wheel(WheelEvent::new(
            WheelDelta { x: delta.0, y: delta.1, z: 0.0, mode: WheelMode::DeltaPixel },
            DevicePoint::new(position.0, position.1).into(),
            servo::Modifiers::default(),
        )));
    }
}

/// Collects what Servo tells us about a page until the browser asks for it.
#[derive(Default)]
struct Events(RefCell<Vec<PageEvent>>);

impl Events {
    fn push(&self, event: PageEvent) {
        self.0.borrow_mut().push(event);
    }
}

impl WebViewDelegate for Events {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.push(PageEvent::NewFrame);
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        self.push(PageEvent::TitleChanged(title));
    }

    fn notify_load_status_changed(&self, _: WebView, status: LoadStatus) {
        if status == LoadStatus::Complete {
            self.push(PageEvent::Loaded);
        }
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        self.push(PageEvent::Crashed(reason));
    }
}
