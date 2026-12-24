//! What the skier squares up to in the air.
//!
//! On the snow, "up" is square to the slope. In the air the slope below says
//! nothing: over a cliff band it swings from one moment to the next. A skier
//! stands up straight in a long flight and turns to the slope they will really
//! come down on shortly before they get there.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::math::{G, acos, clamp, fmax, fmin, lerp, smoothstep, sqrt};
use crate::terrain::Terrain;

/// Ticks between two looks at the landing.
const LOOK: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlightTuning {
    /// Height of both boots over the ground at which the skier is flying, m.
    pub clear: f64,
    /// Time in the air over which the skier stands up straight, s.
    pub upright: [f64; 2],
    /// Time left at which they start to turn to the landing, and are square to
    /// it, s.
    pub square: [f64; 2],
    /// Fastest they turn over, rad/s.
    pub tip: f64,
    /// Forward bend of the upper body in a long flight, rad.
    pub bend: f64,
    /// Leg length to reach for the landing with, m.
    pub reach: f64,
    /// How far off the path the stick points the skis just before landing and in
    /// a long flight, rad.
    pub style: [f64; 2],
    /// How quickly the skis swing there, 1/s, and at most how fast, rad/s.
    pub swing: [f64; 2],
}

impl Default for FlightTuning {
    fn default() -> Self {
        Self {
            clear: 0.15,
            upright: [0.1, 0.9],
            square: [0.7, 0.25],
            tip: 1.8,
            bend: 0.25,
            reach: 0.86,
            style: [0.06, 0.22],
            swing: [6.0, 1.4],
        }
    }
}

/// One stretch of time off the snow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Flight {
    /// Time in the air so far, s.
    pub air: f64,
    /// Time left until the skis touch, s.
    pub left: f64,
    /// Which way was up at takeoff.
    from: DVec3,
    /// Slope of the ground around the landing.
    landing: DVec3,
    look: u32,
}

impl Flight {
    /// Back on the snow, or not off it yet.
    pub fn end(&mut self) {
        *self = Self::default();
    }

    /// Which way the skier should take for up now. `up` is what they took for it
    /// last tick, `at` and `v` are the place and speed of the feet and `pull` is
    /// gravity and air drag, m/s².
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        t: &FlightTuning,
        terrain: &dyn Terrain,
        up: DVec3,
        at: DVec3,
        v: DVec3,
        pull: DVec3,
        dt: f64,
    ) -> DVec3 {
        if self.air == 0.0 {
            self.from = up;
        }
        self.air += dt;
        self.left = fmax(self.left - dt, 0.0);
        if self.look == 0 {
            self.look = LOOK;
            self.left = time_to_ground(terrain, at, v, pull);
            self.landing = slope_around(
                terrain,
                at + v * self.left + pull * (0.5 * self.left * self.left),
                v,
            );
        }
        self.look -= 1;
        let straight = smoothstep(t.upright[0], t.upright[1], self.air);
        let square = self.square(t);
        let to = self
            .from
            .lerp(DVec3::Y, straight)
            .lerp(self.landing, square);
        turned(up, to.normalize_or(up), t.tip * dt, dt / 0.05)
    }

    /// How far the skier has turned to the landing, 0 to 1.
    fn square(&self, t: &FlightTuning) -> f64 {
        1.0 - smoothstep(t.square[1], t.square[0], self.left)
    }

    /// How much this is a long flight with nothing to do yet, 0 to 1.
    pub fn calm(&self, t: &FlightTuning) -> f64 {
        smoothstep(t.upright[0], t.upright[1], self.air) * (1.0 - self.square(t))
    }

    /// How fast to swing the skis round, rad/s to the right. Nothing turns the
    /// path in the air, so skis that turned with the stick would land across it
    /// and throw the skier over them. Point them along it, a little into the
    /// turn to come.
    pub fn swing(&self, t: &FlightTuning, stick: f64, skid: f64) -> f64 {
        let [quick, most] = t.swing;
        let aside = stick * lerp(t.style[0], t.style[1], self.calm(t));
        clamp(quick * (aside - skid), -most, most)
    }
}

/// `from` turned toward `to`, both of length 1, by at most `most`, and by no more
/// than a share of what is left, so that it does not stop with a jolt.
fn turned(from: DVec3, to: DVec3, most: f64, share: f64) -> DVec3 {
    let angle = acos(clamp(from.dot(to), -1.0, 1.0));
    let step = fmin(most, share * angle);
    if angle < 1e-6 {
        return to;
    }
    from.lerp(to, fmin(step / angle, 1.0)).normalize()
}

/// How long until something at `at` with speed `v` falls onto the ground, s.
fn time_to_ground(terrain: &dyn Terrain, at: DVec3, v: DVec3, pull: DVec3) -> f64 {
    let mut t = 0.0;
    for _ in 0..60 {
        let p = at + v * t + pull * (0.5 * t * t);
        let gap = p.y - terrain.surface(p.x, p.z).height;
        if gap < 0.05 || t > 12.0 {
            break;
        }
        // No ground rises faster than about 60 degrees for long.
        let speed = (v + pull * t).length();
        let soon = gap / (1.5 * speed + 2.0);
        // Falling from a standstill takes longer than that looks.
        t += fmax(fmin(soon, sqrt(2.0 * gap / G)), 0.004);
    }
    t
}

/// Average slope of the few metres of ground a landing takes.
fn slope_around(terrain: &dyn Terrain, at: DVec3, v: DVec3) -> DVec3 {
    let along = v.with_y(0.0).normalize_or(DVec3::Z);
    let across = DVec3::Y.cross(along);
    let mut sum = DVec3::ZERO;
    for (ahead, aside) in [(0.0, 0.0), (3.0, 0.0), (7.0, 0.0), (3.0, 2.0), (3.0, -2.0)] {
        let p = at + along * ahead + across * aside;
        sum += terrain.surface(p.x, p.z).normal();
    }
    sum.normalize_or(DVec3::Y)
}
