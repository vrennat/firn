//! Turn through a narrow opening before the head and ski tails reach it.
use firn_sim::{math::smoothstep, snapshot::Snapshot, terrain::Obstacle};
use glam::{DQuat, DVec3};

use super::{CORE, Trunk};
use crate::character::skeleton::{BONE_COUNT, Bone, RigidTransform};

#[derive(Clone, Copy, Debug)]
pub(super) struct Gap {
    across: DVec3,
    half: f64,
    weight: f64,
}

impl Trunk {
    /// Share the turn between the ski tips and the skier. Only centre
    /// the hips when their path actually takes them between both trunks.
    pub(super) fn through(
        &mut self,
        s: &Snapshot,
        trees: [Obstacle; 2],
        at: DVec3,
        recoil: DVec3,
    ) -> DVec3 {
        let [left, right] = trees;
        let line = (right.position - left.position).with_y(0.);
        let Some(across) = line.try_normalize() else {
            return recoil;
        };
        let half = (line.length() - left.radius - right.radius) * 0.5;
        let middle = left.position + across * (left.radius + half);
        let offset = (at - middle).with_y(0.);
        let width = offset.dot(across).abs();
        let depth = offset.cross(across).y.abs();
        let weight = (1. - smoothstep(0.92, 1.24, half))
            * (1. - smoothstep(0.02, 0.50, width - half))
            * (1. - smoothstep(0.84, 1.26, depth))
            * (1. - smoothstep(0.47, 0.69, s.rise));
        if weight <= 0. {
            return recoil;
        }

        // The hips can be spilling back uphill or slipping downhill.
        // Allow a little more lead on the approach from uphill.
        let hip = s.pelvis.p;
        let distance = |p: DVec3| (p - middle).cross(across).y;
        let from = distance(hip + self.recoil.pos);
        let to = distance(hip + recoil + s.velocity.with_y(0.) * 0.085);
        let near = if from * to < 0. {
            0.
        } else {
            from.abs().min(to.abs())
        };
        let downhill = across.cross(DVec3::Y).dot(self.snow.up).signum();
        let lead = if from * downhill < 0. { 0.19 } else { 0. };
        let weight = weight * (1. - smoothstep(0.77 + lead, 1.25 + lead, near));
        if weight <= 0. {
            return recoil;
        }
        self.gap = Some(Gap {
            across,
            half,
            weight,
        });
        let centre = across * (middle - hip).dot(across) + recoil.reject_from(across) * 0.5;
        recoil.lerp(centre, weight * 0.5)
    }

    /// Start the cuff turn before fitting the knee. Keep the end already
    /// leading through the gap in front, even if the foot is sliding tail first.
    pub fn steer(&self, s: &Snapshot, boots: &mut [RigidTransform; 2], last: [Option<DQuat>; 2]) {
        let Some(gap) = self.gap else { return };
        let along = gap.across.cross(DVec3::Y);
        let facing = |q: DQuat| (q * DVec3::Z).with_y(0.).normalize_or_zero();
        for (i, boot) in boots.iter_mut().enumerate() {
            if s.skis[i].attached {
                let old = facing(last[i].unwrap_or(boot.q));
                let goal = along * old.dot(along).signum();
                let way = facing(boot.q);
                let angle = way.cross(goal).y.atan2(way.dot(goal));
                let yaw = angle.clamp(-1.3, 1.3) * gap.weight;
                boot.q = DQuat::from_axis_angle(self.snow.up, yaw) * boot.q;
            }
        }
    }

    /// Lead with the shoulders. Turning about the slope normal keeps the
    /// hips and both boots at the same height above the local snow plane.
    pub(super) fn tuck(&mut self, s: &Snapshot, world: &mut [RigidTransform; BONE_COUNT], dt: f64) {
        use Bone::{BootL, BootR, Head, Pelvis};
        let at = |b: Bone| world[b.idx()].p;
        let hip = at(Pelvis);
        let turn = self.gap.map_or(0., |gap| {
            let along = gap.across.cross(DVec3::Y);
            let downhill = along * along.dot(self.snow.up).signum();
            let feet = (at(BootL) + at(BootR)) * 0.5;
            let upper = at(Head) - hip.lerp(feet, 0.55);
            // Prefer the fall line, unless we are already well on the way
            // through head first uphill. Remember part of the last turn
            // so a small change in lean can't reverse it.
            let facing = DQuat::from_axis_angle(self.snow.up, self.swivel.pos * 0.5) * upper;
            let goal = if facing.dot(downhill) < -0.32 {
                -downhill
            } else {
                downhill
            };
            let aim = upper.cross(goal).y.atan2(upper.dot(goal));
            let side_on = smoothstep(0.12, 0.58, upper.dot(gap.across).abs());
            // A single free leg swings wider as it comes back under the hip.
            let one = s.skis[0].attached != s.skis[1].attached;
            let narrow = 1. - smoothstep(0.57, if one { 0.93 } else { 0.81 }, gap.half);
            let ease = 1. - smoothstep(0.26, 0.45, s.rise);
            aim.clamp(-1.34, 1.34) * narrow * side_on * ease * gap.weight
        });
        let last = self.swivel.pos;
        self.swivel
            .step(last + (turn - last).clamp(-0.48, 0.48), 22., 1., dt);
        if self.swivel.pos.abs() < 0.001 {
            return;
        }

        // Finish the turn before a loose boot starts lining up with a ski.
        let scale = if s.skis.iter().all(|ski| ski.attached) {
            1.
        } else {
            1. - smoothstep(0.25, 0.42, s.rise)
        };
        let yaw = DQuat::from_axis_angle(self.snow.up, self.swivel.pos * scale);
        for bone in CORE {
            let joint = &mut world[bone.idx()];
            joint.p = hip + yaw * (joint.p - hip);
            // Attached boots have already picked their own heading in steer.
            if !(bone == BootL && s.skis[0].attached || bone == BootR && s.skis[1].attached) {
                joint.q = yaw * joint.q;
            }
        }
    }
}
