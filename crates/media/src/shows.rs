//! Plays the small films with a clock, as a page does.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::mse::{Container, Refused, Source};
use crate::player::{Line, News, Player, Stage};
use crate::resample::{Frame, RATE};
use crate::slip::Slip;
use crate::store::tests::Website;
use crate::track::{Broken, Micros, SECOND};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/files/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// A loudspeaker that nobody hears.
#[derive(Default)]
struct Speaker {
    waiting: Vec<Frame>,
    heard: Vec<Frame>,
    count: u64,
    since: Option<Instant>,
}

impl Speaker {
    fn go_on(&mut self) {
        let Some(since) = &mut self.since else { return };
        let due = (since.elapsed().as_secs_f64() * f64::from(RATE)) as usize;
        *since = Instant::now();
        let count = due.min(self.waiting.len());
        self.heard.extend(self.waiting.drain(..count));
        self.count += count as u64;
    }
}

struct Out(Arc<Mutex<Speaker>>);

impl Line for Out {
    fn write(&mut self, frames: &[Frame]) {
        self.0.lock().unwrap().waiting.extend(frames);
    }

    fn play(&mut self, play: bool) {
        let mut speaker = self.0.lock().unwrap();
        speaker.go_on();
        speaker.since = play.then(Instant::now);
    }

    fn clear(&mut self) {
        let mut speaker = self.0.lock().unwrap();
        speaker.waiting.clear();
        speaker.count = 0;
    }

    fn heard(&mut self) -> u64 {
        let mut speaker = self.0.lock().unwrap();
        speaker.go_on();
        speaker.count
    }
}

enum Seen {
    News(News),
    /// The brightest colour of a picture, blue 0, green 1, red 2.
    Picture(usize),
}

struct Room {
    seen: Mutex<Sender<Seen>>,
    speaker: Arc<Mutex<Speaker>>,
}

impl Stage for Room {
    fn show(&self, points: Vec<u8>, width: u32, height: u32) {
        let middle = &points[((height / 2 * width + width / 2) * 4) as usize..][..3];
        let brightest = middle.iter().enumerate().max_by_key(|(_, value)| **value).unwrap().0;
        let _ = self.seen.lock().unwrap().send(Seen::Picture(brightest));
    }

    fn tell(&self, news: News) {
        let _ = self.seen.lock().unwrap().send(Seen::News(news));
    }

    fn line(&self) -> Box<dyn Line> {
        Box::new(Out(self.speaker.clone()))
    }
}

struct Cinema {
    player: Player,
    seen: Receiver<Seen>,
    speaker: Arc<Mutex<Speaker>>,
    pictures: Vec<(Micros, usize)>,
    at: Micros,
}

impl Cinema {
    fn new(name: &str) -> Self {
        Self::with(|stage| {
            Player::new(stage, Some(Website::store(file(name), true).0), Slip::default())
        })
    }

    fn with(player: impl FnOnce(Box<dyn Stage>) -> Player) -> Self {
        let (sender, seen) = channel();
        let speaker = Arc::new(Mutex::new(Speaker::default()));
        let player = player(Box::new(Room { seen: Mutex::new(sender), speaker: speaker.clone() }));
        Self { player, seen, speaker, pictures: Vec::new(), at: 0 }
    }

    /// Watches until some news come.
    fn until(&mut self, what: &str, wanted: impl Fn(&News) -> bool) -> News {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.seen.recv_timeout(left).unwrap_or_else(|_| panic!("never came: {what}")) {
                Seen::Picture(colour) => self.pictures.push((self.player.now(), colour)),
                Seen::News(News::Broken(why)) => panic!("{what}: {why}"),
                Seen::News(news) => {
                    if let News::At(at) = news {
                        self.at = at;
                    }
                    if wanted(&news) {
                        return news;
                    }
                }
            }
        }
    }

    fn ready(&mut self) {
        self.until("ready", |news| matches!(news, News::Ready));
    }

    fn end(&mut self) {
        self.until("the end", |news| matches!(news, News::Ended));
    }

    fn check_colours(&self, name: &str) {
        for (at, colour) in &self.pictures {
            let near = |time: Micros| (time / SECOND).clamp(0, 2);
            let wanted = near(at - 60_000)..=near(at + 60_000);
            assert!(wanted.contains(&(2 - *colour as i64)), "{name}: colour {colour} at {at}");
        }
    }
}

#[test]
fn a_film_plays_in_time() {
    for name in ["start.mp4", "vp9.webm", "pieces.mp4"] {
        let mut cinema = Cinema::new(name);
        cinema.ready();
        assert_eq!(cinema.pictures.len(), 1, "the first picture shows before anyone presses play");
        assert!(cinema.player.is_paused());
        let start = Instant::now();
        cinema.player.play(true);
        cinema.end();
        let took = start.elapsed().as_secs_f64();
        assert!((2.8..3.6).contains(&took), "{name} took {took} s");
        assert!(cinema.pictures.len() > 55, "{name}: {} pictures", cinema.pictures.len());
        cinema.check_colours(name);
        assert!((cinema.at - 3 * SECOND).abs() < 80_000, "{name} ended at {}", cinema.at);
        let heard = cinema.speaker.lock().unwrap().heard.len();
        assert!(heard.abs_diff(3 * RATE as usize) < 5_000, "{name}: heard {heard}");
    }
}

#[test]
fn stops_goes_on_and_jumps() {
    let mut cinema = Cinema::new("start.mp4");
    cinema.ready();
    cinema.player.play(true);
    cinema.until("half a second", |news| matches!(news, News::At(500_000..)));
    cinema.player.play(false);
    std::thread::sleep(Duration::from_millis(100));
    let at = cinema.player.now();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(cinema.player.now(), at);
    cinema.player.jump(2_200_000);
    cinema.until("the jump", |news| matches!(news, News::Jumped(2_200_000)));
    assert_eq!(cinema.pictures.last(), Some(&(2_200_000, 0)));
    cinema.player.play(true);
    cinema.end();
    // Again from the start, twice as fast.
    cinema.pictures.clear();
    cinema.player.set_speed(2.0);
    cinema.player.jump(0);
    let start = Instant::now();
    cinema.end();
    let took = start.elapsed().as_secs_f64();
    assert!((1.4..2.0).contains(&took), "took {took} s");
    cinema.check_colours("twice as fast");
}

#[test]
fn silent_films_and_sound_alone_play_too() {
    let mut cinema = Cinema::new("start.mp4");
    cinema.player.set_loudness(0.0);
    cinema.ready();
    cinema.player.play(true);
    cinema.until("a second", |news| matches!(news, News::At(1_000_000..)));
    assert!(cinema.speaker.lock().unwrap().heard.is_empty());
    // And now with sound.
    cinema.player.set_loudness(0.5);
    cinema.end();
    cinema.check_colours("silent");
    let speaker = cinema.speaker.lock().unwrap();
    assert!(speaker.heard.len().abs_diff(2 * RATE as usize) < 15_000, "{}", speaker.heard.len());
    let loudest = speaker.heard.iter().map(|frame| frame[0].abs()).fold(0.0, f32::max);
    assert!((0.1..0.5).contains(&loudest), "{loudest}");
    drop(speaker);

    let mut cinema = Cinema::new("sound.mp3");
    cinema.ready();
    cinema.player.play(true);
    cinema.end();
    assert!(cinema.pictures.is_empty());
    assert!((cinema.at - 3 * SECOND).abs() < 100_000, "{}", cinema.at);
}

#[test]
fn says_when_it_cannot_play() {
    for data in [vec![], b"<html>not a film</html>".to_vec(), file("start.mp4")[..200].to_vec()] {
        let (sender, seen) = channel();
        let stage = Room { seen: Mutex::new(sender), speaker: Arc::default() };
        let _player =
            Player::new(Box::new(stage), Some(Website::store(data, true).0), Slip::default());
        let news = seen.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(news, Seen::News(News::Broken(_))));
    }
}

fn cut(data: &[u8], sizes: &[usize]) -> Vec<Vec<u8>> {
    let mut rest = data;
    let mut parts = Vec::new();
    let mut sizes = sizes.iter().cycle();
    while !rest.is_empty() {
        let (part, next) = rest.split_at((*sizes.next().unwrap()).min(rest.len()));
        parts.push(part.to_vec());
        rest = next;
    }
    parts
}

#[test]
fn a_website_can_build_a_film_from_pieces() {
    for (name, kind) in [("pieces.mp4", Container::Mp4), ("vp9.webm", Container::WebM)] {
        let source = Arc::new(Source::default());
        let mut cinema = Cinema::with(|stage| {
            Player::new(stage, None, Slip { source: Some(source.clone()), ..Slip::default() })
        });
        let buffer = source.add(kind);
        let parts = cut(&file(name), &[1, 700, 13, 2_000]);
        let half = parts.len() / 2;
        for part in &parts[..half] {
            source.make_room(buffer, part.len(), 0).unwrap();
            source.append(buffer, part).unwrap();
        }
        cinema.ready();
        let here = source.buffered();
        assert_eq!(here.len(), 1, "{name}: {here:?}");
        assert!(
            here[0].start < 50_000 && (500_000..2_900_000).contains(&here[0].end),
            "{name}: {here:?}"
        );
        cinema.player.play(true);
        cinema.until("a stop", |news| matches!(news, News::Stalled));
        assert!(
            (cinema.player.now() - here[0].end).abs() < 200_000,
            "{name}: {} {here:?}",
            cinema.player.now()
        );
        for part in &parts[half..] {
            source.append(buffer, part).unwrap();
        }
        cinema.ready();
        source.set_ended(true);
        cinema.end();
        cinema.check_colours(name);
        assert!(cinema.pictures.len() > 50, "{name}: {}", cinema.pictures.len());

        // Take the middle out, and wait there until it is back.
        source.set_ended(false);
        source.remove(buffer, 1_200_000..1_500_000);
        let here = source.buffered();
        assert_eq!(here.len(), 2, "{name}: {here:?}");
        cinema.player.jump(1_400_000);
        cinema.pictures.clear();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(cinema.player.now(), 1_400_000);
        source.reset(buffer);
        for part in &parts {
            source.append(buffer, part).unwrap();
        }
        assert_eq!(source.buffered().len(), 1, "{name}: {:?}", source.buffered());
        source.set_ended(true);
        cinema.until("the jump", |news| matches!(news, News::Jumped(1_400_000)));
        // The film goes on right away, so the clock may be a little further by now.
        let (at, colour) = *cinema.pictures.last().unwrap();
        assert!((1_400_000..1_450_000).contains(&at) && colour == 1, "{name}: {at} {colour}");
        cinema.end();
    }
}

/// Players often fetch the head of one quality and then take another one.
#[test]
fn the_quality_can_change_before_the_first_picture() {
    let source = Arc::new(Source::default());
    let mut cinema = Cinema::with(|stage| {
        Player::new(stage, None, Slip { source: Some(source.clone()), ..Slip::default() })
    });
    let buffer = source.add(Container::WebM);
    let first = file("vp9.webm");
    let cluster = first.windows(4).position(|mark| mark == [0x1f, 0x43, 0xb6, 0x75]).unwrap();
    source.append(buffer, &first[..cluster]).unwrap();
    cinema.until("the head", |news| matches!(news, News::Head(_)));
    source.reset(buffer);
    source.append(buffer, &file("av1.webm")).unwrap();
    source.set_ended(true);
    cinema.ready();
    cinema.player.play(true);
    cinema.end();
    cinema.check_colours("av1.webm");
    assert!(cinema.pictures.len() > 50, "{}", cinema.pictures.len());
}

#[test]
fn pieces_end_where_they_end() {
    let data = file("only-pictures.mp4");
    let source = Arc::new(Source::default());
    let buffer = source.add(Container::Mp4);
    let mut at = 0;
    while at < data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let name = String::from_utf8_lossy(&data[at + 4..at + 8]);
        source.append(buffer, &data[at..at + 7]).unwrap();
        assert!(!source.with(buffer, |buffer| buffer.is_between()).unwrap(), "{name}");
        source.append(buffer, &data[at + 7..at + size]).unwrap();
        // The data belongs to what comes before it.
        assert!(source.with(buffer, |buffer| buffer.is_between()).unwrap(), "{name}");
        at += size;
    }
    let source = Arc::new(Source::default());
    let buffer = source.add(Container::Mp4);
    source.append(buffer, &data[..1000]).unwrap();
    for part in [&data[1000..2631], &data[2631..], &data[..2631]] {
        source.append(buffer, part).unwrap();
        assert!(source.with(buffer, |buffer| buffer.is_between()).unwrap());
    }
}

#[test]
fn pieces_can_be_moved() {
    let source = Arc::new(Source::default());
    let buffer = source.add(Container::WebM);
    let data = file("vp9.webm");
    source.append(buffer, &data).unwrap();
    source.with(buffer, |buffer| buffer.offset = 3 * SECOND);
    source.append(buffer, &data).unwrap();
    let here = source.buffered();
    assert!(here.len() == 1 && (here[0].end - 6 * SECOND).abs() < 80_000, "{here:?}");
    // In sequence, everything follows what came before.
    let source = Arc::new(Source::default());
    let buffer = source.add(Container::WebM);
    source.with(buffer, |buffer| buffer.sequence = true);
    for _ in 0..3 {
        source.append(buffer, &data).unwrap();
    }
    let here = source.buffered();
    assert!(here.len() == 1 && (here[0].end - 9 * SECOND).abs() < 200_000, "{here:?}");
}

#[test]
fn a_full_buffer_says_so() {
    let source = Arc::new(Source::default());
    let buffer = source.add(Container::WebM);
    source.append(buffer, &file("vp9.webm")).unwrap();
    assert_eq!(source.make_room(buffer, 1 << 20, 0), Ok(()));
    assert_eq!(source.make_room(buffer, 100 << 20, 0), Err(Refused::Full));
    // Far behind what people see, everything may go.
    assert_eq!(source.make_room(buffer, 80 << 20, 60 * SECOND), Ok(()));
    assert!(source.buffered().is_empty());
    assert_eq!(
        source.append(buffer, b"\x00\x00nonsense"),
        Err(Refused::Broken(Broken::File("not a WebM file")))
    );
}

#[test]
fn sound_plays_again_after_its_end() {
    let mut cinema = Cinema::new("sound.ogg");
    cinema.ready();
    cinema.player.play(true);
    cinema.end();
    cinema.player.play(false);
    cinema.player.set_speed(2.0);
    cinema.player.jump(SECOND);
    cinema.until("the jump", |news| matches!(news, News::Jumped(SECOND)));
    cinema.player.play(true);
    let start = Instant::now();
    cinema.end();
    let took = start.elapsed().as_secs_f64();
    assert!((0.8..1.6).contains(&took), "took {took} s");
}

#[test]
fn a_silent_film_stays_where_it_jumped() {
    // Several at once, so that the threads of a player come in any order.
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                let mut cinema = Cinema::new("start.mp4");
                cinema.player.set_loudness(0.0);
                cinema.ready();
                for turn in 0..40 {
                    let to = 100_000 + turn % 7 * 400_000;
                    cinema.player.jump(to);
                    cinema.until("the jump", |news| matches!(news, News::Jumped(_)));
                    std::thread::sleep(Duration::from_millis(2));
                    assert_eq!(cinema.player.now(), to);
                }
            });
        }
    });
}
