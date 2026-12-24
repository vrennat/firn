//! A hidden hand that steadies the skier.
//!
//! The player chose this on 2026-12-23: a skier who feels good matters more than
//! one held up by muscles alone. It keeps the body at the lean the controller
//! plans, faces hips and chest where they belong and stops the skis whipping
//! round. It never pushes the skier along: what it does to the body it takes
//! back from the feet, so speed and line still come from the snow. Slower than
//! a walk it holds the skis still and steps them round, as a skier does with
//! poles and small steps, so nobody is left sliding backward up the hill.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use super::Drive;
use super::control::Sense;
use crate::math::{clamp, fmax, fmin, lerp, smoothstep};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteadyTuning {
    /// How firmly the body follows its planned sway over the feet, 1/s, and
    /// the hardest push, N: sideways, then fore and aft.
    pub side: [f64; 2],
    pub fore: [f64; 2],
    /// Most torque that turns the hips and the chest to where they should
    /// face, N·m.
    pub body: f64,
    /// Skis may point this far off the plan, rad, and turn this much faster or
    /// slower, rad/s, before the hand steps in.
    pub slack: [f64; 2],
    /// Torque on the skis past that, N·m per rad, per rad/s, and at most.
    pub skis: [f64; 3],
    /// Below the first speed, m/s, the skier is standing, above the second they
    /// ski.
    pub slow: [f64; 2],
    /// Stepping the skis round: how fast, rad/s, how firmly, N·m per rad/s, and
    /// the most torque, N·m.
    pub step: [f64; 3],
    /// Holding the skis from sliding backward: N per m/s, and at most.
    pub hold: [f64; 2],
}

impl Default for SteadyTuning {
    fn default() -> Self {
        Self {
            side: [30.0, 600.0],
            fore: [15.0, 400.0],
            body: 250.0,
            slack: [0.12, 0.4],
            skis: [400.0, 80.0, 200.0],
            slow: [1.5, 3.0],
            step: [1.2, 300.0, 300.0],
            hold: [900.0, 500.0],
        }
    }
}

/// What the hand does in one tick, world axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hand {
    /// Force on the body, N. The feet get the opposite.
    pub push: DVec3,
    /// Torque on the pelvis, the upper body and both skis together, N·m.
    pub pelvis: DVec3,
    pub upper: DVec3,
    pub skis: DVec3,
    /// Force on both feet together that stops them sliding backward, N. The only
    /// push from outside, and it only ever slows the skis.
    pub hold: DVec3,
}

/// Where the controller wants the body and the skis to go.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    /// Speed of the body over the feet, right and forward, m/s.
    pub sway: [f64; 2],
    /// Torque on the upper body, N·m.
    pub upper: DVec3,
    /// Ski heading off the path, rad, and turn rate, rad/s.
    pub skid: f64,
    pub yaw_rate: f64,
    /// The stick, -1 to 1.
    pub turn: f64,
}

/// `given` is the torque the muscles already put on the pelvis and the upper
/// body, and `mass` is that of both.
pub fn steady(t: &SteadyTuning, f: &Sense, drive: &Drive, given: [DVec3; 2], mass: f64) -> Hand {
    let plan = &drive.plan;
    let push = |[firm, most]: [f64; 2], to: f64, now: f64| {
        clamp(mass * firm * (to - now), -most, most) * drive.grounded
    };
    let past = |error: f64, slack: f64| error - clamp(error, -slack, slack);
    let [by_angle, by_rate, most] = t.skis;
    let turn = by_angle * past(plan.skid - f.skid, t.slack[0])
        + by_rate * past(plan.yaw_rate - f.yaw_rate, t.slack[1]);
    let turn = clamp(turn, -most, most);

    let standing = 1.0 - smoothstep(t.slow[0], t.slow[1], f.feet_speed);
    // Left alone the skis come round until they point across the hill.
    let uphill = f.heading.y;
    let downhill_side = -f.right.y;
    let settle = if uphill > 0.0 {
        downhill_side.signum() * smoothstep(0.02, 0.12, uphill)
    } else {
        0.0
    };
    let round = if plan.turn.abs() > 0.1 {
        plan.turn
    } else {
        settle
    };
    let [quick, firm, most] = t.step;
    let step = clamp(firm * (quick * round - f.yaw_rate), -most, most);
    let back = fmax(-f.speed, 0.0) * (1.0 - smoothstep(3.0, 6.0, f.feet_speed));
    Hand {
        push: f.right * push(t.side, plan.sway[0], f.offset_rate.x)
            + f.heading * push(t.fore, plan.sway[1], f.offset_rate.y),
        pelvis: (drive.pelvis - given[0]).clamp_length_max(t.body),
        upper: (plan.upper - given[1]).clamp_length_max(t.body),
        // Turning right is clockwise from above.
        skis: -f.normal * (lerp(turn, step, standing) * drive.grounded),
        hold: f.heading * (fmin(back * t.hold[0], t.hold[1]) * drive.grounded),
    }
}
