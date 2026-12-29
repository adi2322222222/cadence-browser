//! Plays sound faster or slower without changing how high the voices are.
//!
//! It cuts the sound into short pieces and lays them over each other closer together or further apart. For
//! each piece it looks for the place nearby that goes on most like the piece before ("WSOLA").

use crate::resample::{Frame, RATE};

/// A piece moves on by 10 ms, and is laid over the next one for as long.
const HOP: usize = RATE as usize / 100;
/// How far from the right place a piece can come from.
const REACH: usize = RATE as usize / 100;

#[derive(Default)]
pub(crate) struct Stretch {
    room: Vec<Frame>,
    /// Where the next piece should start.
    at: f64,
    /// How the last piece goes on.
    tail: Vec<Frame>,
    /// How much silence stands at the end of `room`, because the sound is over.
    silence: usize,
}

/// How alike two sounds are, from -1 to 1. Looks at every third sample, which is enough for voices.
fn alike(a: &[Frame], b: &[Frame]) -> f32 {
    let (mut both, mut one, mut two) = (0.0, 1e-9, 1e-9);
    for (a, b) in a.iter().step_by(3).zip(b.iter().step_by(3)) {
        let (a, b) = (a[0] + a[1], b[0] + b[1]);
        both += a * b;
        one += a * a;
        two += b * b;
    }
    both / f32::sqrt(one * two)
}

impl Stretch {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn push(&mut self, frames: &[Frame]) {
        self.room.truncate(self.room.len() - self.silence);
        self.silence = 0;
        self.room.extend(frames);
    }

    /// How many samples of the old sound are left.
    pub fn waiting(&self) -> usize {
        (self.room.len() - self.silence).saturating_sub(self.at as usize)
    }

    /// 10 ms of the new sound, and by how many samples it moves through the old one. Without `more`, the
    /// rest comes out even if it is too short.
    pub fn take(&mut self, speed: f64, more: bool) -> Option<(Vec<Frame>, f64)> {
        let from = self.at as usize;
        if (speed - 1.0).abs() < 1e-6 {
            let waiting = self.waiting();
            if waiting == 0 || (waiting < HOP && more) {
                return None;
            }
            let mut piece = self.room[from..from + waiting.min(HOP)].to_vec();
            let length = piece.len();
            fade(&mut piece, &std::mem::take(&mut self.tail));
            self.go_on(length as f64);
            return Some((piece, length as f64));
        }
        let first = from.saturating_sub(REACH);
        let last = from + REACH;
        if self.room.len() < last + 2 * HOP {
            if more || self.waiting() == 0 {
                return None;
            }
            self.silence += last + 2 * HOP - self.room.len();
            self.room.resize(last + 2 * HOP, [0.0; 2]);
        }
        let mut best = from;
        if !self.tail.is_empty() {
            let score = |start: usize| alike(&self.tail, &self.room[start..start + HOP]);
            let near = |range: std::ops::RangeInclusive<usize>, step| {
                range
                    .step_by(step)
                    .map(|start| (score(start), start))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
            };
            let rough = near(first..=last, 8).map_or(from, |(_, start)| start);
            best = near(rough.saturating_sub(7).max(first)..=(rough + 7).min(last), 1)
                .map_or(from, |(_, start)| start);
        }
        let mut piece = self.room[best..best + HOP].to_vec();
        fade(&mut piece, &self.tail);
        self.tail = self.room[best + HOP..best + 2 * HOP].to_vec();
        let step = (HOP as f64 * speed).min(self.waiting() as f64);
        self.go_on(step);
        Some((piece, step))
    }

    fn go_on(&mut self, step: f64) {
        self.at += step;
        // Keep a bit, because the next piece can come from there.
        let done = (self.at as usize).saturating_sub(REACH).min(self.room.len());
        if done > RATE as usize / 4 {
            self.room.drain(..done);
            self.at -= done as f64;
        }
    }
}

/// Lets `piece` start as `before` and turn into itself.
fn fade(piece: &mut [Frame], before: &[Frame]) {
    let count = piece.len().min(before.len()) as f32;
    for (index, (piece, before)) in piece.iter_mut().zip(before).enumerate() {
        let part = index as f32 / count;
        for (piece, before) in piece.iter_mut().zip(before) {
            *piece = *before * (1.0 - part) + *piece * part;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crossings(sound: &[Frame]) -> usize {
        sound.windows(2).filter(|two| two[0][0] <= 0.0 && two[1][0] > 0.0).count()
    }

    #[test]
    fn voices_stay_as_high_as_they_were() {
        let sound: Vec<Frame> = (0..RATE)
            .map(|index| [(std::f32::consts::TAU * 220.0 * index as f32 / RATE as f32).sin(); 2])
            .collect();
        for speed in [0.5, 0.75, 1.0, 1.25, 2.0, 3.0] {
            let mut stretch = Stretch::default();
            let (mut out, mut moved) = (Vec::new(), 0.0);
            for piece in sound.chunks(1000) {
                stretch.push(piece);
                while let Some((piece, step)) = stretch.take(speed, true) {
                    out.extend(piece);
                    moved += step;
                }
            }
            while let Some((piece, step)) = stretch.take(speed, false) {
                out.extend(piece);
                moved += step;
            }
            assert!((moved - f64::from(RATE)).abs() < 2.0, "{speed}: {moved}");
            let seconds = out.len() as f64 / f64::from(RATE);
            assert!((seconds - 1.0 / speed).abs() < 0.03, "{speed}: {seconds}");
            let note = crossings(&out) as f64 / seconds;
            assert!((note - 220.0).abs() < 6.0, "{speed}: {note}");
        }
    }

    #[test]
    fn a_change_of_speed_makes_no_click() {
        let mut stretch = Stretch::default();
        stretch.push(&vec![[0.5; 2]; RATE as usize]);
        let mut out = Vec::new();
        for speed in [1.0, 1.5, 1.0, 0.5, 1.0, 1.0, 2.0, 1.0] {
            out.extend(stretch.take(speed, true).unwrap().0);
        }
        assert!(out.iter().all(|frame| (frame[0] - 0.5).abs() < 0.001));
    }
}
