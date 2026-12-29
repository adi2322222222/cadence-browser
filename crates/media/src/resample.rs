//! Turns sound of any speed into 48,000 samples each second, the one speed that leaves this process.
//!
//! Between two samples of the old sound, a new one comes from the 32 around it (a "windowed sinc"), which
//! keeps high notes clean.

/// Left and right.
pub type Frame = [f32; 2];

pub const RATE: u32 = 48_000;

const TAPS: usize = 32;
const PHASES: usize = 256;

pub struct Resampler {
    /// How far the old sound moves for each new sample.
    step: f64,
    /// Where the next new sample lies, counted from the start of `room`.
    at: f64,
    room: Vec<Frame>,
    /// How much the neighbours count, for every place between two samples.
    weights: Vec<[f32; TAPS]>,
}

/// The modified Bessel function, which the Kaiser window is made of.
fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..30 {
        term *= (x / 2.0 / f64::from(k)).powi(2);
        sum += term;
    }
    sum
}

fn weights(step: f64) -> Vec<[f32; TAPS]> {
    // Notes that the new sound can't hold have to go, or they come back as other notes.
    let cut = (0.94 / step.max(1.0)).min(0.97);
    let sharp = 8.0;
    (0..=PHASES)
        .map(|phase| {
            let between = phase as f64 / PHASES as f64;
            let mut row = [0.0; TAPS];
            for (tap, weight) in row.iter_mut().enumerate() {
                let x = tap as f64 - (TAPS / 2 - 1) as f64 - between;
                let edge = x / (TAPS / 2) as f64;
                let window = bessel(sharp * (1.0 - edge * edge).max(0.0).sqrt()) / bessel(sharp);
                let angle = std::f64::consts::PI * x * cut;
                let wave = if x.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
                *weight = cut * wave * window;
            }
            // A constant sound has to stay as loud as it was.
            let sum: f64 = row.iter().sum();
            row.map(|weight| (weight / sum) as f32)
        })
        .collect()
}

impl Resampler {
    /// To the rate that we play.
    pub fn new(rate: u32) -> Self {
        Self::between(rate, RATE)
    }

    pub fn between(from: u32, to: u32) -> Self {
        let step = f64::from(from.max(1)) / f64::from(to.max(1));
        let mut new = Self { step, at: 0.0, room: Vec::new(), weights: Vec::new() };
        if from != to {
            new.weights = weights(step);
            new.reset();
        }
        new
    }

    pub fn reset(&mut self) {
        self.room.clear();
        // Silence in front, so that the first sample has neighbours.
        self.room.resize(TAPS / 2 - 1, [0.0; 2]);
        self.at = (TAPS / 2 - 1) as f64;
    }

    pub fn push(&mut self, frames: &[Frame], out: &mut Vec<Frame>) {
        if self.weights.is_empty() {
            out.extend(frames);
            return;
        }
        self.room.extend(frames);
        loop {
            let whole = self.at as usize;
            let first = whole - (TAPS / 2 - 1);
            let Some(near) = self.room.get(first..first + TAPS) else { break };
            let phase = (self.at - whole as f64) * PHASES as f64;
            let index = (phase as usize).min(PHASES - 1);
            let part = (phase - index as f64) as f32;
            let (low, high) = (&self.weights[index], &self.weights[index + 1]);
            let mut sum = [0.0; 2];
            for ((frame, low), high) in near.iter().zip(low).zip(high) {
                let weight = low + (high - low) * part;
                sum[0] += frame[0] * weight;
                sum[1] += frame[1] * weight;
            }
            out.push(sum);
            self.at += self.step;
        }
        let done = (self.at as usize - (TAPS / 2 - 1)).min(self.room.len());
        self.room.drain(..done);
        self.at -= done as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud one note is in a sound.
    fn loudness(sound: &[Frame], note: f64, rate: f64) -> f64 {
        let (mut sin, mut cos) = (0.0, 0.0);
        for (index, frame) in sound.iter().enumerate() {
            let angle = std::f64::consts::TAU * note * index as f64 / rate;
            sin += f64::from(frame[0]) * angle.sin();
            cos += f64::from(frame[0]) * angle.cos();
        }
        2.0 * (sin * sin + cos * cos).sqrt() / sound.len() as f64
    }

    fn note(note: f64, rate: u32) -> Vec<Frame> {
        (0..rate)
            .map(|index| {
                [(std::f64::consts::TAU * note * f64::from(index) / f64::from(rate)).sin() as f32;
                    2]
            })
            .collect()
    }

    #[test]
    fn notes_stay_the_same() {
        for rate in [8_000, 22_050, 44_100, 48_000, 96_000] {
            let mut resampler = Resampler::new(rate);
            let mut out = Vec::new();
            for piece in note(1000.0, rate).chunks(777) {
                resampler.push(piece, &mut out);
            }
            assert!(out.len().abs_diff(48_000) < 200, "{rate}: {}", out.len());
            let loud = loudness(&out, 1000.0, 48_000.0);
            assert!((loud - 1.0).abs() < 0.02, "{rate}: {loud}");
        }
    }

    #[test]
    fn notes_too_high_for_us_go_away() {
        let mut out = Vec::new();
        Resampler::new(96_000).push(&note(30_000.0, 96_000), &mut out);
        assert!(loudness(&out, 18_000.0, 48_000.0) < 0.01);
        // And high ones that fit don't leave a second note behind.
        let mut out = Vec::new();
        Resampler::new(44_100).push(&note(15_000.0, 44_100), &mut out);
        assert!(loudness(&out, 15_000.0, 48_000.0) > 0.9);
        assert!(loudness(&out, 44_100.0 - 15_000.0 - 10_000.0, 48_000.0) < 0.002);
    }
}
