//! Limits in parent space. Swing tips the long axis, twist turns around it.
//! Keeping them separate avoids counting lateral bend as spinal twist.
use super::skeleton::JointLimits;
use glam::{DQuat, DVec3};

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
