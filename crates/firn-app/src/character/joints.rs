//! Limits in parent space. Swing tips the long axis, twist turns around it.
//! Keeping them separate avoids counting lateral bend as spinal twist.
use super::skeleton::JointLimits;
use firn_sim::{
    math::Pose,
    snapshot::{RAGDOLL_BODIES, RagdollBone},
};
use glam::{DQuat, DVec3};
use std::f64::consts::PI;

fn swing_twist(q: DQuat) -> (DVec3, f64) {
    let q = if q.w < 0.0 { -q } else { q };
    let n = q.w.hypot(q.y);
    if n < 1e-8 {
        return (q.to_scaled_axis(), 0.0);
    }
    let twist = DQuat::from_xyzw(0., q.y / n, 0., q.w / n);
    (
        (q * twist.conjugate()).to_scaled_axis(),
        2. * q.y.atan2(q.w),
    )
}

/// The most a spine bends or turns in a second, rad. A chest that the simulation throws
/// over backward goes from the end of one side to the end of the other, and takes this
/// long to get there.
const QUICKEST: f64 = 12.;

#[derive(Clone, Copy, Debug)]
pub(super) struct Spine {
    bend: DVec3,
    twist: f64,
}

impl Spine {
    pub fn new(relative: DQuat, posture: DVec3, limits: JointLimits) -> Self {
        let (mut bend, twist) = swing_twist(relative);
        bend.y = 0.;
        bend.x = (bend.x + posture.x).clamp(3. * limits.spine_pitch.0, 3. * limits.spine_pitch.1);
        bend.z = (bend.z + posture.z).clamp(-3. * limits.spine_roll, 3. * limits.spine_roll);
        // At a half turn neither direction is preferable. Unwind approaching
        // that ambiguity so crossing it can't jump from one stop to the other.
        let room = (std::f64::consts::PI - twist.abs()).min(3. * limits.spine_yaw);
        let max_pitch = if bend.x >= 0.0 {
            3.0 * limits.spine_pitch.1
        } else {
            -3.0 * limits.spine_pitch.0
        }
        .max(1e-4);
        let max_roll = (3.0 * limits.spine_roll).max(1e-4);
        let r = (bend.x / max_pitch).hypot(bend.z / max_roll);
        if r > 1.0 {
            bend.x /= r;
            bend.z /= r;
        }
        Self {
            bend,
            twist: (twist + posture.y).clamp(-room, room),
        }
    }

    /// On the way from `last`, where it was `dt` ago.
    pub fn after(self, last: Option<Self>, dt: f64, skiing: bool) -> Self {
        let Some(last) = last else {
            return self;
        };
        // The feet can reverse an edge in one frame. Let the shoulders
        // take a little longer to catch up, even below the speed limit.
        // The ragdoll already carries its own inertia.
        let follow = if skiing { 1. - (-dt * 34.).exp() } else { 1. };
        let most = QUICKEST * dt;
        Self {
            bend: last.bend + ((self.bend - last.bend) * follow).clamp_length_max(most),
            twist: last.twist + ((self.twist - last.twist) * follow).clamp(-most, most),
        }
    }

    /// Sample cumulative angles. Three independent Euler products would
    /// introduce extra twist when pitching and rolling at the same time.
    pub fn rotation(&self, fraction: f64) -> DQuat {
        DQuat::from_scaled_axis(self.bend * fraction)
            * DQuat::from_rotation_y(self.twist * fraction)
    }
}

const HIP_CENTRE: f64 = -0.87;
const HIP_TWIST: f64 = 0.96;
const HIP_ROLL: f64 = 0.95;

pub(super) fn hip_allows(relative: DQuat, limits: JointLimits) -> bool {
    let (swing, twist) = swing_twist(DQuat::from_rotation_x(-HIP_CENTRE) * relative);
    twist.abs() <= HIP_TWIST && swing.z.abs() <= HIP_ROLL && swing.length() <= limits.hip_cone
}

/// Centre the socket's cone forward to allow much more flexion than
/// extension. Axial rotation is relative to the transported hinge plane.
pub(super) fn socket(relative: DQuat, leg: bool, limits: JointLimits) -> DQuat {
    let (centre, cone, axial) = if leg {
        (HIP_CENTRE, limits.hip_cone, HIP_TWIST)
    } else {
        (-0.85, limits.shoulder_cone, 1.65)
    };
    let neutral = DQuat::from_rotation_x(centre);
    let (mut swing, twist) = swing_twist(neutral.conjugate() * relative);
    if leg {
        swing.z = swing.z.clamp(-HIP_ROLL, HIP_ROLL);
    }
    neutral
        * DQuat::from_scaled_axis(swing.clamp_length_max(cone))
        * DQuat::from_rotation_y(twist.clamp(-axial, axial))
}

/// How `b` is turned against `a` in a fall.
pub(super) fn relative(rag: &[Pose; RAGDOLL_BODIES], a: RagdollBone, b: RagdollBone) -> DQuat {
    rag[a as usize].q.conjugate() * rag[b as usize].q
}

/// Let a hanging ski roll with a sideways shin before measuring forward
/// flex. In the unrolled boot a shin past the edge can point below the
/// sole, where a tiny change fore or aft reverses the sign of the pitch.
pub(super) fn follow_shin(boot: DQuat, shin: DVec3, limit: f64, free: f64) -> DQuat {
    if free == 0. {
        return boot;
    }
    let roll = (-shin.x).atan2(shin.y);
    // Leave some sideways play in the cuff. At a half turn the two
    // directions of roll must lead to the same orientation.
    let room = (PI - roll.abs()).min(0.4);
    let excess = roll - roll.clamp(-room, room);
    let (boot, up) = if excess == 0. {
        (boot, shin.y)
    } else {
        // Measure flex in the fully rolled frame, then ease both
        // corrections away together as the snow takes the weight.
        let up = shin.x.hypot(shin.y) * room.cos();
        (boot * DQuat::from_rotation_z(excess * free), up)
    };
    let pitch = shin.z.atan2(up);
    let flex = (pitch - pitch.clamp(-limit, limit)) * free;
    boot * DQuat::from_rotation_x(flex)
}

/// Computes the relative flexion angle (0 = straight) of a hinge joint like knee or elbow
/// from parent and child bone world orientations.
pub(super) fn hinge_bend_angle(parent_q: DQuat, child_q: DQuat) -> f64 {
    let d1 = (parent_q * DVec3::NEG_Y).normalize();
    let d2 = (child_q * DVec3::NEG_Y).normalize();
    d1.dot(d2).clamp(-1.0, 1.0).acos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shoulders_take_up_a_quick_change_of_edge_over_several_frames() {
        let at = |yaw| {
            Spine::new(
                DQuat::from_rotation_y(yaw),
                DVec3::ZERO,
                JointLimits::default(),
            )
        };
        let level = at(0.);
        let target = at(0.16);
        let first = target.after(Some(level), 0.016, true);
        assert!(first.twist > 0. && first.twist < 0.08);
        let second = target.after(Some(first), 0.016, true);
        let slower = target.after(Some(level), 0.032, true);
        assert!((second.twist - slower.twist).abs() < 1e-9);
        assert_eq!(target.after(Some(level), 0.016, false).twist, target.twist);
    }

    /// Playtest, 2026-12-25: a chest that went over backward past half a turn had the
    /// drawn back jump from bent forward to bent back, and the hands with it by 1.25 m.
    #[test]
    fn a_back_does_not_jump_from_one_end_to_the_other() {
        let limits = JointLimits::default();
        let dt = 1. / 60.;
        let at = |angle: f64| {
            Spine::new(
                DQuat::from_rotation_x(angle) * DQuat::from_rotation_y(0.4),
                DVec3::ZERO,
                limits,
            )
        };
        let turn = |a: &Spine, b: &Spine| a.rotation(1.).angle_between(b.rotation(1.));
        let (mut last, mut raw, mut drawn) = (None, 0_f64, 0_f64);
        for k in 0..60 {
            // Right over in half a second, and then held.
            let angle = 1.5 + 0.12 * f64::from(k.min(30));
            let now = at(angle).after(last, dt, true);
            if let Some(last) = &last {
                raw = raw.max(turn(&at(angle), &at(angle - 0.12)));
                drawn = drawn.max(turn(&now, last));
            }
            last = Some(now);
        }
        assert!(raw > 1.5, "no jump to begin with: {raw}");
        assert!(drawn < 0.45, "{drawn} rad in a frame");
        assert!(turn(&last.unwrap(), &at(1.5 + 0.12 * 30.)) < 1e-6);
    }
}
