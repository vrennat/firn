//! The physical fall uses rigid bodies. The visible helmet, boot toe and
//! ski edges extend past them. Support those parts on the local snow plane
//! while fitting the skeleton, leaving the simulation's sinkage in powder.
use firn_sim::{
    math::smoothstep,
    ski::{SkiPreset, SkiShape},
    skier::ANKLE,
    snapshot::Snapshot,
    terrain::Terrain,
};
use glam::{DQuat, DVec3};

use super::BOOTS;
use crate::character::{
    joints::socket,
    skeleton::{BONE_COUNT, Bone, JointLimits, RigidTransform},
};

#[derive(Clone, Copy, Debug, Default)]
pub struct Snow {
    pub up: DVec3,
    level: f64,
    pub firm: f64,
}

impl Snow {
    pub(super) fn under(at: DVec3, hill: &dyn Terrain) -> Self {
        let surface = hill.surface(at.x, at.z);
        let up = surface.normal();
        let hardness = hill.appearance(at.x, at.z).hardness;
        Self {
            up,
            level: at.with_y(surface.height).dot(up),
            firm: 1. - crate::poles::give(f64::from(hardness)),
        }
    }

    pub(super) fn height(&self, p: DVec3) -> f64 {
        p.dot(self.up) - self.level
    }

    /// Set the support under each ankle before fitting the knee. A ski
    /// rolled on edge needs the width of the shovel too. A free foot only
    /// needs room for the sole, wherever its ski has gone.
    pub fn feet(&self, s: &Snapshot, boots: &mut [RigidTransform; 2], skis: SkiPreset) {
        if self.firm <= 0. {
            return;
        }
        let shape = SkiShape::preset(skis);
        let weight = self.firm * (1. - smoothstep(0.76, 0.98, s.rise));
        for (foot, ski) in boots.iter_mut().zip(&s.skis) {
            let n = foot.q.conjugate() * self.up;
            let base = ANKLE.dot(n);
            let sole = (base - 0.030 * n.y.abs() + 0.17 * n.z.abs()).max(0.07);
            let bottom = if ski.attached {
                let end = (shape.wide_tail * n.z).max(-shape.wide_tip * n.z);
                sole.max(base + end + 0.05 * n.x.abs())
            } else {
                sole
            };
            // Leave a centimetre for an edge to bite. Bound the lift as a
            // ski flips over, when only the ends can meet the snow.
            let lift = (bottom - self.height(foot.p) - 0.010).clamp(0., 0.14);
            foot.p += self.up * (lift * weight);
        }
    }

    /// On the back the pack takes weight until the shoulders roll up.
    pub fn back(&self, hip: &mut RigidTransform, chest: DQuat, pack: bool) {
        if self.firm <= 0. {
            return;
        }
        let mut room = 0.18;
        if pack {
            let n = chest.conjugate() * self.up;
            room += 0.08 * smoothstep(0.3, 0.85, n.z) * (1. - smoothstep(0.08, 0.60, n.y));
        }
        hip.p += self.up * (self.firm * (room - self.height(hip.p)).clamp(0., 0.09));
    }

    /// A loose boot follows the folded shin. Swing the whole bent leg
    /// about the hip if the toe digs in, then let the step take over.
    pub fn free_foot(
        &self,
        world: &mut [RigidTransform; BONE_COUNT],
        side: usize,
        loose: f64,
        limits: JointLimits,
    ) {
        if loose <= 0. || self.firm <= 0. {
            return;
        }
        let foot = world[BOOTS[side].idx()];
        let n = foot.q.conjugate() * self.up;
        let z = if n.z < 0. { 0.195 } else { -0.109 };
        let end = foot.point(DVec3::new(0., -0.10, z));
        let depth = 0.038 * n.x.abs() - self.height(end);
        if depth <= 0. {
            return;
        }
        let thigh = [Bone::ThighL, Bone::ThighR][side];
        let shin = [Bone::ShankL, Bone::ShankR][side];
        let upper = world[thigh.idx()];
        let hips = world[Bone::Pelvis.idx()].q;
        let want = self.lift(end - upper.p, depth * loose, 0.32);
        let allowed = socket(hips.conjugate() * want * upper.q, true, limits);
        let turn = hips * allowed * upper.q.conjugate();
        rotate(world, &[thigh, shin, BOOTS[side]], upper.p, turn);
    }

    /// Get the shell off the snow with the shoulders. Moving only the
    /// head here would open a gap at the neck.
    pub(super) fn helmet(&self, world: &mut [RigidTransform; BONE_COUNT]) {
        use Bone::{Head, Neck, Pack, Pelvis, Spine1, Spine2, Spine3};
        let centre = world[Head.idx()].point(DVec3::new(0., 0.100, -0.011));
        let depth = 0.132 - self.height(centre);
        if depth > 0. && self.firm > 0. {
            let hip = world[Pelvis.idx()].p;
            let turn = self.lift(centre - hip, depth, 0.23);
            rotate(
                world,
                &[Spine1, Spine2, Spine3, Neck, Head, Pack],
                hip,
                turn,
            );
        }
    }

    /// The lever vanishes when directly under the joint. Reduce the
    /// correction there to avoid flipping the limb to the opposite side.
    fn lift(&self, reach: DVec3, depth: f64, limit: f64) -> DQuat {
        let axis = reach.cross(self.up);
        let angle = self.firm * depth / (axis.length_squared() + 0.012);
        DQuat::from_scaled_axis((axis * angle).clamp_length_max(limit))
    }
}

fn rotate(world: &mut [RigidTransform; BONE_COUNT], parts: &[Bone], pivot: DVec3, turn: DQuat) {
    for part in parts {
        let joint = &mut world[part.idx()];
        joint.p = pivot + turn * (joint.p - pivot);
        joint.q = turn * joint.q;
    }
}
