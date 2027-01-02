//! The ski solver locates the waist, upper body and boot soles. The joint
//! solver locates mass centres. They are different points, even on a straight
//! glide. Keep the contact frames on the incoming skier while the limbs load.
//! Changing a frame never imparts a velocity or asks a binding to carry torque.
use super::*;
use crate::math::smoothstep;

// The boot shell and jacket settle onto the articulated skeleton during the
// first compression. End before the earliest possible recovery.
const LOAD: f64 = 0.16;

#[derive(Clone, Debug)]
pub(super) struct Transfer {
    // Mass centre and joint axes, in each incoming contact frame.
    local: [Pose; N],
    // Current joint axes, before fitting the contact frames. Keeping the
    // two separate lets us limit a visible limb without torquing the ski.
    axes: [DQuat; N],
    weight: f64,
}

/// The incoming skier has one chest frame. Share its twist between
/// the two links, within the same 45 degree turn as the visible spine.
/// Keep the incoming tilt and both mass centres.
fn spine_turn(parent: DQuat, child: DQuat) -> DQuat {
    const STOP: f64 = core::f64::consts::FRAC_PI_8;
    let (swing, _, twist) = joints::swing_twist(parent.conjugate() * child);
    if twist.abs() <= STOP {
        return child;
    }
    (parent * swing * DQuat::from_rotation_y(twist.clamp(-STOP, STOP))).normalize()
}

/// Passive excursions can exceed the narrower range used for actively
/// pulling the leg. Keep the hard stops in pelvis space so a deep squat
/// does not trade extra twist for forward flexion.
fn hip_limit(index: usize, relative: DQuat) -> DQuat {
    let side = if index == 10 { 1. } else { -1. };
    let (_, swing, twist) = joints::swing_twist(relative);
    let flex = swing.x.clamp(-2.18, 0.35);
    let out = (swing.z * side).clamp(-0.58, 0.87) * side;
    let turn = twist.clamp(-rig::HIP_TURN, rig::HIP_TURN);
    if flex == swing.x && out == swing.z && turn == twist {
        return relative;
    }
    DQuat::from_scaled_axis(DVec3::new(flex, 0., out)) * DQuat::from_rotation_y(turn)
}

/// The angle at the knee fixes the reach but leaves one freedom: the
/// plane the knee folds in. Swivel the entire leg about the hip-to-ankle
/// line towards the closest legal hip before giving up any reach.
fn leg(rag: &Ragdoll, index: usize, pelvis: Pose, boot: Pose) -> [Pose; 2] {
    let hip = pelvis.point(rag.joints[index - 1].a);
    let ankle = boot.point(ANKLE);
    let [mut thigh, shin] = rise::leg(hip, ankle, boot.forward());
    let bend = rag.joints[index].limit.project(thigh.conjugate() * shin);
    let line = (hip - ankle).normalize_or(pelvis.up());
    let legal = |q| pelvis.q * hip_limit(index, pelvis.q.conjugate() * q);
    for _ in 0..5 {
        // The twist part of the corrective rotation leaves both ends
        // where they were. Its swing would move the boot.
        let turn = legal(thigh) * thigh.conjugate();
        let v = line * line.dot(turn.xyz());
        if v.length_squared() < 1e-10 {
            break;
        }
        thigh = DQuat::from_xyzw(v.x, v.y, v.z, turn.w).normalize() * thigh;
    }
    let thigh = legal(thigh);
    let shin = thigh * bend;
    let half = DVec3::Y * 0.215;
    // A leg can already be stretched beyond reach when a split trips
    // the fall detector. Keep one knee and share that residual between
    // the boot shell and the hip as the stiffer joint chain takes over.
    let knee = (hip + ankle) * 0.5 + (shin * half - thigh * half);
    [
        Pose::new(knee + thigh * half, thigh),
        Pose::new(knee - shin * half, shin),
    ]
}

impl Transfer {
    pub(super) fn new(rag: &mut Ragdoll, start: &CrashStart) -> Self {
        let fit = rag.bodies.map(|b| b.pose);
        let mut pose = fit;
        pose[0] = start.pelvis.pose;
        pose[2] = start.upper.pose;
        pose[1] = pose[0].mix(&pose[2], 0.5);
        let abdomen = spine_turn(pose[0].q, pose[1].q);
        if abdomen != pose[1].q {
            let half = pose[0].q.conjugate() * abdomen;
            pose[1].q = abdomen;
            pose[2].q = (pose[1].q * half).normalize();
        }
        // Carry the arms, head and pack with the chest.
        for i in [3, 4, 5, 6, 7, 8, 9, 14] {
            let j = rag.joints[i - 1];
            let p = pose[j.parent];
            let q = p.q * (fit[j.parent].q.conjugate() * fit[i].q);
            pose[i] = Pose::new(p.point(j.a) - q * j.b, q);
        }
        for (side, foot) in start.feet.iter().enumerate() {
            let i = 10 + 2 * side;
            [pose[i], pose[i + 1]] = leg(rag, i, pose[0], foot.pose);
            pose[SKI + side] = foot.pose;
        }
        let local = core::array::from_fn(|i| {
            let b = &mut rag.bodies[i];
            b.pose = pose[i];
            b.centre = pose[i].inv_point(fit[i].p);
            Pose::new(b.centre, pose[i].q.conjugate() * fit[i].q)
        });
        Self {
            local,
            axes: fit.map(|p| p.q),
            weight: 1.,
        }
    }

    fn turn(&self, i: usize) -> DQuat {
        DQuat::IDENTITY.lerp(self.local[i].q, self.weight)
    }

    /// Work in the mass frames for the joint solve only. Both the incoming
    /// and outgoing collision queries use the real, moving contact points.
    pub(super) fn centres(&self, bodies: &mut [Body; N]) {
        for (i, b) in bodies.iter_mut().enumerate() {
            b.pose = Pose::new(b.com(), self.axes[i]);
            b.centre = DVec3::ZERO;
        }
    }

    pub(super) fn surfaces(
        &mut self,
        bodies: &mut [Body; N],
        joints: &[Joint; N - 1],
        elapsed: f64,
    ) -> bool {
        self.weight = 1. - smoothstep(0., LOAD, elapsed);
        if self.weight == 0. {
            return false;
        }
        for i in 0..N {
            self.axes[i] = bodies[i].pose.q;
            let mut q = (self.axes[i] * self.turn(i).conjugate()).normalize();
            // The frames can turn by different amounts in a twisting
            // landing. Never twist a knee or an elbow between them.
            if i == 1 || i == 2 {
                q = spine_turn(bodies[i - 1].pose.q, q);
            } else if (3..SKI).contains(&i) {
                let j = joints[i - 1];
                let parent = bodies[j.parent].pose.q;
                let rel = parent.conjugate() * q;
                let turn = if matches!(i, 10 | 12) {
                    hip_limit(i, rel)
                } else {
                    j.limit.project(rel)
                };
                q = (parent * turn).normalize();
            }
            let b = &mut bodies[i];
            b.centre = self.local[i].p * self.weight;
            b.pose.q = q;
            b.pose.p -= b.pose.q * b.centre;
        }
        true
    }
}

impl Ragdoll {
    pub(super) fn axes(&self, i: usize) -> DQuat {
        let b = &self.bodies[i];
        self.transfer.as_ref().map_or(b.pose.q, |t| t.axes[i])
    }
}
