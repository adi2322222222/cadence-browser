//! The pixels of large pictures that the browser holds for drawing (engine patch 32).
//!
//! The graphics card has a copy of everything that is on the screen, so the pixels here are only
//! read when a picture comes into view or when the graphics card had to make room. All of them
//! together can take hundreds of megabytes, so only the ones that were needed last stay. The others
//! leave a small version behind, and the page sends them again when they come back into view.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// All pictures of all tabs together may take this much.
const ROOM: usize = 32 << 20;
/// A picture that just arrived is about to be drawn, and one that was just drawn may be drawn once
/// more right away. So both stay for a moment, whatever they take.
const MOMENT: Duration = Duration::from_secs(2);
/// Smaller pictures aren't worth it: 128 by 128 pixels.
const WORTH_IT: usize = 64 << 10;
/// The small version has one pixel for a square with sides of this many pixels.
const SQUARE: usize = 8;
const CHANNELS: usize = 4;

struct Picture {
    width: usize,
    height: usize,
    pixels: Pixels,
    was_drawn: bool,
    used: Instant,
}

enum Pixels {
    Here(Arc<Vec<u8>>),
    Small { pixels: Vec<u8>, is_wanted: bool },
}

/// `P` names a page.
pub struct Pictures<P> {
    /// Which page got which name for a picture.
    pages: HashMap<u64, P>,
    pictures: HashMap<u64, Picture>,
    /// What the pixels that are here take.
    held: usize,
    wanted: Vec<u64>,
    room: usize,
}

impl<P: Copy + Eq> Default for Pictures<P> {
    fn default() -> Self {
        Self {
            pages: HashMap::new(),
            pictures: HashMap::new(),
            held: 0,
            wanted: Vec::new(),
            room: ROOM,
        }
    }
}

impl<P: Copy + Eq> Pictures<P> {
    /// Notes that `page` gives this name to one of its pictures.
    pub fn note_name(&mut self, name: u64, page: P) {
        self.pages.insert(name, page);
    }

    /// Takes a picture in, or takes it back in after its page has sent it again. Returns the pixels
    /// if they can't be kept here.
    pub fn keep(
        &mut self,
        name: u64,
        (width, height): (usize, usize),
        pixels: Arc<Vec<u8>>,
        now: Instant,
    ) -> Result<(), Arc<Vec<u8>>> {
        let length = width.checked_mul(height).and_then(|area| area.checked_mul(CHANNELS));
        if length != Some(pixels.len())
            || pixels.len() < WORTH_IT
            || !self.pages.contains_key(&name)
        {
            return Err(pixels);
        }
        self.let_go_of(name);
        self.held += pixels.len();
        let picture =
            Picture { width, height, pixels: Pixels::Here(pixels), was_drawn: false, used: now };
        self.pictures.insert(name, picture);
        Ok(())
    }

    pub fn holds(&self, name: u64) -> bool {
        self.pictures.contains_key(&name)
    }

    /// Returns the pixels for drawing. If they aren't here, these are blurred ones, and the page is
    /// asked for the real ones.
    pub fn draw(&mut self, name: u64, now: Instant) -> Option<Arc<Vec<u8>>> {
        let picture = self.pictures.get_mut(&name)?;
        picture.used = now;
        picture.was_drawn = true;
        match &mut picture.pixels {
            Pixels::Here(pixels) => Some(pixels.clone()),
            Pixels::Small { pixels, is_wanted } => {
                if !*is_wanted {
                    *is_wanted = true;
                    self.wanted.push(name);
                }
                Some(Arc::new(enlarge(pixels, picture.width, picture.height)))
            }
        }
    }

    /// Returns the pictures that pages have to send again. Each one is only returned once.
    pub fn take_wanted(&mut self) -> Vec<(P, Vec<u64>)> {
        let mut wanted: Vec<(P, Vec<u64>)> = Vec::new();
        for name in std::mem::take(&mut self.wanted) {
            let Some(page) = self.pages.get(&name) else { continue };
            match wanted.iter_mut().find(|(other, _)| other == page) {
                Some((_, names)) => names.push(name),
                None => wanted.push((*page, vec![name])),
            }
        }
        wanted
    }

    /// Returns whether a picture that `is_meant` is still on its way from its page.
    pub fn waits_for(&self, is_meant: impl Fn(u64) -> bool) -> bool {
        self.pictures.iter().any(|(name, picture)| {
            matches!(picture.pixels, Pixels::Small { is_wanted: true, .. })
                && self.pages.contains_key(name)
                && is_meant(*name)
        })
    }

    /// Lets go of what takes too much room. Returns when to ask again, if that is necessary.
    pub fn make_room(&mut self, now: Instant) -> Option<Duration> {
        if self.held <= self.room {
            return None;
        }
        let mut old = Vec::new();
        let mut next = None;
        for (name, picture) in &self.pictures {
            // Without its page, nobody could send it again.
            if !matches!(picture.pixels, Pixels::Here(_)) || !self.pages.contains_key(name) {
                continue;
            }
            match MOMENT.checked_sub(now.saturating_duration_since(picture.used)) {
                Some(rest) if !rest.is_zero() => {
                    next = Some(next.map_or(rest, |other| rest.min(other)))
                }
                // The graphics card most likely has the ones that were drawn.
                _ => old.push((Reverse(picture.was_drawn), picture.used, *name)),
            }
        }
        old.sort_unstable();
        for (.., name) in old {
            if self.held <= self.room {
                return None;
            }
            self.let_go_of(name);
        }
        next.filter(|_| self.held > self.room)
    }

    fn let_go_of(&mut self, name: u64) {
        if let Some(picture) = self.pictures.get_mut(&name)
            && let Pixels::Here(pixels) = &picture.pixels
        {
            self.held -= pixels.len();
            let pixels = reduce(pixels, picture.width, picture.height);
            picture.pixels = Pixels::Small { pixels, is_wanted: false };
        }
    }

    pub fn forget(&mut self, name: u64) {
        self.pages.remove(&name);
        if let Some(Picture { pixels: Pixels::Here(pixels), .. }) = self.pictures.remove(&name) {
            self.held -= pixels.len();
        }
    }

    /// Notes that this page is gone and can't send anything any more.
    pub fn forget_page(&mut self, page: P) {
        self.pages.retain(|_, other| *other != page);
    }

    /// Forgets all pictures that `is_meant`, because nothing draws them any more.
    pub fn forget_all(&mut self, is_meant: impl Fn(u64) -> bool) {
        let names: Vec<_> = self.pages.keys().chain(self.pictures.keys()).copied().collect();
        names.into_iter().filter(|name| is_meant(*name)).for_each(|name| self.forget(name));
    }

    /// Returns what all of this takes, in bytes.
    pub fn size(&self) -> usize {
        let small = self.pictures.values().map(|picture| match &picture.pixels {
            Pixels::Here(_) => 0,
            Pixels::Small { pixels, .. } => pixels.len(),
        });
        self.held + small.sum::<usize>()
    }
}

/// Makes the small version: each of its pixels is the average of a square.
fn reduce(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let columns = width.div_ceil(SQUARE);
    let mut small = Vec::with_capacity(columns * height.div_ceil(SQUARE) * CHANNELS);
    let mut sums = vec![[0u32; CHANNELS]; columns];
    for rows in pixels.chunks(width * CHANNELS * SQUARE) {
        sums.fill([0; CHANNELS]);
        for row in rows.chunks_exact(width * CHANNELS) {
            for (sum, square) in sums.iter_mut().zip(row.chunks(SQUARE * CHANNELS)) {
                for pixel in square.as_chunks::<CHANNELS>().0 {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                }
            }
        }
        let height = rows.len() / (width * CHANNELS);
        for (column, sum) in sums.iter().enumerate() {
            let count = (height * SQUARE.min(width - column * SQUARE)) as u32;
            small.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    small
}

/// Makes the small version as large as the picture was, with soft changes between its pixels.
fn enlarge(small: &[u8], width: usize, height: usize) -> Vec<u8> {
    const PARTS: usize = SQUARE * 2;
    let (columns, rows) = (width.div_ceil(SQUARE), height.div_ceil(SQUARE));
    // Where a pixel lies between the middles of two squares: the squares, and how far it is from
    // the first one, in parts of a square.
    let between = |place: usize, last: usize| {
        let place = (place * 2 + 1).saturating_sub(SQUARE);
        let first = (place / PARTS).min(last);
        (first, (first + 1).min(last), (place % PARTS) as u32)
    };
    let across: Vec<_> = (0..width).map(|x| between(x, columns - 1)).collect();
    let mut pixels = Vec::with_capacity(width * height * CHANNELS);
    let mut row = vec![[0u32; CHANNELS]; columns];
    for y in 0..height {
        let (above, below, down) = between(y, rows - 1);
        for (column, mixed) in row.iter_mut().enumerate() {
            for (channel, mixed) in mixed.iter_mut().enumerate() {
                let value =
                    |row: usize| u32::from(small[(row * columns + column) * CHANNELS + channel]);
                *mixed = value(above) * (PARTS as u32 - down) + value(below) * down;
            }
        }
        for &(left, right, along) in &across {
            let (left, right) = (&row[left], &row[right]);
            pixels.extend((0..CHANNELS).map(|channel| {
                let mixed = left[channel] * (PARTS as u32 - along) + right[channel] * along;
                (mixed / (PARTS * PARTS) as u32) as u8
            }));
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 200;
    const SIZE: usize = SIDE * SIDE * CHANNELS;

    fn picture(value: u8) -> Arc<Vec<u8>> {
        Arc::new(vec![value; SIZE])
    }

    /// Room for two pictures, and four pictures of page 7 that are named 1 to 4.
    fn full(start: Instant) -> Pictures<u32> {
        let mut pictures = Pictures { room: 2 * SIZE, ..Pictures::default() };
        for name in 1..=4 {
            pictures.note_name(name, 7);
            pictures.keep(name, (SIDE, SIDE), picture(name as u8), start).unwrap();
        }
        pictures
    }

    #[test]
    fn what_was_drawn_goes_first_and_comes_back() {
        let start = Instant::now();
        let mut pictures = full(start);
        pictures.draw(3, start);
        // Nothing goes in the first moment.
        assert_eq!(pictures.make_room(start), Some(MOMENT));
        assert_eq!(pictures.held, 4 * SIZE);
        assert_eq!(pictures.make_room(start + MOMENT), None);
        assert_eq!(pictures.held, 2 * SIZE);
        assert!(pictures.size() < 2 * SIZE + SIZE / 20);
        assert!(!pictures.waits_for(|_| true));

        // A blurred version of one colour looks the same.
        assert_eq!(pictures.draw(3, start), Some(picture(3)));
        assert_eq!(pictures.draw(3, start), Some(picture(3)));
        assert_eq!(pictures.take_wanted(), [(7, vec![3])]);
        assert_eq!(pictures.take_wanted(), []);
        assert!(pictures.waits_for(|name| name == 3));
        assert!(!pictures.waits_for(|name| name != 3));

        let real = picture(33);
        pictures.keep(3, (SIDE, SIDE), real.clone(), start).unwrap();
        assert!(Arc::ptr_eq(&pictures.draw(3, start).unwrap(), &real));
        assert!(!pictures.waits_for(|_| true));
        assert_eq!(pictures.held, 3 * SIZE);
    }

    #[test]
    fn forgotten_pictures_take_nothing() {
        let start = Instant::now();
        let mut pictures = full(start);
        pictures.make_room(start + MOMENT);
        pictures.forget(1);
        assert_eq!(pictures.draw(1, start), None);
        pictures.forget_all(|name| name > 1);
        assert_eq!((pictures.size(), pictures.pages.len()), (0, 0));
    }

    #[test]
    fn without_its_page_a_picture_stays() {
        let start = Instant::now();
        let mut pictures = full(start);
        pictures.forget_page(7);
        assert_eq!(pictures.make_room(start + MOMENT), None);
        assert_eq!(pictures.held, 4 * SIZE);
    }

    #[test]
    fn only_known_and_whole_pictures_are_kept() {
        let mut pictures = Pictures::default();
        let now = Instant::now();
        assert!(pictures.keep(1, (SIDE, SIDE), picture(1), now).is_err());
        pictures.note_name(1, 7);
        assert!(pictures.keep(1, (SIDE, SIDE + 1), picture(1), now).is_err());
        assert!(pictures.keep(1, (usize::MAX, 2), picture(1), now).is_err());
        assert!(pictures.keep(1, (1, 1), Arc::new(vec![0; 4]), now).is_err());
        assert!(pictures.keep(1, (SIDE, SIDE), picture(1), now).is_ok());
    }

    #[test]
    fn the_blurred_version_is_close_to_the_picture() {
        // The colour changes softly from one corner to the other. The sizes are no whole squares.
        let (width, height) = (149, 131);
        let value = |x: usize, y: usize| ((x + y) / 2) as u8;
        let pixels: Vec<_> = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [value(x, y); CHANNELS]))
            .collect();
        let small = reduce(&pixels, width, height);
        assert_eq!(small.len(), 19 * 17 * CHANNELS);
        let blurred = enlarge(&small, width, height);
        assert_eq!(blurred.len(), pixels.len());
        assert!(pixels.iter().zip(&blurred).all(|(real, blurred)| real.abs_diff(*blurred) <= 4));
    }
}
