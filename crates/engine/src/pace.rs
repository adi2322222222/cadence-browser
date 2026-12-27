//! How often a moving page draws itself.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_sandbox::PreciseTimer;
use servo::RefreshDriver;

/// Sixty times a second, as most screens do. Servo's own clock ticks twice as often, which is work
/// that nobody sees. It is the same on every computer, because the speed of the screen would help
/// websites to recognise the person.
const PICTURE_TIME: Duration = Duration::from_nanos(1_000_000_000 / 60);

type Start = Box<dyn Fn() + Send + 'static>;

/// Tells Servo when the time for the next picture has come. It sleeps while nothing moves.
pub(crate) struct Pace(Sender<Start>);

impl Pace {
    pub fn new() -> Rc<Self> {
        let (sender, waiting) = channel();
        // The thread ends when the pace is gone.
        thread::spawn(move || keep_time(&waiting));
        Rc::new(Self(sender))
    }
}

impl RefreshDriver for Pace {
    fn observe_next_frame(&self, start: Start) {
        // This fails only if the thread has ended, and it ends after this.
        let _ = self.0.send(start);
    }
}

fn keep_time(waiting: &Receiver<Start>) {
    let timer = PreciseTimer::new();
    let mut due = Instant::now();
    while let Ok(first) = waiting.recv() {
        let now = Instant::now();
        timer.sleep(due.saturating_duration_since(now));
        // A picture that took too long doesn't make the next ones hurry.
        due = due.max(now) + PICTURE_TIME;
        // Whoever asks again while these start has to wait for the next picture.
        let others: Vec<_> = waiting.try_iter().collect();
        first();
        others.iter().for_each(|start| start());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_their_distance() {
        const PICTURES: u32 = 30;
        let pace = Pace::new();
        let (sender, started) = channel();
        let begin = Instant::now();
        for _ in 0..=PICTURES {
            // Everyone who waits for the same picture hears about it.
            for _ in 0..2 {
                let sender = sender.clone();
                pace.observe_next_frame(Box::new(move || sender.send(()).unwrap()));
            }
            started.recv_timeout(Duration::from_secs(10)).unwrap();
            started.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        assert!(begin.elapsed() >= PICTURE_TIME * PICTURES);
    }
}
