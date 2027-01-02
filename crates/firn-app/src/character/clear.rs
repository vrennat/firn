//! Clearance between limbs and equipment as the body folds up.

use firn_sim::math::closest;
use glam::{DQuat, DVec3};

use super::joints::hip_allows;
use super::skeleton::{BONE_COUNT, Bone, JointLimits, RigidTransform};

/// Both shins can tip inward when a landing spreads the skis. Swivel each
/// bent leg about the line from hip to ankle, keeping the bindings fixed
/// and the knee flexion unchanged. A carve tips both legs the same way.
pub fn knees(world: &mut [RigidTransform; BONE_COUNT], limits: JointLimits) {
    let hips = world[Bone::Pelvis.idx()].q;
    let left = hips * DVec3::X;
    let gap = (world[Bone::ShankL.idx()].p - world[Bone::ShankR.idx()].p).dot(left);
    let width = world[Bone::ThighL.idx()]
        .p
        .distance(world[Bone::ThighR.idx()].p);
    if gap >= width {
        return;
    }
    for (thigh, shin, boot, out) in [
        (Bone::ThighL, Bone::ShankL, Bone::BootL, left),
        (Bone::ThighR, Bone::ShankR, Bone::BootR, -left),
    ] {
        let hip = world[thigh.idx()].p;
        let knee = world[shin.idx()].p - hip;
        let Some(axis) = (world[boot.idx()].p - hip).try_normalize() else {
            continue;
        };
        let bend = knee.reject_from(axis);
        // Lateral reach of the knee during the swivel is a cos(t) + b sin(t).
        let a = bend.dot(out);
        let b = axis.cross(bend).dot(out);
        let reach = a.hypot(b);
        if reach < 0.02 {
            continue;
        }
        let aim = (a + (width - gap) * 0.5).min(reach);
        let turn = b.abs().atan2(a) - (aim / reach).acos();
        let swivel = |angle| DQuat::from_axis_angle(axis, b.signum() * angle);
        let fits = |angle| {
            hip_allows(
                hips.conjugate() * swivel(angle) * world[thigh.idx()].q,
                limits,
            )
        };
        let mut angle = turn.min(0.4);
        if !fits(angle) {
            // Stop at the first joint limit along this arc. Clamping the
            // thigh afterwards would pull the boot out of its binding.
            let mut end = angle;
            angle = 0.;
            for _ in 0..7 {
                let mid = (angle + end) * 0.5;
                if fits(mid) {
                    angle = mid;
                } else {
                    end = mid;
                }
            }
        }
        let rot = swivel(angle);
        world[thigh.idx()].q = rot * world[thigh.idx()].q;
        world[shin.idx()].p = hip + rot * knee;
        world[shin.idx()].q = rot * world[shin.idx()].q;
    }
}

/// The last few centimetres of a flexing shovel can still overlap after
/// the simulated running edges have separated. Open a closing pair about
/// the ankles, only where both shovels are at the same height.
pub fn shovels(feet: &mut [RigidTransform; 2], up: DVec3, length: f64, width: f64) {
    let [a, b] = *feet;
    let [l, r] = feet.map(|foot| foot.q * DVec3::Z);
    let Some(side) = up.cross(l + r).try_normalize() else {
        return;
    };
    let close = (r - l).dot(side);
    if close <= 0. || l.dot(r) < 0.5 {
        return;
    }
    let tip = DVec3::Z * length - firn_sim::skier::ANKLE;
    let gap = a.point(tip) - b.point(tip);
    let depth = gap.dot(up).abs();
    let room = width * (1. - firn_sim::math::smoothstep(0.025, 0.09, depth));
    let missing = room - gap.dot(side);
    if missing > 0. && depth < 0.09 {
        let angle = (missing / (2. * length)).min(0.045).min(close * 0.5);
        let open = DQuat::from_axis_angle(up, angle);
        feet[0].q = open * a.q;
        feet[1].q = open.conjugate() * b.q;
    }
}

/// A part of the body as a line with a thickness, m.
#[derive(Clone, Copy, Debug)]
pub struct Thick {
    pub from: DVec3,
    pub to: DVec3,
    pub thick: f64,
}

impl Thick {
    /// How far `p` has to move to be out of it, and that much nothing outside.
    /// Straight out, and to `side` from its middle.
    fn push(&self, p: DVec3, side: DVec3) -> DVec3 {
        let along = self.to - self.from;
        let share = (p - self.from).dot(along) / along.length_squared().max(1e-9);
        let out = p - self.from - along * share.clamp(0., 1.);
        let short = self.thick - out.length();
        if short <= 0. {
            return DVec3::ZERO;
        }
        (out + side * 0.03).normalize_or(side) * short
    }
}

/// The nearest place for a hand that is in none of `parts`.
pub fn hand(p: DVec3, parts: &[Thick], side: DVec3) -> DVec3 {
    // Out of one it may be in the next.
    (0..3).fold(p, |p, _| {
        parts.iter().fold(p, |p, part| p + part.push(p, side))
    })
}

/// A knee can sweep right across the target. Start on the same side
/// as the last frame and give the detour back at hand speed. Resolve
/// contact after that step so the moving leg still pushes the glove aside.
pub fn air_hand(
    target: DVec3,
    body: &[Thick],
    cuffs: &[Thick],
    side: DVec3,
    offset: DVec3,
    step: f64,
) -> DVec3 {
    let guide = offset - offset.clamp_length_max(step);
    hand(hand(target + guide, body, side), cuffs, side)
}

/// The nearest way for a pole of a length from `grip` that goes through none of
/// `parts`.
pub fn pole(grip: DVec3, way: DVec3, length: f64, parts: &[Thick], side: DVec3) -> DVec3 {
    let mut way = way;
    // Follow the entire shaft, including the part between the glove
    // and the elbow. It is often this end that catches the jacket.
    let at = 0.10 * length;
    for _ in 0..3 {
        let mut free = true;
        for part in parts {
            let (s, _) = closest([grip + at * way, grip + length * way], [part.from, part.to]);
            let along = at + (length - at) * s;
            let push = part.push(grip + way * along, side);
            if push.length_squared() > 1e-10 {
                way = (way * along + push).normalize_or(way);
                free = false;
            }
        }
        if free {
            break;
        }
    }
    way
}

/// The same for a pole that lies on the snow. It goes round the parts along the
/// surface, whose normal is `up`, so that it is pushed neither into the snow nor off it.
pub fn along_snow(
    grip: DVec3,
    way: DVec3,
    length: f64,
    parts: &[Thick],
    side: DVec3,
    up: DVec3,
) -> DVec3 {
    let mut way = way;
    let at = 0.10 * length;
    let side = side.reject_from(up).normalize_or(side);
    for _ in 0..4 {
        let mut free = true;
        for part in parts {
            let (s, _) = closest([grip + at * way, grip + length * way], [part.from, part.to]);
            let along = at + (length - at) * s;
            let push = part.push(grip + way * along, side);
            if push.length_squared() > 1e-10 {
                let flat = push.reject_from(up).normalize_or(side) * push.length();
                way = (way * along + flat).normalize_or(way);
                free = false;
            }
        }
        if free {
            break;
        }
    }
    way
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rising_knee_cannot_flip_a_glove_across_the_leg() {
        for side in [DVec3::X, DVec3::NEG_X] {
            let mut last = DVec3::ZERO;
            let step = 1.8 * 0.016;
            for tick in (0..=20).chain((0..20).rev()) {
                let centre = side * (0.016 * f64::from(tick) - 0.2);
                let leg = [Thick {
                    from: centre - DVec3::Y * 0.2,
                    to: centre + DVec3::Y * 0.2,
                    thick: 0.17,
                }];
                let p = air_hand(DVec3::ZERO, &[], &leg, side, last, step);
                assert!((p - centre).dot(side) >= 0.169);
                assert!(p.distance(last) < 0.03);
                last = p;
            }
            assert_eq!(last, DVec3::ZERO);
        }
    }

    #[test]
    fn the_shovels_open_without_moving_the_ankles_or_disturbing_a_raised_ski() {
        let mut feet = [1., -1.].map(|sign| {
            RigidTransform::new(DVec3::X * sign * 0.34, DQuat::from_rotation_y(-sign * 0.3))
        });
        let before = feet;
        shovels(&mut feet, DVec3::Y, 0.97, 0.13);
        assert_eq!(feet.map(|f| f.p), before.map(|f| f.p));
        assert!(feet[0].q.angle_between(feet[1].q) < 0.6);
        let mut high = before;
        high[0].p.y += 0.2;
        shovels(&mut high, DVec3::Y, 0.97, 0.13);
        assert_eq!(high[0].q, before[0].q);
    }

    #[test]
    fn things_go_round_a_leg_and_others_stay() {
        let leg = [Thick {
            from: DVec3::ZERO,
            to: DVec3::new(0., 0., 0.5),
            thick: 0.1,
        }];
        let away = DVec3::new(0.2, 0., 0.2);
        assert_eq!(hand(away, &leg, DVec3::X), away);
        for inside in [DVec3::new(0., 0., 0.2), DVec3::new(0.02, 0.05, 0.4)] {
            let p = hand(inside, &leg, DVec3::X);
            assert!(p.with_z(0.).length() > 0.0999, "{p}");
        }
        let grip = DVec3::new(0.05, 0.3, 0.2);
        let way = pole(grip, DVec3::NEG_Y, 1.2, &leg, DVec3::X);
        for k in 3..=10 {
            let p = grip + way * (0.12 * f64::from(k));
            assert!(p.with_z(0.).length() > 0.09, "{p}");
        }
        assert_eq!(pole(away, DVec3::Y, 1.2, &leg, DVec3::X), DVec3::Y);
    }
}
