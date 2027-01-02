//! What the legs do with skis that carry little or nothing: hang loose in the air,
//! stretch out for the landing, keep each ski level with the slope, and bring back the
//! foot a skater has pushed off with. In the air this replaces what the steps before it
//! asked of the legs. On the snow it only adds to that.

use super::Drive;
use super::Sense;
use super::length::Length;
use super::lift::Legs;
use super::posture::Held;
use super::slowing::Slowing;
use crate::math::{G, asin, clamp, fabs, fmax, fmin, lerp, smoothstep};
use crate::skier::{ANKLE, Skier};

/// In the air: skis under the body and matched to the landing.
pub(super) fn hang(
    s: &Skier,
    f: &Sense,
    length: &Length,
    held: &Held,
    legs: &Legs,
    out: &mut Drive,
) {
    let loose = 1.0 - f.ground();
    if loose <= 0.0 {
        return;
    }
    let t = &s.tune;
    // Hang loose on a long flight and stretch out for the landing.
    let reach = match s.ride.up {
        Some(_) => length.leg,
        None => lerp(fmax(length.leg, t.flight.reach), length.leg, held.calm),
    };
    // Pulling up into a tuck and opening out of it is quicker than that.
    let reach = lerp(reach, held.drawn, held.balled);
    let firmly = if s.tricks.spin().is_some() || held.balled > 0.0 {
        30.0
    } else {
        12.0
    };
    let ahead_want = t.stance_centre - ANKLE.z + 0.04;
    let centre = f.right * (-40.0 * f.offset.x - 12.0 * f.offset_rate.x)
        + f.heading * (40.0 * (ahead_want - f.offset.y) - 12.0 * f.offset_rate.y);
    for i in 0..2 {
        let hang = 60.0 * (reach - legs.length[i]) - 12.0 * legs.rate[i];
        out.force[i] += (centre * 10.0 + legs.axis[i] * (firmly * hang)) * loose;
    }
}

/// Keeps the tips and tails from diving, and an unloaded ski level.
///
/// A boot that unloads in a skid gets little of the shared tip
/// pressure. As in flight, match each ski to the slope independently
/// so its tip cannot swing up and slap back down on contact. The same
/// goes for skis that only brush the snow over a roll: the drag on the
/// tails would tip them over and spear the tips into the powder.
pub(super) fn level(s: &Skier, f: &Sense, slowing: &Slowing, out: &mut Drive) {
    let t = &s.tune;
    let (n, ground) = (f.normal, f.ground());
    let direction = s.tricks.direction();
    let shape = &s.skis[0].shape;
    let level = (1.0 - ground)
        + ground
            * fmax(
                fmax(slowing.bracing, f.brushing(t)),
                s.tricks.edge_release(),
            );
    let [free, stiff] = t.nose;
    for (i, (foot, torque)) in s.feet.iter().zip(&mut out.torque).enumerate() {
        let level = fmax(level, s.skate.steps[i].light);
        let forward = foot.pose.forward();
        let pitch_axis = n.cross(forward).normalize_or(-f.right);
        let pitch = asin(clamp(forward.dot(n), -1.0, 1.0));
        let rate = match s.tricks.spin() {
            Some((spin, _)) => (foot.spin - spin).dot(pitch_axis),
            None => foot.spin.dot(pitch_axis) - f.tilting.dot(forward),
        };
        // In switch, the tail is the leading end. Resist diving at
        // that end as well, especially as a flat pivot loads up again.
        // Snow drag below the ankle can pitch a short ski over its
        // nose before there is enough shovel in the snow to lift it.
        // Flex the ankle as the boot sinks, aiming up by at most
        // 0.2 radians. Ease off for a sideslip or on a firm surface.
        let snow = &s.skis[i].report;
        let end = if direction > 0. {
            shape.tip()
        } else {
            -shape.tail()
        };
        let float = (1. - smoothstep(0.45, 0.72, end))
            * smoothstep(0.012, 0.10, snow.depth_mid)
            * smoothstep(3., 11., fabs(snow.forward_speed));
        let diving = fmin(pitch * direction + free - float * (free + 0.2), 0.0);
        // Damping comes in with the pull, so that it never lets go at once.
        let damped = smoothstep(0.0, 0.1, -diving) * (1.0 - level);
        let hold = (260.0 * pitch - 26.0 * rate) * level;
        *torque += pitch_axis * (hold + direction * stiff * diving - 26.0 * rate * damped);
    }
}

/// A foot that has pushed off is lifted and brought back, and the other leg
/// carries it.
pub(super) fn stride(s: &Skier, f: &Sense, out: &mut Drive) {
    let n = f.normal;
    for i in 0..2 {
        let step = &s.skate.steps[i];
        if step.light > 0.0 {
            let foot = &s.feet[i];
            let up = (s.ankle(i) - s.ankle(1 - i)).dot(n);
            let rate = (foot.velocity - s.feet[1 - i].velocity).dot(n);
            let lift = 300.0 * (step.at.z - up) + 34.0 * (step.speed.z - rate) + G;
            let lift = n * (step.light * foot.mass * clamp(lift, 0.0, 3.0 * G));
            out.force[i] -= lift;
            out.force[1 - i] += lift;
        }
    }
}
