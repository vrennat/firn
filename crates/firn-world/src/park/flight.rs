//! The skier as a point: how fast a slope makes them, how they fly off a lip,
//! and the landing that lets everybody come down softly, whether they glide in
//! or tuck, and whether they pop or not.
//!
//! The landing follows the "equivalent fall height" idea from published work on
//! safer park jumps (Hubbard 2009; Levy, Hubbard, McNeil and Swedberg 2015,
//! doi 10.1007/s12283-015-0182-6; Petrone, Cognolato, McNeil and Hubbard 2017,
//! doi 10.1007/s12283-017-0253-y). Only the speed into the snow hurts. A landing
//! that everywhere meets the path of the skier who comes down there at the same
//! small angle feels like stepping off a kerb of one height, however fast they
//! were going.

use firn_sim::math::{
    G, asin, atan2, clamp, cos, exp, fabs, fmax, fmin, hypot, lerp, sin, smoothstep, sqrt, tan,
};
use firn_sim::ski::{SkiPreset, SkiShape, SolverTuning};
use firn_sim::skier::{Skier, SkierTuning};

/// Spacing of the points of a landing, m.
pub const STEP: f64 = 0.25;
/// Seconds between points of a flight.
const DT: f64 = 0.01;
/// Steepest landing worth building, slope as rise over run.
const STEEPEST: f64 = -0.87;
/// What a full pop adds to the climb at the lip, m/s.
pub const POP: f64 = 2.7;

/// What slows a gliding skier down.
#[derive(Clone, Copy, Debug)]
pub struct Glider {
    /// Friction of the snow, as a share of the load.
    pub friction: f64,
    /// Share of the speed lost to the air per metre.
    pub drag: f64,
}

impl Glider {
    /// The skier of the game, upright with nobody touching the controls or in a
    /// `tuck`, on snow of this friction, `height` metres above the sea.
    pub fn skier(friction: f64, height: f64, tuck: bool) -> Self {
        let tune = SkierTuning::default();
        let area = tune.drag_area[usize::from(tuck)];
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
}

/// Everybody who comes in for a jump: from one who only glides to one in a full tuck.
#[derive(Clone, Copy, Debug)]
pub struct Crowd {
    pub gliders: [Glider; 2],
    /// Speed of the two at the lip, m/s.
    pub speeds: [f64; 2],
}

impl Crowd {
    /// Whoever leaves the lip at this speed. The faster they are, the lower they tuck.
    fn who(&self, speed: f64) -> Glider {
        let ([glide, tuck], [slow, fast]) = (self.gliders, self.speeds);
        let low = clamp((speed - slow) / fmax(fast - slow, 0.1), 0.0, 1.0);
        Glider {
            drag: lerp(glide.drag, tuck.drag, low),
            ..glide
        }
    }

    /// The one flight at `angle` that passes through a point past the lip, and
    /// the speed it left at. Faster skiers pass higher. `near` is a first guess.
    fn through(&self, angle: f64, [x, y]: [f64; 2], near: f64) -> (f64, Flying) {
        let mut speed = near;
        for _ in 0..40 {
            let there = self.who(speed).at(speed, angle, x);
            let miss = y - there.at[1];
            if fabs(miss) < 1.0e-6 {
                return (speed, there);
            }
            // How much higher a little more speed passes, but for the air.
            let gain = G * x * x / (speed.powi(3) * cos(angle).powi(2));
            speed = clamp(speed + miss / gain, 0.7 * speed, 1.4 * speed);
        }
        (speed, self.who(speed).at(speed, angle, x))
    }

    /// One in a tuck and a little faster than the rest, after a full pop at a lip of
    /// `angle`.
    fn highest(&self, angle: f64) -> impl Iterator<Item = Flying> + use<> {
        let speed = 1.05 * self.speeds[1];
        let [u, v] = [speed * cos(angle), speed * sin(angle) + POP];
        self.gliders[1].fly(hypot(u, v), atan2(v, u))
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
    /// Shapes the ground under every flight that leaves at `angle`. The skier who
    /// glides in is in the air for `air` seconds and lands as softly as from `soft`
    /// metres onto the flat. It gets firmer up to `late` metres for the one in a tuck,
    /// or a fifth faster than the glide, whichever is more. Without that a little more
    /// speed would carry very far. The ground begins where somebody at the share `slow`
    /// of the glider's speed comes down, and goes on until a while after the last one,
    /// who tucks and pops. Nowhere is it steeper than `STEEPEST`.
    pub fn shape(crowd: &Crowd, angle: f64, air: f64, [soft, late]: [f64; 2], slow: f64) -> Self {
        let [speed, fast] = crowd.speeds;
        let sweet = crowd.gliders[0]
            .fly(speed, angle)
            .find(|p| p.time >= air)
            .expect("a flight");
        // How steep the ground is where it passes through a point, and how
        // fast the skier who lands there left the lip.
        let slope = |at: [f64; 2], near: f64| {
            let (left, there) = crowd.through(angle, at, near);
            let over = smoothstep(speed, fmax(fast, 1.2 * speed), left);
            let fall = impact(lerp(soft, fmax(late, soft), over));
            let meet = asin(fmin(fall / there.speed(), 0.8));
            (fmax(tan(there.angle() + meet), STEEPEST), left)
        };
        let step = |[x, y]: [f64; 2], by: f64, near: f64| {
            let (first, near) = slope([x, y], near);
            let (middle, left) = slope([x + 0.5 * by, y + 0.5 * by * first], near);
            ([x + by, y + by * middle], left)
        };
        let post = (sweet.at[0] / STEP) as usize;
        let mut back = Vec::new();
        let (mut at, mut left) = step(sweet.at, post as f64 * STEP - sweet.at[0], speed);
        let first = at;
        while left > slow * speed && at[0] > 2.0 * STEP {
            back.push(at[1]);
            (at, left) = step(at, -STEP, left);
        }
        let from = post + 1 - back.len();
        back.reverse();
        let mut heights = back;
        (at, left) = step(first, STEP, speed);
        let mut last = crowd.highest(angle).take(1500).peekable();
        let mut end = 300.0;
        while at[0] < end {
            heights.push(at[1]);
            while last.next_if(|p| p.at[0] < at[0]).is_some() {}
            if end == 300.0 && last.peek().is_none_or(|p| p.at[1] < at[1]) {
                end = 1.02 * at[0] + 3.0;
            }
            (at, left) = step(at, STEP, left);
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
    fn a_glide_settles_at_the_speed_where_drag_holds_the_slope() {
        let glider = Glider::skier(0.04, 1700.0, false);
        let angle = -10.0_f64.to_radians();
        let mut speed = 3.0;
        for _ in 0..2000 {
            speed = glider.glide(speed, angle, 0.0, 0.5);
        }
        let pull = G * (-sin(angle) - glider.friction * cos(angle));
        assert!((glider.drag * speed * speed - pull).abs() < 1.0e-3);
    }
}
