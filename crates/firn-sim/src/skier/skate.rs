//! Skating: one leg pushes off to its side, the left and the right in turn.
//! The leading end points out and the ski stands on its inside edge. The
//! body goes over the other one, and at the end of the push the foot is lifted and
//! brought back under the body.

use core::f64::consts::PI;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::math::{atan2, clamp, exp, fmax, fmin, lerp, sin, smoothstep};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkateTuning {
    /// How far the foot goes out, and how high it is lifted on the way back, m.
    pub out: f64,
    pub lift: f64,
    /// How far the body goes over to the other foot, m.
    pub sway: f64,
    /// The most a ski points outward and rolls onto its inside edge, rad.
    pub toe: f64,
    pub roll: f64,
    /// Sinkage from which skis are too deep in the snow for it, and where it ends, m.
    pub deep: [f64; 2],
    /// The same for the slope down and up along the skis, as a sine.
    pub down: [f64; 2],
    pub up: [f64; 2],
    /// The same for the hill itself, whichever way the skis point: what its normal
    /// lacks of straight up.
    pub steep: [f64; 2],
    /// The same for the edge angle of a turn, rad.
    pub edge: [f64; 2],
}

impl Default for SkateTuning {
    fn default() -> Self {
        Self {
            out: 0.34,
            lift: 0.07,
            sway: 0.08,
            toe: 0.45,
            roll: 0.35,
            deep: [0.02, 0.12],
            down: [0.15, 0.22],
            up: [0.02, 0.26],
            steep: [0.02, 0.05],
            edge: [0.15, 0.35],
        }
    }
}

/// Where one foot should be, as seen from where it stands otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// To its own side, back and up, m, and how fast, m/s.
    pub at: DVec3,
    pub speed: DVec3,
    /// How far the ski points outward, rad, and how fast that changes, rad/s.
    pub toe: f64,
    pub toe_rate: f64,
    /// Onto the inside edge, rad.
    pub roll: f64,
    /// Share of its load that the other foot takes over.
    pub light: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Skate {
    /// The foot that pushes: 0 is the left one.
    pub foot: usize,
    /// How much of it there is, 0 to 1, and how much there should be.
    pub share: f64,
    goal: f64,
    /// Seconds into the stroke.
    at: f64,
    pub steps: [Step; 2],
    /// The body to the right of its usual place, m, and how fast, m/s.
    pub sway: f64,
    pub sway_rate: f64,
}

impl Skate {
    /// The other foot is next.
    pub fn begin(&mut self) {
        self.foot = 1 - self.foot;
        self.goal = 1.0;
    }

    /// `stroke` is the time since the foot started to push. A negative
    /// speed means skating tails first. The inside edge stays loaded,
    /// but it is the tip that trails and the heel that opens out.
    pub fn step(
        &mut self,
        t: &SkateTuning,
        stroke: Option<f64>,
        fits: f64,
        [push, every]: [f64; 2],
        speed: f64,
        dt: f64,
    ) {
        self.goal = stroke.map_or(0.0, |_| fmin(self.goal, fits));
        self.share += (self.goal - self.share) * (1.0 - exp(-dt / 0.12));
        if self.share < 1e-3 && self.goal == 0.0 {
            *self = Self {
                foot: self.foot,
                ..Self::default()
            };
            return;
        }
        self.at = stroke.unwrap_or(self.at);
        let at = self.at;
        let share = self.share;
        let old = *self;
        // Out while the ski runs along the way it points, then back through the air.
        let direction = if speed.is_sign_negative() { -1. } else { 1. };
        let away = smoothstep(0.06, push, at);
        let home = smoothstep(push, every - 0.03, at);
        let lifted = clamp((at - push) / (every - push - 0.03), 0.0, 1.0);
        let near = 0.04 * at / every;
        let steps = [
            Step {
                at: DVec3::new(
                    lerp(lerp(0.04, t.out, away), 0.0, home),
                    direction * 0.10 * away * (1.0 - home),
                    t.lift * sin(PI * lifted),
                ),
                roll: t.roll * away * (1.0 - smoothstep(0.0, 0.4, lifted)),
                light: smoothstep(0.7 * push, push, at) * (1.0 - smoothstep(0.85, 1.0, lifted)),
                ..Step::default()
            },
            Step {
                at: DVec3::new(near, 0.0, 0.0),
                ..Step::default()
            },
        ];
        for (k, to) in steps.into_iter().enumerate() {
            let i = if k == 0 { self.foot } else { 1 - self.foot };
            let step = &mut self.steps[i];
            let was = *step;
            *step = to;
            step.at *= share;
            step.roll *= share;
            step.light *= share;
            step.speed = (step.at - was.at) / dt;
            // A ski that points where it goes does not scrape. The tail must not get
            // over the other one.
            let along = atan2(fmax(step.speed.x, 0.0), fmax(crate::math::fabs(speed), 0.5));
            let most = fmin(t.toe, 0.10 + 1.1 * fmax(step.at.x, 0.0));
            let toe = direction * fmin(along, most);
            step.toe = was.toe + (toe - was.toe) * (1.0 - exp(-dt / 0.04));
            step.toe_rate = (step.toe - was.toe) / dt;
        }
        let over = if self.foot == 0 { 1.0 } else { -1.0 };
        let to = over * t.sway * share * lerp(-1.0, 1.0, smoothstep(0.0, 0.9 * push, at));
        self.sway = old.sway + (to - old.sway) * (1.0 - exp(-dt / 0.04));
        self.sway_rate = (self.sway - old.sway) / dt;
    }

    /// The middle of the feet as they are, less where they would stand otherwise, and
    /// the same for how fast it moves. The body is where it should be over that.
    pub fn shifted(&self, right: DVec3, forward: DVec3, up: DVec3) -> [DVec3; 2] {
        let [l, r] = self.steps;
        let sum = |a: DVec3, b: DVec3, sway: f64| {
            right * (0.5 * (b.x - a.x) - sway) - forward * (0.5 * (a.y + b.y))
                + up * (0.5 * (a.z + b.z))
        };
        [
            sum(l.at, r.at, self.sway),
            sum(l.speed, r.speed, self.sway_rate),
        ]
    }

    /// Turns the forward direction of a ski back to where it would point otherwise.
    pub fn unturned(&self, i: usize, forward: DVec3, up: DVec3) -> DVec3 {
        let toe = self.steps[i].toe;
        if toe == 0.0 {
            return forward;
        }
        DQuat::from_axis_angle(up, if i == 0 { -toe } else { toe }) * forward
    }
}
