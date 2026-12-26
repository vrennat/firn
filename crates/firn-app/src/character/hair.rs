//! The elastic follows the head. Below it, each lock hangs in world space
//! so looking over a shoulder cannot compound the twist down the tail.

use super::skeleton::{BONE_COUNT, Bone, RigidTransform, Skeleton};
use super::springs::DampedSpring3;
use glam::{DQuat, DVec3};

#[derive(Clone, Debug, Default)]
pub(super) struct Hair {
    links: Option<[DampedSpring3; 3]>,
    nape: DVec3,
}

impl Hair {
    pub fn solve(
        &mut self,
        skel: &Skeleton,
        world: &mut [RigidTransform; BONE_COUNT],
        wind: DVec3,
        inertia: DVec3,
        dt: f64,
    ) {
        let head = world[Bone::Head.idx()];
        let chest = world[Bone::Spine3.idx()];
        let back = chest.q * DVec3::NEG_Z;
        let mut anchor = head.point(skel.local_offset(Bone::Head, Bone::Hair0));
        // Account for a moving tie separately from the skier's acceleration.
        // Working relative to the shoulders also makes camera cuts harmless.
        let nape = anchor - chest.p;
        let swing = if self.links.is_some() {
            ((self.nape - nape) / dt).clamp_length_max(2.)
        } else {
            DVec3::ZERO
        };
        self.nape = nape;
        let links = self
            .links
            .get_or_insert([DampedSpring3::new(DVec3::NEG_Y); 3]);
        // In switch the wind presses the hair against the coat. Most of that
        // flow goes around the shoulders. Exposed ends feel more drag.
        let speed = wind.length();
        let forward = world[Bone::Pelvis.idx()].q * DVec3::Z;
        let reverse = (wind.dot(forward) / speed.max(1.)).clamp(0., 1.);
        let drag = wind * ((0.043 * speed).min(0.92) * (1. - 0.90 * reverse));
        let pull = DVec3::NEG_Y * 9.81 + inertia * 0.32 + swing * 4.;
        // The collar curves around the neck. When looking over a
        // shoulder the first link can hang alongside it.
        let side = (nape.dot(chest.q * DVec3::X).abs() / skel.scale).min(0.078);
        let clearance = [
            0.138 - 0.65 * side,
            0.165 - 0.13 * side,
            0.158 - 0.10 * side,
        ];
        let mut previous = back;
        for (i, (bone, offset)) in [
            (Bone::Hair0, skel.local_offset(Bone::Hair0, Bone::Hair1)),
            (Bone::Hair1, skel.local_offset(Bone::Hair1, Bone::Hair2)),
            (Bone::Hair2, DVec3::NEG_Y * 0.085 * skel.scale),
        ]
        .into_iter()
        .enumerate()
        {
            let link = &mut links[i];
            let force = pull + drag * [0.44, 0.78, 1.][i] + previous * [3., 4., 2.][i];
            let wanted = force.normalize_or(DVec3::NEG_Y);
            link.step(wanted, [19., 15., 12.][i], 0.68, dt);
            let reach = offset.length();
            let mut axis = link.pos.normalize_or(wanted);
            // Fixed length contact against the collar and back. Remove the
            // inward velocity on contact, retaining lateral swing and sag.
            let room = clearance[i] * skel.scale * (1. + 0.09 * skel.girth);
            let limit = ((room - (anchor - chest.p).dot(back)) / reach).clamp(-1., 0.94);
            let depth = axis.dot(back);
            if depth < limit {
                let tangent = (axis - back * depth).normalize_or(chest.q * DVec3::NEG_Y);
                axis = tangent * (1. - limit * limit).sqrt() + back * limit;
                link.vel -= back * link.vel.dot(back).min(0.);
            }
            link.pos = axis;
            link.vel -= axis * link.vel.dot(axis);
            let frame = head.q.slerp(chest.q, [0.25, 0.65, 1.][i]);
            let q = DQuat::from_rotation_arc(frame * (offset / reach), axis) * frame;
            world[bone.idx()] = RigidTransform::new(anchor, q);
            anchor += axis * reach;
            previous = axis;
        }
    }
}
