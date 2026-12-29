//! The part in the page process.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use log::warn;
use servo_base::generic_channel::{GenericReceiver, GenericSender, ReceiveError};

use crate::{Answer, Connection, Frame, MOST_AT_ONCE, Order, RATE, lock};

/// How old an answer can get before we ask again.
const FRESH: Duration = Duration::from_millis(12);

static BROWSER: LazyLock<Mutex<Option<Connection>>> = LazyLock::new(Mutex::default);
static LINES: LazyLock<Mutex<Option<Browser>>> = LazyLock::new(Mutex::default);

#[derive(Clone)]
struct Browser {
    orders: GenericSender<Order>,
    reports: Arc<Mutex<HashMap<u32, Report>>>,
}

/// What we know about a line.
#[derive(Clone, Copy, Debug)]
struct Report {
    turn: u32,
    heard: u64,
    at: Instant,
    /// Whether an answer is on its way.
    is_asked: bool,
}

/// Has to run once, before the first line.
pub fn install(connection: Connection) {
    *lock(&BROWSER) = Some(connection);
}

/// The thread that listens starts with the first line. Most pages never have one.
fn browser() -> Option<Browser> {
    let mut lines = lock(&LINES);
    if let Some(connection) = lock(&BROWSER).take() {
        let reports = Arc::default();
        let browser = Browser { orders: connection.orders, reports: Arc::clone(&reports) };
        let listen = move || listen(&connection.answers, &reports);
        if let Err(error) = thread::Builder::new().name("Sound".into()).spawn(listen) {
            warn!("No sound, because no thread can start: {error}");
            return None;
        }
        *lines = Some(browser);
    }
    lines.clone()
}

fn listen(answers: &GenericReceiver<Answer>, reports: &Mutex<HashMap<u32, Report>>) {
    loop {
        match answers.recv() {
            Ok(Answer { line, turn, heard }) => {
                if let Some(report) = lock(reports).get_mut(&line) {
                    report.is_asked = false;
                    if report.turn == turn {
                        (report.heard, report.at) = (heard, Instant::now());
                    }
                }
            }
            Err(ReceiveError::DeserializationFailed(_)) => {}
            Err(_) => return,
        }
    }
}

/// The way of one player to the loudspeakers.
pub struct Line {
    number: u32,
    browser: Option<Browser>,
    turn: u32,
    sent: u64,
    is_playing: bool,
    /// The latest answer of `heard`, because time never goes back.
    latest: u64,
}

impl Line {
    /// `page` is Servo's name for the page, in two numbers.
    pub fn new(page: (u32, u32)) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let browser = browser();
        if let Some(browser) = &browser {
            let report = Report { turn: 0, heard: 0, at: Instant::now(), is_asked: false };
            lock(&browser.reports).insert(number, report);
            let _ = browser.orders.send(Order::Open { line: number, page });
        }
        Self { number, browser, turn: 0, sent: 0, is_playing: false, latest: 0 }
    }

    fn send(&self, order: Order) {
        if let Some(browser) = &self.browser {
            // It fails only when the browser is gone, and then this process ends, too.
            let _ = browser.orders.send(order);
        }
    }

    pub fn write(&mut self, frames: &[Frame]) {
        self.sent += frames.len() as u64;
        for frames in frames.chunks(MOST_AT_ONCE) {
            self.send(Order::Write { line: self.number, frames: frames.to_vec() });
        }
    }

    pub fn play(&mut self, play: bool) {
        if play != self.is_playing {
            // What was heard so far counts from now on.
            self.latest = self.heard();
            self.is_playing = play;
            self.send(Order::Play { line: self.number, play });
        }
    }

    /// Throws away what nobody has heard yet, and counts from zero again.
    pub fn clear(&mut self) {
        self.turn = self.turn.wrapping_add(1);
        (self.sent, self.latest) = (0, 0);
        if let Some(browser) = &self.browser
            && let Some(report) = lock(&browser.reports).get_mut(&self.number)
        {
            *report = Report { turn: self.turn, heard: 0, at: Instant::now(), ..*report };
        }
        self.send(Order::Clear { line: self.number, turn: self.turn });
    }

    /// How many frames people have heard since the last `clear`.
    pub fn heard(&mut self) -> u64 {
        let Some(browser) = &self.browser else { return self.latest };
        let report = {
            let mut reports = lock(&browser.reports);
            let Some(report) = reports.get_mut(&self.number) else { return self.latest };
            let before = *report;
            if !report.is_asked && report.at.elapsed() > FRESH {
                report.is_asked = true;
                drop(reports);
                self.send(Order::Ask { line: self.number });
            }
            before
        };
        let mut heard = report.heard;
        if self.is_playing && heard > 0 {
            // It went on since then. Not for long without an answer, because something may be wrong.
            let since = report.at.elapsed().min(Duration::from_millis(60));
            heard += (since.as_secs_f64() * f64::from(RATE)) as u64;
        }
        self.latest = heard.min(self.sent).max(self.latest);
        self.latest
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.send(Order::Close { line: self.number });
        if let Some(browser) = &self.browser {
            lock(&browser.reports).remove(&self.number);
        }
    }
}
