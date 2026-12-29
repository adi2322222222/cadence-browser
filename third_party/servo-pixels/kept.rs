/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 30: the pixels of a picture, which are only in memory while someone needs them.
//!
//! What draws the page has a copy of its own. In the page itself, hardly anything ever reads them
//! again, and they take about ten times as much memory as the file that they came from. So a picture
//! can let go of its pixels once they are sent, and reads the file again if someone asks for them.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};

use crate::{CorsStatus, load_from_memory};

/// Pictures that are smaller than this just stay. That is an icon of 64 by 64 pixels.
const WORTH_IT: usize = 16 * 1024;

#[derive(Clone)]
pub struct Pixels {
    length: usize,
    place: Arc<Mutex<Place>>,
}

struct Place {
    held: Held,
    /// The file that the picture came from.
    file: Option<Arc<Vec<u8>>>,
}

enum Held {
    Here(Arc<Vec<u8>>),
    /// Someone may still be using them.
    LetGo(Weak<Vec<u8>>),
}

impl Pixels {
    pub fn new(pixels: Vec<u8>) -> Self {
        let length = pixels.len();
        let place = Place {
            held: Held::Here(Arc::new(pixels)),
            file: None,
        };
        Self {
            length,
            place: Arc::new(Mutex::new(place)),
        }
    }

    fn place(&self) -> MutexGuard<'_, Place> {
        self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn len(&self) -> usize {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Remembers the file that the picture came from, if that helps to save memory.
    pub fn came_from(&self, file: &Arc<Vec<u8>>) {
        if self.length >= WORTH_IT && file.len() <= self.length / 2 {
            self.place().file = Some(file.clone());
        }
    }

    /// Returns whether the pixels are there whenever someone needs them, however often.
    pub fn comes_back(&self) -> bool {
        self.place().file.is_some()
    }

    /// Lets go of the pixels, if the file is there to read them again.
    pub fn let_go(&self) {
        let mut place = self.place();
        if place.file.is_some() &&
            let Held::Here(pixels) = &place.held
        {
            place.held = Held::LetGo(Arc::downgrade(pixels));
        }
    }

    /// Returns the pixels. This takes some milliseconds if they have to be read again.
    pub fn get(&self) -> Arc<Vec<u8>> {
        let mut place = self.place();
        let pixels = match &place.held {
            Held::Here(pixels) => return pixels.clone(),
            Held::LetGo(pixels) => pixels.upgrade(),
        };
        pixels.unwrap_or_else(|| {
            let file = place.file.clone().unwrap_or_default();
            // The same file gives the same picture. It doesn't matter who may see it, because the
            // image that these pixels belong to knows that.
            let image = load_from_memory(&file, CorsStatus::Unsafe);
            let pixels = image
                .map(|image| image.bytes.get())
                .filter(|pixels| pixels.len() == self.length)
                .unwrap_or_else(|| Arc::new(vec![0; self.length]));
            place.held = Held::LetGo(Arc::downgrade(&pixels));
            pixels
        })
    }
}

impl fmt::Debug for Pixels {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "Pixels({})", self.length)
    }
}

impl MallocSizeOf for Pixels {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        let place = self.place();
        let held = match &place.held {
            Held::Here(pixels) => pixels.capacity(),
            Held::LetGo(_) => 0,
        };
        held + place.file.as_ref().map_or(0, |file| file.capacity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture in the format BMP with that many grey pixels in a row and in a column.
    fn file(side: u32) -> Vec<u8> {
        let row = (side * 3).next_multiple_of(4);
        let mut file = b"BM".to_vec();
        for number in [54 + row * side, 0, 54, 40, side, side, 1 | 24 << 16, 0, row * side] {
            file.extend(number.to_le_bytes());
        }
        file.extend([0; 16]);
        file.extend((0..row * side).map(|place| (place / 3 % 200) as u8));
        file
    }

    #[test]
    fn pixels_that_were_let_go_come_back_the_same() {
        // This file is larger than half of the picture, so the limit doesn't count here.
        let file = Arc::new(file(100));
        let image = load_from_memory(&file, CorsStatus::Safe).unwrap();
        let before = image.bytes.get().to_vec();
        image.bytes.place().file = Some(file);
        image.bytes.let_go();
        assert!(matches!(&image.bytes.place().held, Held::LetGo(pixels) if pixels.upgrade().is_none()));
        assert_eq!(image.bytes.len(), 40_000);
        let after = image.bytes.get();
        assert_eq!(*after, before);
        // While someone has them, nobody reads the file again.
        assert!(Arc::ptr_eq(&after, &image.bytes.get()));
    }

    #[test]
    fn pixels_stay_if_that_saves_nothing() {
        let small = Pixels::new(vec![7; 100]);
        small.came_from(&Arc::new(vec![1]));
        small.let_go();
        assert_eq!(*small.get(), vec![7; 100]);
        let large = Pixels::new(vec![7; 100_000]);
        large.came_from(&Arc::new(vec![1; 60_000]));
        large.let_go();
        assert_eq!(*large.get(), vec![7; 100_000]);
    }
}
