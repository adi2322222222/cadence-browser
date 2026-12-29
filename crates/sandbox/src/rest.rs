//! When a page process gives back the memory that its pages don't need any more.
//!
//! The script engine collects garbage only once a page has made a lot of new garbage, and it sees
//! no more than its own part of it: the style and the place of each element are not in its count.
//! A page that rests makes no garbage at all, so what it left behind would stay for good.

use std::time::{Duration, Instant};

const MEGABYTE: u64 = 1 << 20;

/// How soon after some work the process looks at its memory. Looking takes some microseconds.
const LOOK_AFTER: Duration = Duration::from_secs(1);

/// Nobody wants a page to stop for a moment while they type, scroll or click.
const AFTER_INPUT: Duration = Duration::from_secs(2);

/// Cleaning may take 2 % of the time at most.
const COST: u32 = 50;

/// How a page process cleans up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cleaning {
    /// Only what nobody uses any more.
    Light,
    /// Also everything that can be made again when it is needed, and what is left moves together.
    Thorough,
}

/// Decides when a page process cleans up. The process has to tell it what happens.
#[derive(Debug)]
pub struct Rest {
    /// When to look at the memory again. `None` if nothing has happened since the last look.
    look: Option<Instant>,
    /// When the last cleaning was, and how long it took.
    cleaned: Instant,
    cost: Duration,
    /// How much memory the process had after it.
    left: u64,
    input: Option<Instant>,
    /// When a page was loaded or left, if there was no cleaning since.
    loaded: Option<Instant>,
    /// Since when nobody sees the pages.
    hidden: Option<Instant>,
}

/// Something worth cleaning up after.
struct Reason {
    cleaning: Cleaning,
    /// How much the process has to have grown.
    growth: u64,
    /// When it can be done.
    due: Instant,
}

impl Rest {
    pub fn new(now: Instant, memory: u64) -> Self {
        Self {
            look: None,
            cleaned: now,
            cost: Duration::ZERO,
            left: memory,
            input: None,
            loaded: None,
            hidden: None,
        }
    }

    /// The process did something.
    pub fn note_work(&mut self, now: Instant) {
        self.look.get_or_insert(now + LOOK_AFTER);
    }

    /// The person did something in a page.
    pub fn note_input(&mut self, now: Instant) {
        self.input = Some(now);
    }

    /// A page is complete, or gone.
    pub fn note_load(&mut self, now: Instant) {
        self.loaded = Some(now);
    }

    /// The pages of this process came into sight or went out of it.
    pub fn note_hidden(&mut self, now: Instant, hidden: bool) {
        self.hidden = hidden.then(|| self.hidden.unwrap_or(now));
    }

    /// When the process should look at its memory, even if nothing happens until then.
    pub fn next_look(&self) -> Option<Instant> {
        self.look
    }

    /// Whether it is time to look at the memory.
    pub fn is_due(&self, now: Instant) -> bool {
        self.look.is_some_and(|look| look <= now)
    }

    /// Looks at how much `memory` the process has now. If it should clean up, it has to say when it
    /// is done, with [`Self::note_cleaned`].
    pub fn look(&mut self, now: Instant, memory: u64) -> Option<Cleaning> {
        self.look = None;
        let grown = memory.saturating_sub(self.left);
        let reasons = self.reasons();
        let next = reasons.into_iter().flatten().filter(|reason| grown >= reason.growth);
        let next = next.min_by_key(|reason| reason.due)?;
        if next.due <= now {
            return Some(next.cleaning);
        }
        self.look = Some(next.due.max(now + LOOK_AFTER));
        None
    }

    fn reasons(&self) -> [Option<Reason>; 3] {
        let calm = self.input.map_or(self.cleaned, |input| input + AFTER_INPUT);
        let calm = calm.max(self.cleaned + self.cost * COST);
        let after = |start: Instant, seconds| calm.max(start + Duration::from_secs(seconds));
        [
            Some(Reason {
                cleaning: Cleaning::Light,
                growth: (self.left / 4).max(16 * MEGABYTE),
                due: after(self.cleaned, 5),
            }),
            self.loaded.map(|loaded| Reason {
                cleaning: Cleaning::Thorough,
                growth: 2 * MEGABYTE,
                due: after(loaded, 4),
            }),
            self.hidden.map(|hidden| Reason {
                cleaning: Cleaning::Thorough,
                growth: 2 * MEGABYTE,
                due: after(hidden, 5).max(self.cleaned + Duration::from_secs(30)),
            }),
        ]
    }

    /// The process cleaned up from `start` to `now`, and has this much `memory` left.
    pub fn note_cleaned(&mut self, start: Instant, now: Instant, memory: u64) {
        self.cost = now - start;
        self.cleaned = now;
        self.left = memory;
        self.loaded = None;
        self.look = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = MEGABYTE;

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Lets the process work until `end`, with this much memory, and returns when it cleans up.
    fn cleans(rest: &mut Rest, start: Instant, end: u64, memory: u64) -> Option<(u64, Cleaning)> {
        rest.note_work(start);
        (0..=end * 10).find_map(|tenth| {
            let now = start + Duration::from_millis(tenth * 100);
            let cleaning = rest.is_due(now).then(|| rest.look(now, memory)).flatten()?;
            Some((tenth / 10, cleaning))
        })
    }

    #[test]
    fn a_page_that_loaded_cleans_up_once() {
        let start = Instant::now();
        let mut rest = Rest::new(start, 10 * MB);
        rest.note_load(start);
        assert_eq!(cleans(&mut rest, start, 60, 40 * MB), Some((4, Cleaning::Thorough)));
        rest.note_cleaned(start + seconds(4), start + seconds(4), 30 * MB);
        assert_eq!(cleans(&mut rest, start + seconds(4), 60, 32 * MB), None);
        assert_eq!(rest.next_look(), None, "nothing happens in a page that rests");
    }

    #[test]
    fn only_a_page_that_grew_cleans_up() {
        let start = Instant::now();
        let mut rest = Rest::new(start, 100 * MB);
        rest.note_load(start);
        assert_eq!(cleans(&mut rest, start, 60, 101 * MB), None);
        let mut rest = Rest::new(start, 100 * MB);
        assert_eq!(cleans(&mut rest, start, 60, 120 * MB), None);
        assert_eq!(cleans(&mut rest, start, 60, 126 * MB), Some((5, Cleaning::Light)));
    }

    #[test]
    fn a_hidden_page_cleans_up_thoroughly() {
        let start = Instant::now();
        let mut rest = Rest::new(start, 100 * MB);
        rest.note_hidden(start + seconds(40), true);
        // It doesn't hide a second time.
        rest.note_hidden(start + seconds(43), true);
        let found = cleans(&mut rest, start + seconds(40), 60, 105 * MB);
        assert_eq!(found, Some((5, Cleaning::Thorough)));
        rest.note_hidden(start + seconds(50), false);
        assert_eq!(cleans(&mut rest, start + seconds(50), 60, 105 * MB), None);
    }

    #[test]
    fn nobody_waits_for_it() {
        let start = Instant::now();
        let mut rest = Rest::new(start, 10 * MB);
        rest.note_input(start + seconds(8));
        assert_eq!(cleans(&mut rest, start, 60, 50 * MB), Some((10, Cleaning::Light)));
        // What took 0.4 seconds has to wait for 20 seconds.
        let end = start + Duration::from_millis(10_400);
        rest.note_cleaned(start + seconds(10), end, 10 * MB);
        assert_eq!(cleans(&mut rest, end, 60, 50 * MB), Some((20, Cleaning::Light)));
    }
}
