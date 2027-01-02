//! Sample the bent and twisted running edge for the skin and for landing spray.
use firn_sim::{
    math::smoothstep,
    ski::{SkiPreset, SkiShape},
    snapshot::{SKI_NODES, SkiNode, SkierMode, Snapshot},
};
use glam::{DQuat, DVec3};

use super::{
    skeleton::{BONE_COUNT, Bone, RigidTransform, SKI_BONES, Skeleton},
    springs::DampedSpring3,
    trunk::Trunk,
};
use crate::fall::normal;

/// Angle of the spring-loaded jaw at the back of the binding, radians.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Heel(f64);

impl Heel {
    pub fn turn(
        &mut self,
        ski: RigidTransform,
        boot: RigidTransform,
        attached: bool,
        rise: f64,
        dt: f64,
    ) -> DQuat {
        // Spring open in about two frames at 60 Hz. Once the ski is
        // back on the snow the last 3 cm of heel travel close the jaw.
        self.0 = if attached {
            0.
        } else if rise < firn_sim::crash::Ragdoll::SKI_RETURN[1] {
            (self.0 + 32. * dt).min(1.)
        } else {
            let lug = DVec3::new(0., -0.10, -0.109);
            let plate = ski.point(firn_sim::skier::ANKLE + lug);
            smoothstep(0., 0.03, boot.point(lug).distance(plate))
        };
        DQuat::from_rotation_x(-self.0)
    }
}

/// Base height and twist about the ski at a distance from the binding.
pub fn sample(nodes: &[SkiNode; SKI_NODES], q: f64) -> (f64, f64) {
    if q <= nodes[0].s {
        return (nodes[0].height, nodes[0].twist);
    }
    if q >= nodes[SKI_NODES - 1].s {
        return (nodes[SKI_NODES - 1].height, nodes[SKI_NODES - 1].twist);
    }
    for i in 0..(SKI_NODES - 1) {
        let a = nodes[i];
        let b = nodes[i + 1];
        if q <= b.s {
            let t = ((q - a.s) / (b.s - a.s).max(1e-6)).clamp(0.0, 1.0);
            return (
                a.height + (b.height - a.height) * t,
                a.twist + (b.twist - a.twist) * t,
            );
        }
    }
    (nodes[SKI_NODES - 1].height, nodes[SKI_NODES - 1].twist)
}

/// One section in the frame of the boot. Only the flex carries momentum,
/// never the binding or the trajectory of a released ski.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Flex {
    spring: Option<DampedSpring3>,
    unloading: Option<DVec3>,
}

impl Flex {
    pub fn section(
        &mut self,
        nodes: &[SkiNode; SKI_NODES],
        s: f64,
        dt: f64,
        unloading: bool,
    ) -> RigidTransform {
        if s == 0. {
            return RigidTransform::IDENTITY;
        }
        let (h, tw) = sample(nodes, s);
        let lo = (s - 0.04).max(nodes[0].s);
        let hi = (s + 0.04).min(nodes[SKI_NODES - 1].s);
        let slope = (sample(nodes, hi).0 - sample(nodes, lo).0) / (hi - lo).max(1e-4);
        let target = DVec3::new(h, -slope.atan(), tw);
        let spring = self
            .spring
            .get_or_insert_with(|| DampedSpring3::new(target));
        // The fall already eases the beam back to rest. Carry the change
        // directly so the spring only settles the offset at handoff.
        if unloading && let Some(last) = self.unloading {
            spring.pos += target - last;
        }
        self.unloading = unloading.then_some(target);
        // A bump pushing up on the base needs a quicker response than
        // chatter or the ski unwinding as the binding releases.
        let push = smoothstep(0.02, 0.10, h - spring.pos.x);
        spring.step(target, 54. + 24. * push, 1., dt);
        let [height, pitch, twist] = spring.pos.to_array();
        RigidTransform::new(
            DVec3::new(0., height, s),
            DQuat::from_rotation_x(pitch) * DQuat::from_rotation_z(twist),
        )
    }
}

/// How the skis on the feet are drawn bent.
#[derive(Clone, Copy, Debug, Default)]
struct Bent {
    sections: [[Flex; SKI_BONES]; 2],
    /// Difference in lateral flex at the two outer stations of each end, m.
    splay: Option<[f64; 4]>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Skis {
    /// Starts again with another body, other skis and another run.
    body: Bent,
    /// Starts again with another run.
    run: [Heel; 2],
}

/// The skis whose mesh is drawn, and whether they are those of the snapshot.
/// While the mesh of other skis is being made, the bend of those says nothing
/// about the ones on the feet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fitted {
    pub skis: SkiPreset,
    pub same: bool,
}

impl Skis {
    pub fn new_body(&mut self) {
        self.body = Bent::default();
    }

    /// Hangs both skis on the fitted boots, or lets them lie where they are.
    pub fn follow(
        &mut self,
        s: &Snapshot,
        skel: &Skeleton,
        on: Fitted,
        trunk: &mut Trunk,
        world: &mut [RigidTransform; BONE_COUNT],
        dt: f64,
    ) {
        let shape = SkiShape::preset(on.skis);
        for side_idx in 0..2 {
            let ski = &s.skis[side_idx];
            let mut ski_tf = RigidTransform::new(ski.pose.p, ski.pose.q);
            let boot = world[[Bone::BootL, Bone::BootR][side_idx].idx()];
            if ski.attached {
                // Keep the entire binding in the boot frame when IK limits
                // a grab. Loose skis have their own independent trajectory.
                ski_tf = RigidTransform::new(boot.point(-firn_sim::skier::ANKLE), boot.q);
                if s.mode == SkierMode::Crashed {
                    trunk.bound(side_idx, ski.pose, ski_tf);
                }
            } else if s.mode == SkierMode::Crashed {
                trunk.loose(side_idx, s.rise, &mut ski_tf);
            }
            let turn = self.run[side_idx].turn(ski_tf, boot, ski.attached, s.rise, dt);
            // The boot presses the arms flat as it seats in the jaw. Each
            // part turns about its own pin, including on a one-ski release.
            let mid = Bone::ski_bone(side_idx, SKI_BONES / 2);
            for part in [
                [Bone::HeelL, Bone::HeelR][side_idx],
                [Bone::BrakeL, Bone::BrakeR][side_idx],
            ] {
                let pivot = skel.local_offset(mid, part);
                world[part.idx()] = ski_tf.compose(RigidTransform::new(pivot, turn));
            }

            // A falling ski still carries its bend and twist as it unloads.
            // One without a profile, or of another length, is drawn unbent.
            let mut bend = ski.nodes;
            let profile = on.same
                && (bend[0].s - shape.tail()).abs() < 0.001
                && (bend[bend.len() - 1].s - shape.tip()).abs() < 0.001;
            for node in &mut bend {
                if profile {
                    // The unloaded shape is already in the mesh.
                    node.height -= shape.base(node.s);
                } else {
                    (node.height, node.twist) = (0., 0.);
                }
            }
            let unloading = profile && s.mode == SkierMode::Crashed;
            for (seg, flex) in self.body.sections[side_idx].iter_mut().enumerate() {
                let bone = Bone::ski_bone(side_idx, seg);
                let along = skel.bind[bone.idx()].p.z;
                let local_tf = flex.section(&bend, along, dt, unloading);
                world[bone.idx()] = ski_tf.compose(local_tf);
            }
        }
    }

    /// On a steep face, pressure can seesaw between two skis on the same
    /// edge. Ease only the changing difference across the snow. Both boots,
    /// the direction of the pair and the bend up off the snow stay put.
    pub fn settle_splay(
        &mut self,
        s: &Snapshot,
        skel: &Skeleton,
        on: Fitted,
        edges: [f64; 2],
        ground: &dyn Fn(f64, f64) -> f64,
        world: &mut [RigidTransform; BONE_COUNT],
        dt: f64,
    ) {
        let last = self.body.splay.take();
        let [a, b] = edges;
        let bank = smoothstep(0.68, 1.03, a.abs().min(b.abs()));
        if bank == 0.
            || a * b <= 0.
            || s.mode != SkierMode::Skiing
            || s.grind.on
            || !s.skis.iter().all(|ski| ski.attached)
            || !on.same
        {
            return;
        }
        // Give the legs back to the flight pose as they lift over a lip.
        let shift = [Bone::BootL, Bone::BootR]
            .into_iter()
            .zip(&s.boots)
            .map(|(b, boot)| world[b.idx()].p.distance(boot.p))
            .fold(0., f64::max);
        let up = normal(ground, s.com);
        let steep = smoothstep(0.26, 0.395, 1. - up.y);
        let share = 0.44 * bank * steep * (1. - smoothstep(0.006, 0.038, shift));
        if share == 0. {
            return;
        }
        let mid = SKI_BONES / 2;
        let [l, r] = [0, 1].map(|side| world[Bone::ski_bone(side, mid).idx()]);
        let across = up
            .cross(l.q * DVec3::Z + r.q * DVec3::Z)
            .normalize_or_zero();
        let stance = (l.p - r.p).dot(across);
        let keep = (-18. * dt).exp();
        let mut next = [0.; 4];
        for (k, seg) in [0, 1, SKI_BONES - 2, SKI_BONES - 1].into_iter().enumerate() {
            let [left, right] = [0, 1].map(|side| Bone::ski_bone(side, seg).idx());
            let gap = (world[left].p - world[right].p).dot(across);
            let spread = gap - stance;
            next[k] = last.map_or(spread, |old| spread + (old[k] - spread) * keep);
            // Taper toward the binding. Never bring close tips any closer.
            let z = skel.bind[left].p.z;
            let limit = 0.10 * z.abs();
            let pull = (next[k] - spread) * share * if seg.abs_diff(mid) == 2 { 0.55 } else { 1. };
            let move_by = pull.clamp(-limit, limit).max(-0.5 * (gap - 0.20).max(0.));
            for (index, d) in [(left, move_by), (right, -move_by)] {
                world[index].p += across * d;
                world[index].q = DQuat::from_axis_angle(up, 1.5 * d / z) * world[index].q;
            }
        }
        self.body.splay = Some(next);
    }
}
