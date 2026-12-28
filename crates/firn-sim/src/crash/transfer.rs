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
    weight: f64,
}

impl Transfer {
    pub(super) fn new(rag: &mut Ragdoll, start: &CrashStart) -> Self {
        let fit = rag.bodies.map(|b| b.pose);
        let mut pose = fit;
        pose[0] = start.pelvis.pose;
        pose[2] = start.upper.pose;
        pose[1] = pose[0].mix(&pose[2], 0.5);
        // Carry the arms, head and pack with the chest. Keep each knee in
        // the plane of the boot, even if the skis have gone different ways.
        for i in [3, 4, 5, 6, 7, 8, 9, 14] {
            let j = rag.joints[i - 1];
            let p = pose[j.parent];
            let q = p.q * (fit[j.parent].q.conjugate() * fit[i].q);
            pose[i] = Pose::new(p.point(j.a) - q * j.b, q);
        }
        for (side, foot) in start.feet.iter().enumerate() {
            let leg = 10 + 2 * side;
            let hip = pose[0].point(rag.joints[leg - 1].a);
            let ankle = foot.pose.point(ANKLE);
            let [thigh, shin] = rise::leg(hip, ankle, foot.pose.forward());
            pose[leg] = Pose::new(hip - thigh * (DVec3::Y * 0.215), thigh);
            pose[leg + 1] = Pose::new(ankle + shin * (DVec3::Y * 0.215), shin);
            pose[SKI + side] = foot.pose;
        }
        let local = core::array::from_fn(|i| {
            let b = &mut rag.bodies[i];
            b.pose = pose[i];
            b.centre = pose[i].inv_point(fit[i].p);
            Pose::new(b.centre, pose[i].q.conjugate() * fit[i].q)
        });
        Self { local, weight: 1. }
    }

    fn turn(&self, i: usize) -> DQuat {
        DQuat::IDENTITY.lerp(self.local[i].q, self.weight)
    }

    pub(super) fn axes(&self, i: usize, b: &Body) -> DQuat {
        (b.pose.q * self.turn(i)).normalize()
    }

    /// Work in the mass frames for the joint solve only. Both the incoming
    /// and outgoing collision queries use the real, moving contact points.
    pub(super) fn centres(&self, bodies: &mut [Body; N]) {
        for (i, b) in bodies.iter_mut().enumerate() {
            b.pose = Pose::new(b.com(), self.axes(i, b));
            b.centre = DVec3::ZERO;
        }
    }

    pub(super) fn surfaces(&mut self, bodies: &mut [Body; N], elapsed: f64) -> bool {
        self.weight = 1. - smoothstep(0., LOAD, elapsed);
        if self.weight == 0. {
            return false;
        }
        for (i, b) in bodies.iter_mut().enumerate() {
            b.centre = self.local[i].p * self.weight;
            b.pose.q = (b.pose.q * self.turn(i).conjugate()).normalize();
            b.pose.p -= b.pose.q * b.centre;
        }
        true
    }
}

impl Ragdoll {
    pub(super) fn axes(&self, i: usize) -> DQuat {
        let b = &self.bodies[i];
        self.transfer.as_ref().map_or(b.pose.q, |t| t.axes(i, b))
    }
}
