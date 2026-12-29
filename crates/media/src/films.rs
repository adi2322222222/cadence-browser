//! Plays the small films and sounds in `tests/files` through everything but the clock.

use std::sync::Arc;

use crate::feed::{Next, Opened, open};
use crate::picture::Picture;
use crate::resample::Frame;
use crate::sound::Sound;
use crate::store::Store;
use crate::store::tests::Website;
use crate::track::{Broken, Kind, Micros, SECOND};
use crate::video::Video;

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/files/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn store(name: &str, seekable: bool) -> Arc<Store> {
    Website::store(file(name), seekable).0
}

struct Player {
    opened: Opened,
    video: Option<Video>,
    sound: Option<Sound>,
}

impl Player {
    fn new(name: &str, seekable: bool) -> Self {
        let opened = open(&store(name, seekable)).unwrap();
        let video = opened.head.first(Kind::Picture).map(|track| Video::new(track).unwrap());
        let sound = opened.head.first(Kind::Sound).map(|track| Sound::new(track).unwrap());
        Self { opened, video, sound }
    }

    /// Everything from `from` on.
    fn rest(&mut self, from: Micros) -> (Vec<Picture>, Vec<Frame>) {
        let mut pictures = Vec::new();
        let mut frames = Vec::new();
        if let Some(sound) = &mut self.sound {
            sound.reset(from);
        }
        if let Some(video) = &mut self.video {
            video.reset().unwrap();
        }
        let mut ends = [self.video.is_none(), self.sound.is_none()];
        while ends != [true, true] {
            for kind in [Kind::Picture, Kind::Sound] {
                if ends[kind as usize] {
                    continue;
                }
                match (self.opened.feed.next(kind).unwrap(), kind) {
                    (Next::Packet(packet), Kind::Picture) => {
                        let video = self.video.as_mut().unwrap();
                        video.unpack(&packet).unwrap();
                        pictures.extend(std::iter::from_fn(|| video.next()));
                    }
                    (Next::Packet(packet), Kind::Sound) => {
                        let ready = self.sound.as_mut().unwrap().unpack(&packet).unwrap();
                        if frames.is_empty() && !ready.frames.is_empty() {
                            assert!(
                                (ready.at - from.max(0)).abs() < 60_000,
                                "starts at {} and not at {from}",
                                ready.at
                            );
                        }
                        frames.extend(ready.frames);
                    }
                    (Next::End, _) => ends[kind as usize] = true,
                    (Next::Later, _) => {}
                }
            }
        }
        if let Some(video) = &mut self.video {
            video.finish();
            pictures.extend(std::iter::from_fn(|| video.next()));
        }
        pictures.retain(|picture| picture.at + picture.length > from);
        (pictures, frames)
    }
}

/// How often the sound goes up through zero in each second.
fn note(frames: &[Frame]) -> f64 {
    let loud = frames.iter().map(|frame| frame[0].abs()).fold(0.0, f32::max) / 4.0;
    let (mut count, mut below) = (0, false);
    for frame in frames {
        if frame[0] < -loud {
            below = true;
        } else if frame[0] > loud && below {
            below = false;
            count += 1;
        }
    }
    f64::from(count) * 48_000.0 / frames.len() as f64
}

fn check_pictures(name: &str, pictures: &[Picture], from: Micros) {
    let wanted = ((3 * SECOND - from) / 40_000) as usize;
    assert!(
        pictures.len().abs_diff(wanted) <= 1,
        "{name}: {} pictures and not {wanted}",
        pictures.len()
    );
    assert!(pictures.is_sorted_by_key(|picture| picture.at), "{name}: out of order");
    for picture in pictures {
        // The name of a colour ends in the middle of the second in which it is seen.
        let second = (picture.at + 20_000) / SECOND;
        let (screen, width, height) = picture.to_screen(0);
        assert_eq!((width, height), (160, 120), "{name}");
        let middle: [u8; 3] = screen[(60 * 160 + 80) * 4..][..3].try_into().unwrap();
        let brightest = middle.iter().enumerate().max_by_key(|(_, value)| **value).unwrap().0;
        assert_eq!(brightest as i64, 2 - second, "{name}: {middle:?} at {}", picture.at);
        assert!(
            middle[brightest] > 200 && middle.iter().filter(|value| **value < 60).count() == 2,
            "{name}: {middle:?}"
        );
    }
}

fn check_sound(name: &str, frames: &[Frame], from: Micros) {
    let seconds = frames.len() as f64 / 48_000.0;
    let wanted = 3.0 - from as f64 / 1e6;
    assert!((seconds - wanted).abs() < 0.08, "{name}: {seconds} seconds and not {wanted}");
    for (index, wanted) in [440.0, 880.0, 1320.0].into_iter().enumerate() {
        let start = index as i64 * SECOND + 100_000 - from;
        if start < 0 {
            continue;
        }
        let start = (start * 48 / 1000) as usize;
        let heard = note(&frames[start..(start + 38_400).min(frames.len())]);
        assert!((heard - wanted).abs() < 12.0, "{name}: {heard} and not {wanted}");
    }
}

const FILMS: [&str; 9] = [
    "end.mp4",
    "start.mp4",
    "pieces.mp4",
    "pieces-with-list.mp4",
    "vp9.webm",
    "vp8.webm",
    "live.webm",
    "av1.webm",
    "av1.mp4",
];
const SOUNDS: [&str; 6] =
    ["sound.mp3", "sound.flac", "sound.ogg", "sound.opus", "sound.wav", "sound.aac"];

#[test]
fn every_film_plays() {
    for name in FILMS {
        for seekable in [true, false] {
            let mut player = Player::new(name, seekable);
            let (pictures, frames) = player.rest(0);
            check_pictures(name, &pictures, 0);
            check_sound(name, &frames, 0);
            if name != "live.webm" && name != "pieces.mp4" {
                let length =
                    player.opened.head.length.unwrap_or_else(|| panic!("{name} has no length"));
                assert!((length - 3 * SECOND).abs() < 60_000, "{name}: {length}");
            }
        }
    }
}

#[test]
fn every_sound_plays() {
    for name in SOUNDS {
        let mut player = Player::new(name, true);
        let length = player.opened.head.length.unwrap_or_else(|| panic!("{name} has no length"));
        assert!((length - 3 * SECOND).abs() < 160_000, "{name}: {length}");
        let (_, frames) = player.rest(0);
        check_sound(name, &frames, 0);
    }
}

#[test]
fn films_go_on_from_anywhere() {
    for name in FILMS {
        let mut player = Player::new(name, true);
        for from in [2_200_000, 400_000, 1_000_000, 0, 1_500_000, 1_700_000] {
            player.opened.feed.seek(from).unwrap();
            let (pictures, frames) = player.rest(from);
            let first = pictures[0].at;
            assert!(first <= from.max(3_000), "{name}: {first} is the first one from {from} on");
            check_pictures(name, &pictures, from);
            check_sound(name, &frames, from);
        }
    }
}

#[test]
fn sounds_go_on_from_anywhere() {
    for name in SOUNDS {
        let mut player = Player::new(name, true);
        for from in [2_000_000, 1_000_000, 0] {
            player.opened.feed.seek(from).unwrap();
            let (_, frames) = player.rest(from);
            check_sound(name, &frames, from);
        }
    }
}

#[test]
fn films_of_phones_stand_upright() {
    let mut player = Player::new("turned.mp4", true);
    let track = player.opened.head.first(Kind::Picture).unwrap().clone();
    assert_eq!((track.upright(), track.quarter_turns), ((120, 160), 3));
    let (pictures, _) = player.rest(0);
    let (_, width, height) = pictures[0].to_screen(track.quarter_turns);
    assert_eq!((width, height), (120, 160));
}

#[test]
fn says_which_times_are_here() {
    for (name, seekable) in [("start.mp4", true), ("vp9.webm", true), ("sound.mp3", true)] {
        let store = store(name, seekable);
        let opened = open(&store).unwrap();
        let size = store.size();
        let all = opened.cover.times(std::slice::from_ref(&(0..size.unwrap())), size);
        assert_eq!(all.len(), 1, "{name}");
        assert!(all[0].start < 60_000 && all[0].end > 2_800_000, "{name}: {all:?}");
        let half = opened.cover.times(std::slice::from_ref(&(0..size.unwrap() / 2)), size);
        assert!(half[0].end > 500_000 && half[0].end < 2_500_000, "{name}: {half:?}");
    }
}

#[test]
fn broken_files_do_no_harm() {
    // Not random, so that a failure comes back.
    let mut seed = 1_u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    for name in FILMS.into_iter().chain(SOUNDS) {
        for round in 0..6 {
            let mut data = file(name);
            for _ in 0..1 << round {
                let at = random() as usize % data.len();
                data[at] = random() as u8;
            }
            if round == 5 {
                data.truncate(data.len() / 2);
            }
            let (store, _) = Website::store(data, true);
            let Ok(mut opened) = open(&store) else { continue };
            for kind in [Kind::Picture, Kind::Sound] {
                let Some(track) = opened.head.first(kind).cloned() else { continue };
                let _ = opened.feed.seek(0);
                let mut video = (kind == Kind::Picture).then(|| Video::new(&track).ok()).flatten();
                let mut sound = (kind == Kind::Sound).then(|| Sound::new(&track).ok()).flatten();
                for _ in 0..500 {
                    let Ok(Next::Packet(packet)) = opened.feed.next(kind) else { break };
                    if let Some(video) = &mut video {
                        let _: Result<(), Broken> = video.unpack(&packet);
                        while let Some(picture) = video.next() {
                            picture.to_screen(0);
                        }
                    }
                    if let Some(sound) = &mut sound {
                        let _ = sound.unpack(&packet);
                    }
                }
            }
        }
    }
}
