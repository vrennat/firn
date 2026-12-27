//! A hidden hand that steadies the skier.
//!
//! The player chose this on 2026-12-23: a skier who feels good matters more than
//! one held up by muscles alone. It keeps the body at the lean the controller
//! plans, faces hips and chest where they belong and stops the skis whipping
//! round. It reacts against the feet to move the body. When snow alone
//! cannot hold a turn or check a skid it can also bend the path or slow
//! the skier. None of these external forces may push along the path.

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
    /// The same where the ground bends up hard and would fold them, N·m.
    pub brace: f64,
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
    #[serde(deserialize_with = "super::tuning::brake")]
    pub brake: [f64; 3],
    /// Catching a body that leans further from its plan than the first number,
    /// rad: how firmly, 1/s², how well damped, 1/s, and the hardest push, in g.
    pub catch: [f64; 4],
    /// Keeping the body over skis that are being turned round: how firmly, 1/s², how well
    /// damped, 1/s, and the hardest push, in g.
    pub about: [f64; 3],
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
            brace: 500.0,
            slack: [0.12, 0.4],
            skis: [400.0, 80.0, 200.0],
            slow: [1.5, 3.0],
            step: [1.2, 300.0, 300.0],
            hold: [900.0, 500.0],
            bend: [1.0, 1.2, 0.2],
            brake: [0.7, 0.8, 0.5],
            catch: [0.05, 60.0, 12.0, 1.0],
            about: [60.0, 14.0, 1.5],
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
    /// Force on both feet together that arrests backward travel, N.
    pub hold: DVec3,
    /// Pull on the whole skier alike, m/s², so it cannot tip them over. Across
    /// the path it bends the turn, and back along it helps them stop.
    pub guide: DVec3,
    /// Push on the body alone, N, when it is about to topple.
    pub catch: DVec3,
}

impl Hand {
    /// Only this share of it.
    pub(super) fn eased(self, share: f64) -> Self {
        Self {
            push: self.push * share,
            pelvis: self.pelvis * share,
            upper: self.upper * share,
            skis: self.skis * share,
            hold: self.hold * share,
            guide: self.guide * share,
            catch: self.catch * share,
        }
    }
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
    /// on skis swung sideways, and by a slash through deep snow. `across` is for
    /// going from one turn into the next: what the hand already pulls to the
    /// right, m/s², and how much more than `bend` it may add, in g.
    pub fn step(
        &mut self,
        t: &SteadyTuning,
        f: &Sense,
        turn: f64,
        stop: [f64; 2],
        across: [f64; 2],
        dt: f64,
    ) -> DVec3 {
        let speed = f.travel.length();
        let path = f.travel.normalize_or(f.heading);
        let right = path.cross(f.normal);
        let soon = 1.0 - exp(-dt / t.guide_time);
        let own = [f.acceleration.dot(right), -f.acceleration.dot(path)];
        let [pull, quick, most] = t.bend;
        let most = most + across[1];
        let moving = smoothstep(1.5, 4.0, speed);
        let wish = turn * fmin(pull * G, quick * speed);
        let side = turn.signum();
        let [slow, most_slow, share] = t.brake;
        // Wind and slope can change speed without the edges biting.
        let snow = fmax(-f.snow.dot(path), 0.0);
        let mired = fmax(f.deep, f.soft);
        let most_slow = G * most_slow;
        let most_slow = lerp(fmin(most_slow, share * snow), most_slow, mired);
        let ending = smoothstep(0.3, 2.0, speed);
        // signum(+0.0) is +1. A centred stick must never request right turns.
        let authority = smoothstep(0.0, 0.25, turn.abs());
        let to = [
            side * clamp(
                (wish - self.own[0] - across[0]) * side,
                0.0,
                most * G * authority,
            ) * moving
                * (1.0 - stop[0]),
            clamp(slow * G - self.own[1], 0.0, most_slow) * ending * fmax(stop[0], stop[1]),
        ];
        let ground = smoothstep(0.0, 0.25, f.support);
        for i in 0..2 {
            self.own[i] += (own[i] - self.own[i]) * soon;
            self.adds[i] += (to[i] * ground - self.adds[i]) * soon;
        }
        // Grip can fall faster than the hand lets go, e.g. at a patch of ice.
        let brake = fmin(self.adds[1], most_slow);
        (right * self.adds[0] - path * brake) * ground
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
    /// How hard to step the skis round at a standstill, -1 to 1.
    pub turn: f64,
    /// Pull on the whole skier, m/s².
    pub guide: DVec3,
    /// Pull on the body alone, square to the snow, m/s².
    pub lift: DVec3,
    /// How much the ground bends up under the skier, 0 to 1.
    pub brace: f64,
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
    // During a sideslip, keep the tips from dropping into the fall
    // line. A skier already facing downhill can still glide away.
    let across = smoothstep(0.05, 0.25, downhill_side.abs());
    let settle = downhill_side.signum()
        * clamp(10.0 * uphill, -1.0, 1.0)
        * if uphill > 0.0 { 1.0 } else { across };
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
    // In a skid, straight across the skis can be along the path. Remove
    // only the component which would accelerate the centre of mass. Use
    // actual snow support here, even while the legs ride through a bounce.
    let ground = smoothstep(0.0, 0.25, f.support);
    let catch = f.right * (mass * clamp(catch, -most * G, most * G) * ground);
    let path = f.travel.normalize_or_zero();
    // If catching the body would add speed, brace against the boots
    // instead. Their equal and opposite reaction leaves momentum alone.
    let brace = path * fmax(catch.dot(path), 0.0);
    let catch = catch - brace;
    let lateral = push(t.side, plan.sway[0], f.offset_rate.x) + brace.dot(f.right);
    let side_limit = t.side[1] * drive.grounded;
    let back = fmax(-fmax(f.speed, f.travel.dot(f.heading)), 0.0)
        * (1.0 - smoothstep(3.0, 6.0, f.feet_speed));
    let most = lerp(t.body, fmax(t.brace, t.body), plan.brace);
    Hand {
        push: f.right * clamp(lateral, -side_limit, side_limit)
            + f.heading * push(t.fore, plan.sway[1], f.offset_rate.y),
        pelvis: (drive.pelvis - given[0]).clamp_length_max(most),
        upper: (plan.upper - given[1]).clamp_length_max(most),
        // Turning right is clockwise from above.
        skis: -f.normal * (lerp(turn, step, standing) * drive.grounded),
        hold: f.heading * (fmin(back * t.hold[0], t.hold[1]) * ground),
        guide: plan.guide,
        catch: catch + plan.lift * mass,
    }
}
