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
use crate::math::{G, clamp, exp, fmax, fmin, lerp, smoothstep};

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
    /// The turn a full stick should make on any snow: sideways, in g, but no
    /// quicker than this, rad/s. The hand adds what the snow does not give, at
    /// most this many g.
    pub bend: [f64; 3],
    /// How hard a hard stop should slow the skier, in g, the most the hand adds
    /// to that, and the most it adds for each newton the snow gives. By that
    /// last one ice still stops a skier later than firm snow. Soft snow, where
    /// skis cannot be set sideways, gets all of the help.
    pub brake: [f64; 3],
    /// Catching a body that leans further from its plan than the first number,
    /// rad: how firmly, 1/s², how well damped, 1/s, and the hardest push, in g.
    pub catch: [f64; 4],
    /// Time over which the planned lean gives in to what the body really does,
    /// s. Too short, and a plan topples along with the body it should catch.
    pub follow: f64,
    /// Time over which the hand takes hold and lets go, s.
    pub guide_time: f64,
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
            bend: [1.0, 1.2, 0.2],
            brake: [0.7, 0.8, 0.5],
            catch: [0.05, 60.0, 12.0, 1.0],
            follow: 0.25,
            guide_time: 0.12,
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
    /// Pull on the whole skier alike, m/s², so it cannot tip them over. Across
    /// the path it bends the turn, and back along it helps them stop.
    pub guide: DVec3,
    /// Push on the body alone, N, straight across the skis, when it is about to
    /// topple out of the lean it means to have.
    pub catch: DVec3,
}

/// Bends the path and slows a stop as far as the snow falls short.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    /// What the snow and the slope do by themselves, smoothed: to the right of
    /// the path and back along it, m/s².
    own: [f64; 2],
    /// What the hand adds to each.
    pub adds: [f64; 2],
}

impl Guide {
    /// `turn` is the stick, and `stop` how hard the skier means to stop, 0 to 1:
    /// on skis swung sideways, and by a slash through deep snow.
    pub fn step(
        &mut self,
        t: &SteadyTuning,
        f: &Sense,
        turn: f64,
        stop: [f64; 2],
        dt: f64,
    ) -> DVec3 {
        let path = (f.heading * f.speed + f.right * f.side_speed).normalize_or(f.heading);
        let right = path.cross(f.normal);
        let soon = 1.0 - exp(-dt / t.guide_time);
        let own = [f.feet.dot(right), -f.feet.dot(path)];
        let [pull, quick, most] = t.bend;
        let moving = smoothstep(1.5, 4.0, f.feet_speed);
        let wish = turn * fmin(pull * G, quick * f.feet_speed);
        let side = turn.signum();
        let [slow, most_slow, share] = t.brake;
        // What the snow does: the slope speeds the skier up meanwhile.
        let snow = fmax(self.own[1] - G * path.y, 0.0);
        let mired = fmax(f.deep, f.soft);
        let most_slow = G * most_slow;
        let most_slow = lerp(fmin(most_slow, share * snow), most_slow, mired);
        let ending = smoothstep(0.3, 2.0, f.feet_speed);
        let to = [
            side * clamp((wish - self.own[0]) * side, 0.0, most * G) * moving * (1.0 - stop[0]),
            clamp(slow * G - self.own[1], 0.0, most_slow) * ending * fmax(stop[0], stop[1]),
        ];
        let ground = fmin(f.contact[0] + f.contact[1], 1.0);
        for i in 0..2 {
            self.own[i] += (own[i] - self.own[i]) * soon;
            self.adds[i] += (to[i] * ground - self.adds[i]) * soon;
        }
        right * self.adds[0] - path * self.adds[1]
    }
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
    /// Pull on the whole skier, m/s².
    pub guide: DVec3,
    /// The lean the body should have by now, rad, and how fast it changes, rad/s.
    pub lean: [f64; 2],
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
    let [slack, firm, damp, most] = t.catch;
    let astray = past(f.lean - plan.lean[0], slack);
    let reach = fmax(f.offset.z, 0.35);
    // Damp only what makes it worse.
    let worse = (f.offset_rate.x / reach - plan.lean[1]) * astray.signum();
    let catch = if astray == 0.0 {
        0.0
    } else {
        -astray.signum() * reach * fmax(firm * astray.abs() + damp * worse, 0.0)
    };
    let catch = mass * clamp(catch, -most * G, most * G) * drive.grounded;
    let back = fmax(-f.speed, 0.0) * (1.0 - smoothstep(3.0, 6.0, f.feet_speed));
    Hand {
        push: f.right * push(t.side, plan.sway[0], f.offset_rate.x)
            + f.heading * push(t.fore, plan.sway[1], f.offset_rate.y),
        pelvis: (drive.pelvis - given[0]).clamp_length_max(t.body),
        upper: (plan.upper - given[1]).clamp_length_max(t.body),
        // Turning right is clockwise from above.
        skis: -f.normal * (lerp(turn, step, standing) * drive.grounded),
        hold: f.heading * (fmin(back * t.hold[0], t.hold[1]) * drive.grounded),
        guide: plan.guide,
        catch: f.right * catch,
    }
}
