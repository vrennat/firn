//! The camera of a long flight. It eases back and lower, so that the ground falls
//! away, looks down the path to where the skier comes down, and closes in again
//! with the landing. On a hop it stays where it is.

use crate::fall::touchdown;
use firn_sim::{
    math::{lerp, smoothstep},
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// How the views change in the air. Every view takes its own share, `Rig::aloft`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    /// Flights from this to that long, s: from one that the camera only follows to
    /// one with everything below.
    pub from: [f64; 2],
    /// How long it takes to ease out there, s, and to come back after the landing.
    pub ease: [f64; 2],
    /// Farther behind and lower than on the snow, m.
    pub back: f64,
    pub down: f64,
    /// Looks further down, degrees, and wider, degrees.
    pub tilt: f64,
    pub wide: f64,
    /// Share of the way from the path to the landing that it looks, early and late,
    /// and the steepest it looks down, degrees.
    pub toward: [f64; 2],
    pub steepest: f64,
    /// The skier may leave its height by this much, m, so that he is seen to
    /// rise and to drop.
    pub slack: f64,
}

/// How far ahead the end of a flight is looked for, s.
const FORESEE: f64 = 8.;

/// The flight as the camera takes it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    time: f64,
    /// All of it, s, as far as can be told.
    whole: f64,
    pull: DVec3,
    last: DVec3,
    /// Share of the change it has taken on, 0 to 1, and how fast that changes.
    share: f64,
    rate: f64,
    /// Which way to look, up from level, rad.
    pitch: f64,
}

impl Flight {
    pub fn step(&mut self, c: &Tuning, s: &Snapshot, terrain: &dyn Terrain, dt: f64) {
        let off = s.mode == SkierMode::Airborne;
        let change = (s.velocity - self.last) / dt.max(1e-4);
        self.last = s.velocity;
        let mut to = 0.;
        if off {
            if self.time == 0. {
                self.pull = DVec3::NEG_Y * 9.81;
                self.whole = 0.;
            }
            self.time += dt;
            if change.length() < 40. {
                self.pull += (change - self.pull) * (1. - (-dt / 0.2).exp());
            }
            let skis = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
            let ground = |x, z| terrain.height(x, z);
            let end = touchdown(skis, s.velocity, self.pull, &ground, FORESEE);
            let left = end.map_or(FORESEE, |e| e.secs);
            let whole = self.time + left;
            if self.whole == 0. {
                self.whole = whole;
            }
            self.whole += (whole - self.whole) * (1. - (-dt / 0.15).exp());
            to = smoothstep(c.from[0], c.from[1], self.whole);
            let down = |v: DVec3| v.y.atan2(v.x.hypot(v.z).max(0.5));
            let path = down(s.velocity);
            let place = end.map_or(path, |e| {
                // Close to the snow the way there and the path are the same.
                let far = smoothstep(0.1, 0.5, e.secs);
                lerp(path, down(e.place - skis), far)
            });
            let far = (self.time / self.whole.max(0.1)).min(1.);
            let share = lerp(c.toward[0], c.toward[1], smoothstep(0.1, 0.7, far));
            self.pitch = lerp(path, place, share).max(-c.steepest.to_radians());
        } else {
            self.time = 0.;
        }
        // A spring without a swing: no jerk when it starts, none when it ends.
        let w = 3.4 / c.ease[usize::from(!off)].max(0.05);
        let b = self.rate + w * (self.share - to);
        let e = (-w * dt).exp();
        self.share = to + (self.share - to + b * dt) * e;
        self.rate = (self.rate - b * w * dt) * e;
    }

    /// How much of the change a view that takes `aloft` of it shows now.
    pub fn share(&self, aloft: f64) -> f64 {
        self.share.clamp(0., 1.) * aloft
    }

    /// Which way to look in the air for a view that would look `usual`, rad.
    pub fn pitch(&self, usual: f64, aloft: f64) -> f64 {
        lerp(usual, self.pitch, self.share(aloft))
    }
}
