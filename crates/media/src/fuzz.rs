//! For the machine that sends broken files, see `fuzz/README.md`. It isn't part of the browser.

use std::sync::{Arc, Once};

use crate::feed::{Next, Opened, open};
use crate::mse::{Container, Source};
use crate::sound::Sound;
use crate::store::{Network, Store};
use crate::track::{Kind, Micros};
use crate::video::Video;

/// A small file can't have more packets than this in it.
const MOST_PACKETS: usize = 200_000;

struct Nowhere;

impl Network for Nowhere {
    fn more(&self) {}
    fn enough(&self) {}
    fn from(&self, _: u64) {}
}

fn whole(data: &[u8]) -> Option<Opened> {
    let store = Store::new(Box::new(Nowhere));
    store.starts(true);
    store.set_size(data.len() as u64);
    store.put(data);
    store.end();
    open(&store).ok()
}

/// What our own readers make of a file: once in a row, and once after a jump.
fn walk(opened: &mut Opened, size: usize) {
    for kind in [Kind::Picture, Kind::Sound] {
        if opened.head.first(kind).is_none() {
            continue;
        }
        let mut count = 0;
        while let Ok(Next::Packet(packet)) = opened.feed.next(kind) {
            assert!(packet.data.len() <= size, "a packet with more in it than the file");
            count += 1;
            assert!(count <= MOST_PACKETS, "too many packets");
        }
    }
}

/// A file as it comes from a website.
pub fn read(data: &[u8]) {
    if let Some(mut opened) = whole(data) {
        walk(&mut opened, data.len());
    }
}

/// The same from a website that hands over the pieces itself. The first bytes say how it cuts them.
pub fn read_pieces(data: &[u8]) {
    let Some((how, data)) = data.split_first_chunk::<4>() else { return };
    let source = Arc::new(Source::default());
    let container = if how[0] & 1 == 0 { Container::Mp4 } else { Container::WebM };
    let buffer = source.add(container);
    let offset = (Micros::from(how[1]) - 128) * 100_000;
    source.with(buffer, |buffer| buffer.offset = offset);
    for part in data.chunks(usize::from(how[2]) * 8 + 1) {
        if source.make_room(buffer, part.len(), 0).is_err() || source.append(buffer, part).is_err() {
            break;
        }
    }
    let from = Micros::from(how[3]) * 50_000;
    source.remove(buffer, from..from + 500_000);
    source.set_ended(true);
    for part in source.buffered() {
        assert!(part.start < part.end, "{part:?}");
    }
    if let Some(head) = source.head()
        && !head.tracks.is_empty()
        && let Ok(mut opened) = source.open(&|| false)
    {
        walk(&mut opened, data.len());
    }
}

/// Unpacks everything. The code that does it isn't ours and may stop in the middle: the player
/// catches that. It must end, and not fill the memory.
pub fn unpack(data: &[u8]) {
    static QUIET: Once = Once::new();
    // Without this, a stop that the player catches would count as a find.
    QUIET.call_once(|| std::panic::set_hook(Box::new(|_| ())));
    let Some(mut opened) = whole(data) else { return };
    if let Some(mut video) = opened.head.first(Kind::Picture).and_then(|track| Video::new(track).ok()) {
        // Large pictures take their time, and a few show as much as many.
        for _ in 0..8 {
            let Ok(Next::Packet(packet)) = opened.feed.next(Kind::Picture) else { break };
            if video.unpack(&packet).is_err() {
                break;
            }
            while let Some(picture) = video.next() {
                picture.to_screen(1);
            }
        }
    }
    if let Some(mut sound) = opened.head.first(Kind::Sound).and_then(|track| Sound::new(track).ok()) {
        for _ in 0..500 {
            let Ok(Next::Packet(packet)) = opened.feed.next(Kind::Sound) else { break };
            if sound.unpack(&packet).is_err() {
                break;
            }
        }
    }
}
