//! How hard the legs push the body up. They hold the height that `balance` wants and
//! catch a landing. A pop overrides that, then a change of edges softens them, and a
//! hand on a ski leaves little. What a bend in the ground asks beyond the legs goes to
//! the hidden hand.

use glam::DVec3;

use super::Sense;
use super::balance::Balance;
use super::edge::Edging;
use super::landing::Landing;
use super::lean::Leaning;
use crate::math::{G, clamp, fabs, fmax, fmin, lerp, smoothstep};
use crate::skier::Skier;
use crate::skier::flight::Flight;

/// The two legs from ankle to hip.
pub(super) struct Legs {
    pub line: [DVec3; 2],
    pub axis: [DVec3; 2],
    pub length: [f64; 2],
    /// How fast they get longer, m/s.
    pub rate: [f64; 2],
}

impl Legs {
    pub fn of(s: &Skier) -> Self {
        let line = [s.hip(0) - s.ankle(0), s.hip(1) - s.ankle(1)];
        let axis = line.map(DVec3::normalize);
        let rate = [0, 1].map(|i| {
            (s.pelvis.velocity_at(s.hip(i)) - s.feet[i].velocity_at(s.ankle(i))).dot(axis[i])
        });
        Self {
            line,
            axis,
            length: line.map(DVec3::length),
            rate,
        }
    }
}

pub(super) struct Lift {
    /// Push of both legs together, square to the snow, per kilogram.
    pub up: f64,
    /// Pull of the hidden hand on the body where the ground bends up, m/s², and how
    /// much it braces the waist there, 0 to 1.
    pub helped: DVec3,
    pub brace: f64,
}

/// `weight` is the push of the slope on a skier who stands on it, per kilogram, and
/// `pop` how hard the skier jumps, 0 when not.
pub(super) fn lift(
    s: &Skier,
    f: &Sense,
    flight: &Flight,
    landing: &Landing,
    legs: &Legs,
    weight: f64,
    pop: f64,
    lean: &Leaning,
    balance: &Balance,
    edging: &Edging,
) -> Lift {
    let t = &s.tune;
    let (climb, hollow, length) = (balance.climb, lean.hollow, legs.length);
    // Hold the relaxed leg length, but bend the inside leg and drop
    // the hips before the outside leg runs out.
    // Past its reach, the outside leg stops pushing.
    let long = usize::from(length[1] > length[0]);
    let over = fmax(length[long] - t.leg_limits[1] + t.leg_spare, 0.0);
    let [k, c] = t.leg_spring;
    // A hard landing is taken over all the bend the legs have left: as hard
    // as that needs and no harder, up to what legs can do.
    let coming = fmax(climb - f.offset_rate.z, 0.0);
    let room = fmax(fmin(length[0], length[1]) - t.leg_limits[0] - 0.02, 0.02);
    let catch = clamp(
        coming * coming / (2.0 * room),
        2.0 * G,
        fmax(t.absorb, 2.0) * G,
    );
    // Ground that bends up at speed pushes on top of that, and folds the waist
    // long before the legs run out. What they cannot take, the hidden hand
    // does.
    let bent_up = clamp(hollow / G, 0.0, 1.0);
    let theirs = lerp(t.flight.legs, t.flight.soft_legs, f.soft);
    let take = lerp(fmax(t.absorb, 2.0), theirs, bent_up) * G;
    let helped = f.ground() * landing.ready * flight.bearable(&t.flight);
    let lift = clamp(
        coming * coming / (2.0 * room) + hollow - take,
        0.0,
        lerp(t.flight.cushion[1], t.flight.valley, bent_up) * G,
    ) * helped;
    let brace = smoothstep(0.0, G, hollow - theirs * G) * helped;
    // In a bend the smoothed normal lags and leans down the path. The hand
    // must not push that way.
    let n = f.normal;
    let path = s.velocity().normalize_or_zero();
    let lift = (n - path * fmax(n.dot(path), 0.0)) * lift;
    let rise = clamp(
        k * (balance.height - f.offset.z - over) + c * (climb - f.offset_rate.z),
        -0.5 * G,
        catch,
    );
    // A pop throws the body up, and it takes the skis along.
    let rise = if pop > 0.0 && over == 0.0 {
        let slow = f.offset_rate.z < t.pop.speed * pop;
        fmax(rise, f64::from(slow) * t.pop.strength * G)
    } else {
        rise
    };
    // Soften the legs as the skis pass under the hips. The spring
    // takes the load back as they compress.
    let release = lean.transfer * (1.0 - smoothstep(0.0, 0.18, fabs(edging.edge)));
    let up = weight * (1.0 - 0.62 * release) + rise;
    Lift {
        // Folded up with a hand on a ski they cannot push.
        up: up * lerp(1.0, t.tricks.grab.legs, s.tricks.hand()),
        helped: lift,
        brace,
    }
}
