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
        // Bounded elliptical back/collar clearance in chest space: firm behind
        // the jacket spine (`x ~ 0`), curving smoothly to zero at the sides of
        // the neck/shoulders (`|x| -> rx`) so a shoulder-check in switch lets
        // the hair drape down under gravity instead of firing sideways.
        let girth_grow = 1. + 0.11 * skel.girth;
        let rx = 0.21 * skel.scale * girth_grow;
        let clearance = [0.146, 0.176, 0.172];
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
            link.step(wanted, [18., 14., 11.][i], 0.76, dt);
            let reach = offset.length();
            let mut axis = link.pos.normalize_or(wanted);
            // Elliptical depth behind chest centre at the link midpoint/tip.
            let tip_local = chest.q.conjugate() * (anchor + axis * (reach * 0.75) - chest.p);
            let u_x = (tip_local.x / rx).clamp(-1., 1.);
            let u_y = ((tip_local.y / skel.scale - 0.22) / 0.14).clamp(0., 1.);
            let dome_profile = (1. - u_x * u_x).sqrt() * (1. - 0.55 * u_y);
            let room = clearance[i] * skel.scale * girth_grow * dome_profile;
            if room > 0.01 {
                let limit = ((room - (anchor - chest.p).dot(back)) / reach).clamp(-1., 0.86);
                let depth = axis.dot(back);
                if depth < limit {
                    let tangent = (axis - back * depth).normalize_or(DVec3::NEG_Y);
                    axis = tangent * (1. - limit * limit).sqrt() + back * limit;
                    link.vel -= back * link.vel.dot(back).min(0.);
                }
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
