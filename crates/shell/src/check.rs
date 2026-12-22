//! Opens pages without a window and reports how each one went.

use std::path::Path;
use std::process::{self, ExitCode};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cadence_core::Url;
use cadence_engine::{Engine, EventLoopWaker, PageEvent, Surface};
use winit::dpi::PhysicalSize;

use crate::rules;

/// When this variable is set, every page process prints its process id.
pub const REPORT_PROCESSES: &str = "CADENCE_REPORT_PROCESSES";

const TIME_LIMIT: Duration = Duration::from_secs(60);
/// A browser that does nothing for this long is not coming back.
const FREEZE_LIMIT: Duration = Duration::from_secs(60);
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
pub fn run(urls: &[Url], temporary_folder: &Path) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // This has to be the first, so that it is the last to go and also watches the closing.
    let watch = Watch::start();
    let (waker, wakeups) = Waker::new();
    let surface = Surface::offscreen(SIZE)?;
    let engine = Engine::start(Box::new(waker), temporary_folder, rules::rules());

    let mut failures = 0;
    // The page before stays open, like a tab in the background.
    let mut background = None;
    for url in urls {
        watch.step(url.as_str());
        let started = Instant::now();
        let page = engine.open(url.clone(), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        let outcome = wait_until_loaded(&engine, &page, &wakeups, &watch, started + TIME_LIMIT);
        let time = started.elapsed().as_millis();
        let title = page.title().unwrap_or_default();
        page.hide();
        background = Some(page);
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
    drop(background);
    println!("{} of {} pages loaded", urls.len() - failures, urls.len());
    watch.step("closing");
    Ok(if failures == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn wait_until_loaded(
    engine: &Engine,
    page: &cadence_engine::Page,
    wakeups: &Receiver<()>,
    watch: &Watch,
    deadline: Instant,
) -> Outcome {
    loop {
        watch.still_going();
        engine.work();
        let mut new_frame = false;
        for event in page.take_events() {
            match event {
                PageEvent::NewFrame => new_frame = true,
                PageEvent::Loaded => return Outcome::Loaded,
                PageEvent::Crashed(reason) => return Outcome::Crashed(reason),
                _ => {}
            }
        }
        if new_frame {
            page.paint();
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Outcome::TimedOut;
        };
        // Wake up now and then even without a signal, so animations keep moving.
        let _ = wakeups.recv_timeout(left.min(Duration::from_millis(16)));
    }
}

/// Ends the program if the browser itself freezes, and says where. A page that hangs only
/// counts as timed out.
struct Watch {
    step: Arc<Mutex<String>>,
    signs_of_life: SyncSender<()>,
}

impl Watch {
    fn start() -> Self {
        let step = Arc::new(Mutex::new("starting".to_owned()));
        let (signs_of_life, receiver) = sync_channel(1);
        let current_step = step.clone();
        thread::spawn(move || {
            loop {
                match receiver.recv_timeout(FREEZE_LIMIT) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        println!("froze\t{}", current_step.lock().unwrap());
                        process::exit(1);
                    }
                }
            }
        });
        Self { step, signs_of_life }
    }

    fn step(&self, step: &str) {
        *self.step.lock().unwrap() = step.to_owned();
        self.still_going();
    }

    fn still_going(&self) {
        // A full channel means the last sign was not read yet, which is just as good.
        let _ = self.signs_of_life.try_send(());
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
