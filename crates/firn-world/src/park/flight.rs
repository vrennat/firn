//! The skier as a point: how fast a slope makes them, how they fly off a lip,
//! and the landing that lets every speed come down equally softly.
//!
//! The landing follows the "equivalent fall height" idea from published work on
//! safer park jumps (Hubbard 2009; Levy, Hubbard, McNeil and Swedberg 2015,
//! doi 10.1007/s12283-015-0182-6; Petrone, Cognolato, McNeil and Hubbard 2017,
//! doi 10.1007/s12283-017-0253-y). Only the speed into the snow hurts. A landing
//! that everywhere meets the path of the skier who comes down there at the same
//! small angle feels like stepping off a kerb of one height, however fast they
//! were going.

use firn_sim::math::{
    G, asin, atan2, cos, exp, fmax, fmin, hypot, lerp, sin, smoothstep, sqrt, tan,
};
use firn_sim::ski::{SkiPreset, SkiShape, SolverTuning};
use firn_sim::skier::{Skier, SkierTuning};

/// Spacing of the points of a landing, m.
pub const STEP: f64 = 0.25;
/// Seconds between points of a flight.
const DT: f64 = 0.01;
/// Steepest landing worth building, slope as rise over run.
const STEEPEST: f64 = -0.87;

/// What slows a gliding skier down.
#[derive(Clone, Copy, Debug)]
pub struct Glider {
    /// Friction of the snow, as a share of the load.
    pub friction: f64,
    /// Share of the speed lost to the air per metre.
    pub drag: f64,
}

impl Glider {
    /// The skier of the game, upright, with nobody touching the controls, on
    /// snow of this friction, `height` metres above the sea.
    pub fn skier(friction: f64, height: f64) -> Self {
        let tune = SkierTuning::default();
        let area = tune.drag_area[0];
        let shape = SkiShape::preset(SkiPreset::AllMountain);
        let mass = Skier::new(&shape, tune, &SolverTuning::default()).mass();
        Self {
            friction,
            // The air of `Skier::step`.
            drag: 0.5 * 1.225 * exp(-height / 9000.0) * area / mass,
        }
    }

    /// Speed after `step` metres of snow that climbs at `angle` and bends upward
    /// by `bend` radians per metre.
    pub fn glide(&self, speed: f64, angle: f64, bend: f64, step: f64) -> f64 {
        let square = speed * speed;
        let load = fmax(G * cos(angle) + square * bend, 0.0);
        let pull = -G * sin(angle) - self.friction * load - self.drag * square;
        sqrt(fmax(square + 2.0 * pull * step, 0.25))
    }

    /// The path of a skier who leaves the origin at `speed`, climbing at `angle`.
    pub fn fly(&self, speed: f64, angle: f64) -> impl Iterator<Item = Flying> + use<> {
        let drag = self.drag;
        let start = Flying {
            time: 0.0,
            at: [0.0; 2],
            velocity: [speed * cos(angle), speed * sin(angle)],
        };
        core::iter::successors(Some(start), move |now| {
            let slow = |[u, v]: [f64; 2]| {
                let k = drag * sqrt(u * u + v * v);
                [-k * u, -G - k * v]
            };
            let [u, v] = now.velocity;
            let a = slow([u, v]);
            let [p, q] = slow([u + 0.5 * DT * a[0], v + 0.5 * DT * a[1]]);
            let velocity = [u + DT * p, v + DT * q];
            Some(Flying {
                time: now.time + DT,
                at: [
                    now.at[0] + 0.5 * DT * (u + velocity[0]),
                    now.at[1] + 0.5 * DT * (v + velocity[1]),
                ],
                velocity,
            })
        })
    }

    /// The moment a flight is `x` metres out.
    pub fn at(&self, speed: f64, angle: f64, x: f64) -> Flying {
        let mut last = None;
        for now in self.fly(speed, angle).take(1200) {
            if now.at[0] >= x {
                return last.map_or(now, |last: Flying| last.towards(&now, x));
            }
            last = Some(now);
        }
        last.expect("a flight")
    }

    /// The one flight at `angle` that passes through a point past the lip, and
    /// the speed it left at. Faster skiers pass higher.
    pub fn through(&self, angle: f64, [x, y]: [f64; 2]) -> (f64, Flying) {
        let (mut slow, mut fast) = (0.5, 80.0);
        for _ in 0..34 {
            let speed = 0.5 * (slow + fast);
            if self.at(speed, angle, x).at[1] < y {
                slow = speed;
            } else {
                fast = speed;
            }
        }
        (fast, self.at(fast, angle, x))
    }
}

/// A point of a flight, metres and m/s, along and up.
#[derive(Clone, Copy, Debug)]
pub struct Flying {
    pub time: f64,
    pub at: [f64; 2],
    pub velocity: [f64; 2],
}

impl Flying {
    fn towards(&self, next: &Self, x: f64) -> Self {
        let t = (x - self.at[0]) / fmax(next.at[0] - self.at[0], 1.0e-9);
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let both = |a: [f64; 2], b: [f64; 2]| [mix(a[0], b[0]), mix(a[1], b[1])];
        Self {
            time: mix(self.time, next.time),
            at: both(self.at, next.at),
            velocity: both(self.velocity, next.velocity),
        }
    }
    pub fn speed(&self) -> f64 {
        hypot(self.velocity[0], self.velocity[1])
    }
    /// Radians above level.
    pub fn angle(&self) -> f64 {
        atan2(self.velocity[1], self.velocity[0])
    }
}

/// Speed into the snow from a fall of `height` metres onto the flat.
pub fn impact(height: f64) -> f64 {
    sqrt(2.0 * G * height)
}

/// Ground to come down on, in metres from the lip.
#[derive(Clone, Debug)]
pub struct Landing {
    /// Where the skier of the design speed touches down.
    pub sweet: Flying,
    /// Distance of the first point, a whole number of steps, and the heights
    /// from there on, one a step.
    pub from: usize,
    pub heights: Vec<f64>,
}

impl Landing {
    /// Shapes the ground under every flight that leaves at `angle`, from the one
    /// at the first share of `speed` to the one at the last. At `speed` itself
    /// the skier is in the air for `air` seconds. Everyone up to the second share
    /// lands as softly as from `soft` metres onto the flat. Beyond it the ground
    /// levels out, down to as soft as `late` metres for the last one. Nowhere is
    /// it steeper than `STEEPEST`, so the end of a very big one is harder.
    pub fn shape(
        glider: &Glider,
        speed: f64,
        angle: f64,
        air: f64,
        [soft, late]: [f64; 2],
        range: [f64; 3],
    ) -> Self {
        let sweet = glider
            .fly(speed, angle)
            .find(|p| p.time >= air)
            .expect("a flight");
        // How steep the ground is where it passes through a point, and how
        // fast the skier who lands there left the lip.
        let slope = |at: [f64; 2]| {
            let (left, there) = glider.through(angle, at);
            let over = smoothstep(range[1], range[2], left / speed);
            let fall = impact(lerp(soft, fmax(late, soft), over));
            let meet = asin(fmin(fall / there.speed(), 0.8));
            (fmax(tan(there.angle() + meet), STEEPEST), left)
        };
        let step = |[x, y]: [f64; 2], by: f64| {
            let (first, _) = slope([x, y]);
            let (middle, left) = slope([x + 0.5 * by, y + 0.5 * by * first]);
            ([x + by, y + by * middle], left)
        };
        let post = (sweet.at[0] / STEP) as usize;
        let mut back = Vec::new();
        let (mut at, mut left) = step(sweet.at, post as f64 * STEP - sweet.at[0]);
        let first = at;
        while left > range[0] * speed && at[0] > 2.0 * STEP {
            back.push(at[1]);
            (at, left) = step(at, -STEP);
        }
        let from = post + 1 - back.len();
        back.reverse();
        let mut heights = back;
        (at, left) = step(first, STEP);
        while left < range[2] * speed && heights.len() < 1000 {
            heights.push(at[1]);
            (at, left) = step(at, STEP);
        }
        Self {
            sweet,
            from,
            heights,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_speed_lands_as_softly() {
        let glider = Glider::skier(0.04, 1700.0);
        for (speed, lip, air, soft) in [(9.0, 0.05, 0.55, 0.4), (19.0, 0.2, 1.6, 0.8)] {
            let range = [0.83, 1.2, 1.4];
            let landing = Landing::shape(&glider, speed, lip, air, [soft, 1.7], range);
            for (i, pair) in landing.heights.windows(2).enumerate() {
                let x = (landing.from + i) as f64 * STEP;
                let slope = (pair[1] - pair[0]) / STEP;
                let middle = [x + 0.5 * STEP, 0.5 * (pair[0] + pair[1])];
                let (left, there) = glider.through(lip, middle);
                let [u, v] = there.velocity;
                let into = (u * slope - v) / (1.0 + slope * slope).sqrt();
                let height = into * into / (2.0 * G);
                if left < 1.19 * speed {
                    assert!((height - soft).abs() < 0.03, "{height} m at {x} m");
                }
                // Far out the biggest flights would need steeper ground than any.
                if slope > STEEPEST + 1.0e-6 {
                    assert!((soft - 0.03..1.73).contains(&height), "{height} m at {x} m");
                }
            }
            let reach = landing.sweet.at[0] / STEP;
            assert!((landing.from as f64) < 0.8 * reach);
            assert!((landing.from + landing.heights.len()) as f64 > 1.7 * reach);
        }
    }

    #[test]
    fn a_glide_settles_at_the_speed_where_drag_holds_the_slope() {
        let glider = Glider::skier(0.04, 1700.0);
        let angle = -10.0_f64.to_radians();
        let mut speed = 3.0;
        for _ in 0..2000 {
            speed = glider.glide(speed, angle, 0.0, 0.5);
        }
        let pull = G * (-sin(angle) - glider.friction * cos(angle));
        assert!((glider.drag * speed * speed - pull).abs() < 1.0e-3);
    }
}
