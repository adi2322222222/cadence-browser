//! Opens pages without a window and reports how each one went.

use std::process::ExitCode;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use cadence_engine::{Engine, EventLoopWaker, PageEvent, Surface, Url};
use winit::dpi::PhysicalSize;

/// When this variable is set, every page process prints its process id.
pub const REPORT_PROCESSES: &str = "CADENCE_REPORT_PROCESSES";

const TIME_LIMIT: Duration = Duration::from_secs(60);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 800);

/// The titles of Servo's own error pages. Servo 0.9.0 has no other way to tell us that a
/// page failed to load.
const ERROR_TITLES: [&str; 2] = ["Error loading page", "Certificate error"];

enum Outcome {
    Loaded,
    Crashed(String),
    TimedOut,
}

/// Succeeds only if every page finished loading and none crashed.
pub fn run(urls: &[Url]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (waker, wakeups) = Waker::new();
    let surface = Surface::offscreen(SIZE)?;
    let engine = Engine::start(Box::new(waker));

    let mut failures = 0;
    for url in urls {
        let started = Instant::now();
        let page = engine.open(url.clone(), &surface, 1.0);
        let outcome = wait_until_loaded(&engine, &page, &wakeups, started + TIME_LIMIT);
        let time = started.elapsed().as_millis();
        let title = page.title().unwrap_or_default();
        match outcome {
            Outcome::Loaded if ERROR_TITLES.contains(&title.as_str()) => {
                failures += 1;
                println!("failed\t{time} ms\t{url}\t{title}");
            }
            Outcome::Loaded => println!("loaded\t{time} ms\t{url}\t{title}"),
            Outcome::Crashed(reason) => {
                failures += 1;
                println!("crashed\t{time} ms\t{url}\t{reason}");
            }
            Outcome::TimedOut => {
                failures += 1;
                println!("timed out\t{time} ms\t{url}\t{title}");
            }
        }
    }
    println!("{} of {} pages loaded", urls.len() - failures, urls.len());
    Ok(if failures == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn wait_until_loaded(
    engine: &Engine,
    page: &cadence_engine::Page,
    wakeups: &Receiver<()>,
    deadline: Instant,
) -> Outcome {
    loop {
        engine.work();
        for event in page.take_events() {
            match event {
                PageEvent::NewFrame => page.paint(),
                PageEvent::Loaded => return Outcome::Loaded,
                PageEvent::Crashed(reason) => return Outcome::Crashed(reason),
                PageEvent::TitleChanged(_) => {}
            }
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Outcome::TimedOut;
        };
        // Wake up now and then even without a signal, so animations keep moving.
        let _ = wakeups.recv_timeout(left.min(Duration::from_millis(16)));
    }
}

/// Lets Servo's threads wake the loop above.
#[derive(Clone)]
struct Waker(SyncSender<()>);

impl Waker {
    fn new() -> (Self, Receiver<()>) {
        let (sender, receiver) = sync_channel(1);
        (Self(sender), receiver)
    }
}

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // A full channel means the loop is already going to wake up.
        let _ = self.0.try_send(());
    }
}
