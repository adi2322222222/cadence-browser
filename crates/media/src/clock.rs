//! Which moment of a film it is.

use std::time::Instant;

use crate::track::{Micros, SECOND};

/// Runs by itself, and is put right by the sound that people hear.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    at: Micros,
    since: Option<Instant>,
    speed: f64,
    /// It never runs past this. With sound, that is where the sound ends that is ready.
    most: Micros,
}

impl Clock {
    pub fn new() -> Self {
        Self { at: 0, since: None, speed: 1.0, most: Micros::MAX }
    }

    pub fn now(&self) -> Micros {
        let gone = self
            .since
            .map_or(0.0, |since| since.elapsed().as_secs_f64() * self.speed * SECOND as f64);
        self.at.saturating_add(gone as Micros).min(self.most.max(self.at))
    }

    pub fn is_running(&self) -> bool {
        self.since.is_some()
    }

    pub fn run(&mut self, run: bool) {
        self.at = self.now();
        self.since = run.then(Instant::now);
    }

    pub fn set(&mut self, at: Micros) {
        self.at = at;
        self.since = self.since.map(|_| Instant::now());
        self.most = Micros::MAX;
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.at = self.now();
        self.since = self.since.map(|_| Instant::now());
        self.speed = speed;
    }

    /// `at` is what people hear right now, and sound is ready up to `most`.
    pub fn hear(&mut self, at: Micros, most: Micros) {
        let now = self.now();
        let wrong = at - now;
        self.most = most;
        // Small steps, so that pictures don't jump.
        let step = if wrong.abs() > SECOND / 12 { wrong } else { wrong / 8 };
        self.at = now + step;
        self.since = self.since.map(|_| Instant::now());
    }

    pub fn is_free(&self) -> bool {
        self.most == Micros::MAX
    }

    /// Nobody listens any more, so it runs by itself.
    pub fn free(&mut self) {
        self.at = self.now();
        self.since = self.since.map(|_| Instant::now());
        self.most = Micros::MAX;
    }
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    #[test]
    fn follows_what_people_hear() {
        let mut clock = Clock::new();
        clock.set(SECOND);
        sleep(Duration::from_millis(5));
        assert_eq!(clock.now(), SECOND);
        clock.run(true);
        clock.set_speed(2.0);
        sleep(Duration::from_millis(50));
        let now = clock.now();
        assert!(now >= SECOND + 100_000, "{now}");
        // The sound is far behind.
        clock.hear(SECOND, SECOND + 20_000);
        sleep(Duration::from_millis(50));
        assert_eq!(clock.now(), SECOND + 20_000);
        clock.free();
        clock.run(false);
        assert_eq!(clock.now(), SECOND + 20_000);
    }
}
