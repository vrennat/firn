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
        // In switch the torso shields the upper back and splits airflow around
        // the shoulders rather than blowing hair straight upward.
        let speed = wind.length();
        let forward = world[Bone::Pelvis.idx()].q * DVec3::Z;
        let reverse = (wind.dot(forward) / speed.max(1.)).clamp(0., 1.);
        let chest_right = chest.q * DVec3::X;
        let side_flow = chest_right
            * (anchor - chest.p).dot(chest_right).signum()
            * (0.14 * speed).min(1.6)
            * reverse;
        let drag = wind * ((0.048 * speed).min(1.05) * (1. - 0.84 * reverse)) + side_flow;
        // Real gravity weight dominates at rest and in switch; no constant
        // horizontal `back * 3` push forcing the tail out like a stiff rod.
        let pull = DVec3::NEG_Y * 9.81 + inertia * 0.34 + swing * 3.2;
        // The upper back with the hood that lies on it, as an egg around the chest.
        // Hair slides over it and never through it.
        let broad = skel.scale * (1. + 0.11 * skel.girth);
        let egg = DVec3::new(0.20 * broad, 0.165 * skel.scale, 0.185 * broad);
        let middle = chest.point(DVec3::NEG_Z * 0.035 * skel.scale);
        let stream = (-wind.dot(forward) / 10.).clamp(0., 1.);
        let push = |p: DVec3| {
            let q = chest.q.conjugate() * (p - middle);
            let deep = (q / egg).length();
            // Before the middle of it is the neck, so there only the way back is free. The
            // wind of a run takes hair from a shoulder to the middle of the back.
            let free = -0.12 + 1.2 * q.x.abs() / broad * (1. - stream);
            let way = DVec3::new(q.x * (1. - 0.3 * stream), q.y, q.z.min(free * broad));
            (deep < 1.).then(|| chest.q * (way / (way / egg).length().max(0.3) - q))
        };
        let mut previous = back * 0.45 + DVec3::NEG_Y * 0.89;
        for (i, (bone, offset)) in [
            (Bone::Hair0, skel.local_offset(Bone::Hair0, Bone::Hair1)),
            (Bone::Hair1, skel.local_offset(Bone::Hair1, Bone::Hair2)),
            (Bone::Hair2, DVec3::NEG_Y * 0.085 * skel.scale),
        ]
        .into_iter()
        .enumerate()
        {
            let link = &mut links[i];
            let force = pull + drag * [0.42, 0.78, 1.][i] + previous * [1.1, 1.4, 0.9][i];
            let wanted = force.normalize_or(DVec3::NEG_Y);
            let old = link.pos;
            link.step(wanted, [18., 14., 11.][i], 0.76, dt);
            let reach = offset.length();
            let mut axis = link.pos.normalize_or(wanted);
            for share in [0.5, 1.] {
                let p = anchor + axis * reach * share;
                if let Some(out) = push(p) {
                    axis = (p + out - anchor).normalize_or(axis);
                    let out = out.normalize_or_zero();
                    link.vel -= out * link.vel.dot(out).min(0.);
                }
            }
            // Around a shoulder it slides, and does not jump.
            axis = (old + (axis - old).clamp_length_max(9. * dt)).normalize_or(axis);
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
