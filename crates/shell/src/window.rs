//! The browser window.

use cadence_engine::{Engine, EventLoopWaker, Page, PageEvent, Surface, SurfaceError, Url};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::error::EventLoopError;
use winit::event::{MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// How far one notch of a mouse wheel scrolls.
const PIXELS_PER_LINE: f64 = 76.0;

/// Shows `url` in a window until the person closes it.
pub fn run(url: Url) -> Result<(), EventLoopError> {
    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    let waker = Waker(event_loop.create_proxy());
    event_loop.run_app(&mut App { url, waker, browser: None })
}

struct App {
    url: Url,
    waker: Waker,
    browser: Option<Browser>,
}

/// Everything that exists only while the window is open.
///
/// Fields are dropped in this order: the page has to go before the engine, and both
/// before the window they draw on.
struct Browser {
    page: Page,
    engine: Engine,
    window: Window,
    pointer: PhysicalPosition<f64>,
}

impl Browser {
    fn open(event_loop: &ActiveEventLoop, url: Url, waker: Waker) -> Result<Self, SurfaceError> {
        let window =
            event_loop.create_window(Window::default_attributes().with_title("Cadence"))?;
        let surface = Surface::window(&window, window.inner_size())?;
        let engine = Engine::start(Box::new(waker));
        let page = engine.open(url, &surface, window.scale_factor() as f32);
        Ok(Self { page, engine, window, pointer: PhysicalPosition::default() })
    }

    /// Lets Servo work and shows what changed.
    fn update(&self) {
        self.engine.work();
        for event in self.page.take_events() {
            match event {
                PageEvent::NewFrame => self.window.request_redraw(),
                PageEvent::TitleChanged(title) => {
                    self.window.set_title(title.as_deref().unwrap_or("Cadence"));
                }
                PageEvent::Crashed(_) => self.window.set_title("This page crashed"),
                PageEvent::Loaded => {}
            }
        }
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.is_some() {
            return;
        }
        match Browser::open(event_loop, self.url.clone(), self.waker.clone()) {
            Ok(browser) => self.browser = Some(browser),
            Err(error) => {
                eprintln!("cadence: {error}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: Wake) {
        if let Some(browser) = &self.browser {
            browser.update();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(browser) = &mut self.browser else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => browser.page.paint(),
            WindowEvent::Resized(size) => browser.page.resize(size),
            WindowEvent::CursorMoved { position, .. } => browser.pointer = position,
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (f64::from(x) * PIXELS_PER_LINE, f64::from(y) * PIXELS_PER_LINE)
                    }
                    MouseScrollDelta::PixelDelta(delta) => (delta.x, delta.y),
                };
                browser.page.scroll(delta, (browser.pointer.x as f32, browser.pointer.y as f32));
            }
            _ => {}
        }
        browser.update();
    }
}

/// Sent to the event loop when Servo has work to do.
#[derive(Debug)]
struct Wake;

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // This fails only once the window is closed, when there is nothing left to do.
        let _ = self.0.send_event(Wake);
    }
}
