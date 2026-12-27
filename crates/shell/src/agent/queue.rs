//! Which of many pages is read next.
//!
//! Several are read at the same time, but a website never gets more than two questions at once, gets
//! a rest if it asks for one, and says in its `robots.txt` what programs may read.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hedgewren_core::{Url, site};
use hedgewren_reader::Robots;

/// How many pages of one website are read at the same time.
const MOST_PER_SITE: usize = 2;
/// How often to look around while there is nothing to do.
const TICK: Duration = Duration::from_millis(100);

/// The pages of one call.
pub struct Queue<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    /// When the agent gets its answer, whatever is there.
    end: Instant,
    /// How many pages may be open in the engine at the same time.
    most_open: usize,
}

struct State<T> {
    waiting: Vec<Job>,
    websites: HashMap<String, Website>,
    robots: HashMap<String, Option<Robots>>,
    /// What came of each page, in the order of the addresses.
    results: Vec<Option<T>>,
    open: usize,
    is_stopped: bool,
}

/// A page to read.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// Its place in the call.
    pub index: usize,
    pub url: Url,
    /// Whether nobody knows yet what the website allows. Whoever has this job finds out.
    pub asks_robots: bool,
    /// Whether the website asked for a rest before.
    pub is_second: bool,
}

#[derive(Debug)]
struct Website {
    reading: usize,
    most: usize,
    /// When it may be asked again.
    ready: Instant,
}

/// What there is to do right now.
#[derive(Debug, PartialEq)]
enum Pick {
    Job(Job),
    /// Every website is busy, or rests until this moment.
    Wait(Option<Instant>),
    /// There are no more pages.
    Done,
}

impl<T> Queue<T> {
    pub fn new(pages: Vec<(usize, Url)>, count: usize, end: Instant, most_open: usize) -> Self {
        let job = |(index, url)| Job { index, url, asks_robots: false, is_second: false };
        let state = State {
            waiting: pages.into_iter().map(job).collect(),
            websites: HashMap::new(),
            robots: HashMap::new(),
            results: (0..count).map(|_| None).collect(),
            open: 0,
            is_stopped: false,
        };
        Self { state: Mutex::new(state), changed: Condvar::new(), end, most_open }
    }

    /// Adds a page that nobody knew before.
    pub fn add(&self, url: Url) {
        let mut state = self.lock();
        let index = state.results.len();
        state.results.push(None);
        state.waiting.push(Job { index, url, asks_robots: false, is_second: false });
        self.changed.notify_all();
    }

    /// The next page to read. This waits until a website is ready for it, and returns nothing if there
    /// are no more pages or no more time.
    pub fn next(&self) -> Option<Job> {
        let mut state = self.lock();
        loop {
            let now = Instant::now();
            if state.is_stopped || now >= self.end {
                return None;
            }
            let ready = match state.pick(now) {
                Pick::Job(job) => return Some(job),
                Pick::Done => return None,
                Pick::Wait(ready) => ready,
            };
            if ready.is_some_and(|ready| ready >= self.end) && !state.is_busy() {
                // Nothing will come of waiting.
                return None;
            }
            let rest = ready.map_or(TICK, |ready| ready.saturating_duration_since(now).min(TICK));
            state = self.wait(state, rest);
        }
    }

    /// Notes what the website of this page allows.
    pub fn learn(&self, url: &Url, robots: Robots) {
        let mut state = self.lock();
        if let Some(delay) = robots.delay {
            let website = state.website(url, Instant::now());
            website.most = 1;
            website.ready = website.ready.max(Instant::now() + delay);
        }
        state.robots.insert(origin(url), Some(robots));
        self.changed.notify_all();
    }

    /// Whether the website lets programs read this.
    pub fn allows(&self, url: &Url) -> bool {
        let state = self.lock();
        let robots = state.robots.get(&origin(url)).and_then(Option::as_ref);
        robots.is_none_or(|robots| robots.allows(url))
    }

    /// Notes what came of a page.
    pub fn finish(&self, job: &Job, result: T) {
        let mut state = self.lock();
        state.leave(&job.url);
        state.results[job.index] = Some(result);
        self.changed.notify_all();
    }

    /// Notes what came of all pages of this website that nobody has read yet, because there is no time
    /// for them.
    pub fn give_up(&self, url: &Url, result: impl Fn() -> T) {
        let mut guard = self.lock();
        let state = &mut *guard;
        if state.website(url, Instant::now()).ready < self.end {
            return;
        }
        state.waiting.retain(|job| {
            let is_other = name(&job.url) != name(url);
            if !is_other {
                state.results[job.index] = Some(result());
            }
            is_other
        });
        self.changed.notify_all();
    }

    /// Puts a page back, because its website wants a rest. Returns whether there is time for that.
    pub fn postpone(&self, job: &Job, rest: Duration) -> bool {
        let mut state = self.lock();
        let ready = Instant::now() + rest;
        let website = state.website(&job.url, ready);
        website.most = 1;
        website.ready = website.ready.max(ready);
        if job.is_second || ready >= self.end {
            return false;
        }
        state.leave(&job.url);
        state.waiting.insert(0, Job { is_second: true, asks_robots: false, ..job.clone() });
        self.changed.notify_all();
        true
    }

    /// Waits until there is room for one more open page. The room is taken until the return value
    /// goes. There is none if the time is over.
    pub fn open(&self) -> Option<Open<'_, T>> {
        let mut state = self.lock();
        while state.open >= self.most_open {
            if state.is_stopped || Instant::now() >= self.end {
                return None;
            }
            state = self.wait(state, TICK);
        }
        state.open += 1;
        Some(Open(self))
    }

    /// Nobody needs the rest.
    pub fn stop(&self) {
        self.lock().is_stopped = true;
        self.changed.notify_all();
    }

    /// Whether what is still on its way comes too late.
    pub fn is_over(&self) -> bool {
        self.lock().is_stopped || Instant::now() >= self.end
    }

    /// Waits until more than `known` pages are done, but not longer than `most`. Returns how many are.
    pub fn done_after(&self, known: usize, most: Duration) -> usize {
        let state = self.lock();
        let changed = |state: &mut State<T>| state.done() <= known && !state.is_stopped;
        let waited = self.changed.wait_timeout_while(state, most, changed);
        waited.unwrap_or_else(PoisonError::into_inner).0.done()
    }

    pub fn into_results(self) -> Vec<Option<T>> {
        self.state.into_inner().unwrap_or_else(PoisonError::into_inner).results
    }

    fn wait<'a>(
        &self,
        state: MutexGuard<'a, State<T>>,
        most: Duration,
    ) -> MutexGuard<'a, State<T>> {
        let waited = self.changed.wait_timeout(state, most);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The room of an open page.
pub struct Open<'a, T>(&'a Queue<T>);

impl<T> Drop for Open<'_, T> {
    fn drop(&mut self) {
        self.0.lock().open -= 1;
        self.0.changed.notify_all();
    }
}

impl<T> State<T> {
    /// The first page whose website is ready.
    fn pick(&mut self, now: Instant) -> Pick {
        if self.waiting.is_empty() {
            return Pick::Done;
        }
        let mut next: Option<Instant> = None;
        for place in 0..self.waiting.len() {
            let url = self.waiting[place].url.clone();
            // Someone is finding out what the website allows.
            if matches!(self.robots.get(&origin(&url)), Some(None)) {
                continue;
            }
            let website = self.website(&url, now);
            if website.reading >= website.most {
                continue;
            }
            if website.ready > now {
                next = Some(next.map_or(website.ready, |next| next.min(website.ready)));
                continue;
            }
            website.reading += 1;
            let mut job = self.waiting.remove(place);
            let delay = match self.robots.get(&origin(&url)) {
                Some(robots) => robots.as_ref().and_then(|robots| robots.delay),
                None => {
                    self.robots.insert(origin(&url), None);
                    job.asks_robots = true;
                    None
                }
            };
            if let Some(delay) = delay {
                self.website(&url, now).ready = now + delay;
            }
            return Pick::Job(job);
        }
        Pick::Wait(next)
    }

    fn website(&mut self, url: &Url, now: Instant) -> &mut Website {
        let new = || Website { reading: 0, most: MOST_PER_SITE, ready: now };
        self.websites.entry(name(url).to_owned()).or_insert_with(new)
    }

    fn leave(&mut self, url: &Url) {
        let website = self.website(url, Instant::now());
        website.reading = website.reading.saturating_sub(1);
        // Whoever was to find it out may have failed.
        if let Some(None) = self.robots.get(&origin(url)) {
            self.robots.remove(&origin(url));
        }
    }

    fn is_busy(&self) -> bool {
        self.websites.values().any(|website| website.reading > 0)
    }

    fn done(&self) -> usize {
        self.results.iter().flatten().count()
    }
}

/// The website of an address.
fn name(url: &Url) -> &str {
    site(url).unwrap_or_default()
}

/// Each of these has a `robots.txt` of its own.
fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn queue(addresses: &[&str], seconds: u32) -> Queue<u32> {
        let pages = addresses.iter().map(|address| Url::parse(address).unwrap()).enumerate();
        Queue::new(pages.collect(), addresses.len(), Instant::now() + SECOND * seconds, 2)
    }

    fn index(pick: Pick) -> usize {
        match pick {
            Pick::Job(job) => job.index,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_website_gets_two_questions_at_once() {
        let queue = queue(
            &[
                "https://a.example/1",
                "https://www.a.example/2",
                "https://a.example/3",
                "https://b.example/",
            ],
            60,
        );
        // The first one asks what the website allows, and the others of the same address wait for it.
        let first = queue.next().unwrap();
        assert!(first.asks_robots);
        let second = queue.next().unwrap();
        assert_eq!((second.index, second.asks_robots), (1, true));
        let other = queue.next().unwrap();
        assert_eq!(other.index, 3);
        queue.learn(&first.url, Robots::default());
        let now = Instant::now();
        assert_eq!(queue.lock().pick(now), Pick::Wait(None));
        queue.finish(&first, 1);
        assert_eq!(index(queue.lock().pick(now)), 2);
        assert_eq!(queue.lock().pick(now), Pick::Done);
        assert_eq!(queue.done_after(0, SECOND), 1);
        assert_eq!(queue.into_results(), [Some(1), None, None, None]);
    }

    #[test]
    fn websites_say_what_programs_may_read() {
        let queue =
            queue(&["https://a.example/1", "https://a.example/private", "https://a.example/3"], 60);
        let first = queue.next().unwrap();
        queue.learn(&first.url, Robots::read("User-agent: *\nDisallow: /private\nCrawl-delay: 5"));
        assert!(queue.allows(&first.url));
        queue.finish(&first, 1);
        let now = Instant::now();
        let Pick::Wait(Some(ready)) = queue.lock().pick(now) else { panic!("it has to wait") };
        assert!(ready > now + SECOND * 4 && ready <= now + SECOND * 5);
        let Pick::Job(second) = queue.lock().pick(ready) else { panic!("it is ready") };
        assert!(!second.asks_robots && !queue.allows(&second.url));
        // One at a time, and the next one waits again.
        assert_eq!(queue.lock().pick(ready), Pick::Wait(None));
        queue.finish(&second, 2);
        assert_eq!(queue.lock().pick(ready), Pick::Wait(Some(ready + SECOND * 5)));
        assert_eq!(index(queue.lock().pick(ready + SECOND * 5)), 2);
    }

    #[test]
    fn a_website_gets_the_rest_that_it_asks_for() {
        let addresses = ["https://a.example/1", "https://a.example/2", "https://a.example/3"];
        let queue = queue(&addresses, 10);
        let first = queue.next().unwrap();
        queue.learn(&first.url, Robots::default());
        assert!(queue.postpone(&first, SECOND * 3));
        let now = Instant::now();
        assert!(
            matches!(queue.lock().pick(now), Pick::Wait(Some(ready)) if ready > now + SECOND * 2)
        );
        let Pick::Job(again) = queue.lock().pick(now + SECOND * 4) else { panic!("it is ready") };
        assert_eq!((again.index, again.is_second), (0, true));
        assert_eq!(queue.lock().pick(now + SECOND * 4), Pick::Wait(None));
        assert!(!queue.postpone(&again, SECOND), "nobody tries for ever");
        queue.finish(&again, 1);
        // There is no time left for a longer rest.
        let Pick::Job(second) = queue.lock().pick(now + SECOND * 8) else { panic!("it is ready") };
        queue.give_up(&second.url, || 9);
        assert!(!queue.postpone(&second, SECOND * 60));
        queue.finish(&second, 2);
        queue.give_up(&second.url, || 3);
        assert_eq!(queue.next(), None);
        assert_eq!(queue.into_results(), [Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn only_a_few_pages_are_open() {
        let queue = queue(&["https://a.example/1"], 60);
        let (one, two) = (queue.open(), queue.open());
        assert!(one.is_some() && two.is_some());
        std::thread::scope(|scope| {
            let third = scope.spawn(|| queue.open().is_some());
            std::thread::sleep(TICK);
            assert!(!third.is_finished());
            drop(one);
            assert!(third.join().unwrap());
        });
        queue.stop();
        assert!(queue.is_over() && queue.next().is_none());
    }
}
