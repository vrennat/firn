//! Crouch and pop: legs that were bent and are let go throw the skier up.

use serde::{Deserialize, Serialize};

use crate::math::{fmax, fmin};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopTuning {
    /// The least a pop is worth, for a quick tap, and seconds of crouching to a full
    /// one.
    pub least: f64,
    pub fill: f64,
    /// Seconds the legs may push, how hard on top of the weight, g, and how fast the
    /// body leaves its feet after a full crouch, m/s.
    pub push: f64,
    pub strength: f64,
    pub speed: f64,
    /// A stick past the first is a crouch, and back inside the second lets it go.
    pub stick: [f64; 2],
}

impl Default for PopTuning {
    fn default() -> Self {
        Self {
            least: 0.55,
            fill: 0.35,
            push: 0.3,
            strength: 3.5,
            speed: 4.4,
            stick: [0.5, 0.3],
        }
    }
}

/// What the legs are asked to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Legs {
    /// 0 to 1, and quickly.
    pub extend: f64,
    pub crouch: f64,
    /// Of a pop, 0 when there is none.
    pub pop: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pop {
    /// What letting go now would be worth.
    loaded: f64,
    /// Of the pop under way, and seconds left of it.
    worth: f64,
    left: f64,
}

impl Pop {
    /// `body` is the right stick, up positive. A crouch counts only with something to
    /// push against.
    pub fn step(&mut self, t: &PopTuning, body: f64, grounded: bool, dt: f64) -> Legs {
        let crouch = fmax(-body, 0.0);
        self.left = fmax(self.left - dt, 0.0);
        if !grounded {
            self.loaded = 0.0;
        } else if crouch > t.stick[0] {
            let more = (1.0 - t.least) * dt / t.fill;
            self.loaded = fmin(fmax(self.loaded, t.least) + more, 1.0);
        } else if crouch < t.stick[1] && self.loaded > 0.0 {
            self.worth = self.loaded;
            self.left = t.push;
            self.loaded = 0.0;
        }
        let popping = if self.left > 0.0 { self.worth } else { 0.0 };
        Legs {
            extend: fmax(fmax(body, 0.0), popping),
            crouch: if popping > 0.0 { 0.0 } else { crouch },
            pop: popping,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: impl Fn(usize) -> f64, grounded: impl Fn(usize) -> bool) -> f64 {
        let (t, mut pop) = (PopTuning::default(), Pop::default());
        (0..1000)
            .map(|i| pop.step(&t, body(i), grounded(i), 1.0e-3).extend)
            .fold(0.0, fmax)
    }

    #[test]
    fn a_longer_crouch_pops_higher_and_a_tap_still_pops() {
        let crouch = |ms: usize| run(move |i| if i < ms { -1.0 } else { 0.0 }, |_| true);
        let (tap, full) = (crouch(60), crouch(500));
        assert!(tap > 0.5 && tap < 0.75, "{tap}");
        assert!((full - 1.0).abs() < 1e-9, "{full}");
    }

    #[test]
    fn a_crouch_held_does_nothing_and_none_starts_in_the_air() {
        assert_eq!(run(|_| -1.0, |_| true), 0.0);
        assert_eq!(run(|i| if i < 300 { -1.0 } else { 0.0 }, |_| false), 0.0);
        // Crouched on the snow, over the lip, let go in the air.
        assert_eq!(run(|i| if i < 300 { -1.0 } else { 0.0 }, |i| i < 200), 0.0);
    }
}
