//! Runs tests from the shared [web platform tests](https://web-platform-tests.org) and prints
//! one line for every result. `tests/web-platform/run.sh` prepares everything and starts this.
//!
//! It has Hedgewren's settings, but also trusts the certificate of the test websites, opens some
//! of them without encryption and lets them open windows. The browser itself never does any of
//! that, so this is a program of its own.

#[path = "../src/settings.rs"]
#[allow(dead_code)]
mod settings;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use servo::{
    ConsoleLogLevel, CreateNewWebViewRequest, DevicePoint, EventLoopWaker, InputEvent, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, Opts, Preferences, RenderingContext,
    ServoBuilder, SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate,
};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(70);

/// `tests/web-platform/report.js` puts this in front of the results.
const RESULTS: &str = "results of the tests: ";
/// `tests/web-platform/driver.js` puts this in front of what the browser should do.
const TASK: &str = "the browser has to: ";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        return hedgewren_engine::run_page_process(token);
    }
    let mut arguments = std::env::args().skip(1);
    let certificate = arguments.next().expect("give the path of the certificate first");
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    // Without rules, no part of a page loads.
    let folder = tempfile::tempdir().unwrap();
    hedgewren_gate::listen(folder.path(), Arc::new(|_: &Request| Verdict::Allow), || {});
    let (sender, wakeups) = sync_channel(1);
    let servo = ServoBuilder::default()
        .opts(Opts { certificate_path: Some(certificate), ..settings::options() })
        .preferences(Preferences { network_enforce_tls_enabled: false, ..settings::preferences() })
        .event_loop_waker(Box::new(Waker(sender)))
        .build();
    let surface: Rc<dyn RenderingContext> =
        Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(800, 600)).unwrap());
    for address in arguments {
        let windows = Rc::new(Windows {
            surface: surface.clone(),
            opened: RefCell::default(),
            results: RefCell::default(),
            changed: RefCell::default(),
        });
        let test = WebViewBuilder::new(&servo, surface.clone())
            .url(Url::parse(&address).unwrap())
            .delegate(windows.clone())
            .build();
        test.show();
        let end = Instant::now() + TIME_LIMIT;
        while windows.results.borrow().is_none() && Instant::now() < end {
            servo.spin_event_loop();
            // Nobody looks at it, but a page that waits for its next frame gets it only after this.
            windows.changed.take().iter().for_each(WebView::paint);
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
        let path = Url::parse(&address).unwrap().path().to_owned();
        match windows.results.take() {
            Some(results) => results.lines().for_each(|result| println!("{path}\t{result}")),
            None => println!("{path}\tTIMEOUT"),
        }
        windows.opened.borrow_mut().clear();
    }
}

/// The windows of one test.
struct Windows {
    surface: Rc<dyn RenderingContext>,
    opened: RefCell<Vec<WebView>>,
    results: RefCell<Option<String>>,
    /// The ones that have something new to show.
    changed: RefCell<Vec<WebView>>,
}

impl WebViewDelegate for Windows {
    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let window = request.builder(self.surface.clone()).delegate(parent.delegate()).build();
        window.show();
        self.opened.borrow_mut().push(window);
    }

    fn notify_closed(&self, window: WebView) {
        self.opened.borrow_mut().retain(|other| *other != window);
    }

    fn notify_new_frame_ready(&self, window: WebView) {
        let mut changed = self.changed.borrow_mut();
        if !changed.contains(&window) {
            changed.push(window);
        }
    }

    fn show_console_message(&self, page: WebView, _: ConsoleLogLevel, message: String) {
        if let Some(results) = message.strip_prefix(RESULTS) {
            *self.results.borrow_mut() = Some(results.to_owned());
        }
        match message.strip_prefix(TASK).map(|task| task.split(' ').collect::<Vec<_>>()).as_deref()
        {
            Some(["delete", "all", "cookies"]) => hedgewren_gate::forget_sites(),
            Some(["click", x, y]) => click(&page, x.parse().unwrap(), y.parse().unwrap()),
            _ => {}
        }
    }
}

fn click(page: &WebView, x: f32, y: f32) {
    let place = DevicePoint::new(x, y).into();
    page.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(place)));
    for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
        let press = MouseButtonEvent::new(action, MouseButton::Primary, place);
        page.notify_input_event(InputEvent::MouseButton(press));
    }
}

#[derive(Clone)]
struct Waker(SyncSender<()>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.try_send(());
    }
}
