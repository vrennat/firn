//! Plays a song at the rate of the sound device. A straight line between two
//! samples folds the treble back as tones that are not in the music.
use std::f64::consts::PI;

/// Samples on either side of the one played.
const HALF: usize = 16;
const TAPS: usize = 2 * HALF;
/// Places between two samples at which the curve is worked out beforehand.
const PHASES: usize = 512;

pub(super) struct Resampler {
    song: u32,
    device: u32,
    curves: Box<[[f32; TAPS]]>,
}

impl Resampler {
    pub fn new(song: u32, device: u32) -> Self {
        let mut new = Self {
            song: device,
            device,
            curves: vec![[0.; TAPS]; PHASES + 1].into(),
        };
        new.tune(song);
        new
    }

    /// Turns to a song of another rate. Does nothing if the rate is the same,
    /// and never allocates, so the sound callback can call it.
    pub fn tune(&mut self, song: u32) {
        if song == self.song {
            return;
        }
        self.song = song;
        let device = self.device;
        if song == device {
            return;
        }
        // Above half the lower rate there is nothing to keep.
        let cut = 0.94 * (f64::from(device.max(1)) / f64::from(song.max(1))).min(1.);
        for (phase, curve) in self.curves.iter_mut().enumerate() {
            let past = phase as f64 / PHASES as f64;
            let taps: [f64; TAPS] = std::array::from_fn(|i| {
                let x = i as f64 - (HALF - 1) as f64 - past;
                let u = x / HALF as f64;
                let window = 0.42 + 0.5 * (PI * u).cos() + 0.08 * (2. * PI * u).cos();
                let wave = if x.abs() < 1e-9 {
                    cut
                } else {
                    (PI * cut * x).sin() / (PI * x)
                };
                if u.abs() < 1. { wave * window } else { 0. }
            });
            // The same loudness at every place.
            let sum: f64 = taps.iter().sum();
            *curve = taps.map(|t| (t / sum) as f32);
        }
    }

    /// The song at this place, counted in its own samples. Holds the first
    /// and the last sample beyond the ends.
    pub fn at(&self, song: &[[i16; 2]], place: f64) -> [f32; 2] {
        let Some(last) = song.len().checked_sub(1) else {
            return [0.; 2];
        };
        if self.song == self.device {
            return song[(place.round() as usize).min(last)].map(f32::from);
        }
        let i = place as usize;
        let phase = (place - i as f64) * PHASES as f64;
        let p = (phase as usize).min(PHASES - 1);
        let blend = (phase - p as f64) as f32;
        let mut out = [0.; 2];
        for (tap, (a, b)) in self.curves[p].iter().zip(&self.curves[p + 1]).enumerate() {
            let weight = a + (b - a) * blend;
            let frame = song[(i + tap).saturating_sub(HALF - 1).min(last)];
            out[0] += weight * f32::from(frame[0]);
            out[1] += weight * f32::from(frame[1]);
        }
        out
    }
}

/// How far everything that is not the note lies under it, in decibels.
#[cfg(test)]
pub(super) fn purity(heard: &[f32], hz: f64, rate: u32) -> f64 {
    let n = heard.len() as f64;
    let turn = |i: usize| (2. * PI * hz * i as f64 / f64::from(rate)).sin_cos();
    let (mut a, mut b) = (0., 0.);
    for (i, &x) in heard.iter().enumerate() {
        let (s, c) = turn(i);
        a += 2. * f64::from(x) * s / n;
        b += 2. * f64::from(x) * c / n;
    }
    let rest = heard.iter().enumerate().map(|(i, &x)| {
        let (s, c) = turn(i);
        (f64::from(x) - a * s - b * c).powi(2)
    });
    10. * (0.5 * (a * a + b * b) / (rest.sum::<f64>() / n).max(1e-20)).log10()
}

/// One second of a pure note.
#[cfg(test)]
pub(super) fn note(hz: f64, rate: u32) -> Vec<[i16; 2]> {
    (0..rate)
        .map(|i| (2. * PI * hz * f64::from(i) / f64::from(rate)).sin())
        .map(|x| [(16_000. * x) as i16; 2])
        .collect()
}
