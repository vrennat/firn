//! Air under water. A bubble rings at a pitch that belongs to its size, the
//! small ones high and short, the big ones low and long, and one that closes just
//! below the surface rises in pitch while it rings.
use crate::audio::dsp::pan_gains;
use std::f32::consts::TAU;

/// Pitch times radius for a bubble of air in water, Hz m.
const MINNAERT: f32 = 3.26;
/// Samples between two looks at a pitch that rises.
const STEP: u8 = 32;
const MOST: usize = 72;

#[derive(Clone, Copy, Default)]
struct Bubble {
    at: [f32; 2],
    turn: [f32; 2],
    decay: f32,
    hz: f32,
    rise: f32,
    swell: f32,
    pan: (f32, f32),
    count: u8,
}

pub(super) struct Bubbles {
    all: [Bubble; MOST],
    live: usize,
    dt: f32,
}

impl Bubbles {
    pub fn new(sr: f32) -> Self {
        Self {
            all: [Bubble::default(); MOST],
            live: 0,
            dt: 1. / sr,
        }
    }

    pub fn clear(&mut self) {
        self.live = 0;
    }

    pub fn quiet(&self) -> bool {
        self.live == 0
    }

    /// A bubble of this radius, m. `near` is 1 just below the surface and 0 deep
    /// down. One more than there is room for is not heard among the others.
    pub fn add(&mut self, radius: f32, near: f32, level: f32, pan: f32) {
        let hz = MINNAERT / radius;
        if self.live == MOST || hz * self.dt > 0.3 {
            return;
        }
        // Heat and sound take the energy out of a small one sooner.
        let damping = 0.13 / radius + 0.0072 * radius.powf(-1.5);
        self.all[self.live] = Bubble {
            at: [level, 0.],
            decay: (-damping * self.dt).exp(),
            hz,
            rise: 0.1 * near * damping * self.dt * f32::from(STEP),
            pan: pan_gains(pan),
            ..Bubble::default()
        };
        self.live += 1;
    }

    pub fn next(&mut self) -> (f32, f32) {
        let mut sum = (0., 0.);
        let mut i = 0;
        while i < self.live {
            let b = &mut self.all[i];
            if b.count == 0 {
                let (sin, cos) = (TAU * b.hz * self.dt).sin_cos();
                b.turn = [cos * b.decay, sin * b.decay];
                b.hz = (b.hz * (1. + b.rise)).min(0.3 / self.dt);
                b.count = STEP;
            }
            b.count -= 1;
            let ([x, y], [c, s]) = (b.at, b.turn);
            b.at = [x * c - y * s, x * s + y * c];
            // Not all at once, so that none of them clicks.
            b.swell += (1. - b.swell) * 900. * self.dt;
            let out = b.at[1] * b.swell;
            sum.0 += out * b.pan.0;
            sum.1 += out * b.pan.1;
            if b.at[0].abs() + b.at[1].abs() < 2e-5 {
                self.live -= 1;
                self.all[i] = self.all[self.live];
            } else {
                i += 1;
            }
        }
        sum
    }
}
