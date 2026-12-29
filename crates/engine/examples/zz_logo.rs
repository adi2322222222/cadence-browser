//! A trial: opens a page, runs a script in it and prints what it returns. Must not ship.
//! zz_logo <seconds> <picture> <script file> <address>
#[path = "../src/settings.rs"]
#[allow(dead_code)]
mod settings;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use servo::{
    EventLoopWaker, JSValue, Opts, Preferences, RenderingContext, ServoBuilder,
    SoftwareRenderingContext, WebViewBuilder,
};
use winit::dpi::PhysicalSize;

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        return hedgewren_engine::run_page_process(token);
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let limit = Duration::from_secs(arguments[0].parse().unwrap());
    let script = std::fs::read_to_string(&arguments[2]).unwrap();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let folder = tempfile::tempdir().unwrap();
    hedgewren_gate::listen(folder.path(), Arc::new(|_: &Request| Verdict::Allow), || {});
    let (sender, wakeups) = sync_channel(1);
    let servo = ServoBuilder::default()
        .opts(Opts { ..settings::options() })
        .preferences(Preferences { network_enforce_tls_enabled: false, ..settings::preferences() })
        .event_loop_waker(Box::new(Waker(sender)))
        .build();
    let surface: Rc<dyn RenderingContext> =
        Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(1280, 800)).unwrap());
    let page = WebViewBuilder::new(&servo, surface.clone())
        .url(Url::parse(&arguments[3]).unwrap())
        .build();
    page.show();
    let spin = |until: &dyn Fn() -> bool, limit: Duration| {
        let start = Instant::now();
        while start.elapsed() < limit && !until() {
            servo.spin_event_loop();
            page.paint();
            surface.present();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    spin(&|| false, limit);
    eprintln!("{:?}", page.page_title());
    let done = Rc::new(Cell::new(false));
    let flag = done.clone();
    page.evaluate_javascript(script, move |value| {
        match value {
            Ok(JSValue::String(text)) => println!("{text}"),
            other => println!("{other:?}"),
        }
        flag.set(true);
    });
    spin(&|| done.get(), Duration::from_secs(10));
    page.paint();
    let all = servo::DeviceIntRect::from_size(servo::DeviceIntSize::new(1280, 800));
    surface.read_to_image(all).unwrap().save(&arguments[1]).unwrap();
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
