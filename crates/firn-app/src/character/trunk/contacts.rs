//! Clearance at the end of a fit. A knee, the back of a rucksack or
//! the toe of an empty boot can lead the underlying joint around a tree.
use firn_sim::{ski::SkiShape, skier::ANKLE, terrain::Obstacle};
use glam::DVec3;

use super::{BOOTS, Dimensions, closest};
use crate::character::skeleton::{BONE_COUNT, Bone, RigidTransform};

pub(super) struct Contacts<'a> {
    pub world: &'a [RigidTransform; BONE_COUNT],
    pub trees: [Option<Obstacle>; 2],
    pub shape: &'a SkiShape,
    pub bound: [bool; 2],
}

fn sole(foot: RigidTransform) -> [DVec3; 2] {
    [-0.064, 0.144].map(|z| foot.point(DVec3::new(0., -0.065, z)))
}

const BOOT_RADIUS: f64 = 0.117;

impl Contacts<'_> {
    /// Cover the outside of the dressed skier with small overlapping
    /// spheres. The pack is skinned to the back all the way to the belt.
    pub fn body(
        &self,
        push: DVec3,
        mut stop: DVec3,
        size: Dimensions,
        knees: Option<[DVec3; 2]>,
    ) -> DVec3 {
        use Bone::{Head, Pelvis, ShankL, ShankR, Spine1, Spine2, Spine3, ThighL, ThighR};
        let scale = size.scale;
        let joint = |bone: Bone| self.world[bone.idx()];
        for tree in self.trees.into_iter().flatten() {
            let relative = push - tree.position;
            let mut guard = |at: DVec3, radius: f64| {
                let delta = (at + relative).with_y(0.) + stop;
                let need = tree.radius + radius - delta.length();
                if need > 0. {
                    stop += delta.normalize_or_zero() * need;
                }
            };
            for (i, knee) in [ShankL, ShankR].into_iter().enumerate() {
                let hip = joint([ThighL, ThighR][i]).p;
                let leg = joint(knee).p;
                // A bent knee can pass the trunk first, even with both
                // skis pointing safely along the opening.
                if let Some(speeds) = knees {
                    let v = speeds[i].with_y(0.);
                    let to = (leg + relative).with_y(0.);
                    let lead = (-to.dot(v) / v.length_squared().max(1e-6)).clamp(0., 0.043);
                    guard(leg + v * lead, 0.129 * scale);
                }
                let radius = if self.bound[i] { 0.119 } else { 0.129 };
                guard(leg, radius * scale);
                guard(leg.lerp(hip, 0.35), 0.118 * scale);
                if !self.bound[i] {
                    for p in sole(joint(BOOTS[i])) {
                        guard(p, BOOT_RADIUS);
                    }
                }
            }
            if size.pack {
                for bone in [Pelvis, Spine1, Spine2] {
                    for x in [-0.064, 0.064] {
                        guard(
                            joint(bone).point(DVec3::new(x, 0.063, -0.19) * scale),
                            0.112 * scale,
                        );
                    }
                }
            }
            for x in [-0.173, 0.173] {
                guard(
                    joint(Spine3).point(DVec3::new(x, 0.025, 0.) * scale),
                    0.11 * scale,
                );
            }
            guard(joint(Head).point(DVec3::Y * (0.10 * scale)), 0.16 * scale);
        }
        stop
    }

    /// Keep the part of a slide tangent to the bark. In the tumble the
    /// ski spring is already braking against it. During the rise take
    /// up the last millimetres of travel at the nearest edge.
    pub fn edge(&self, push: DVec3, mut slide: DVec3, rolling: bool) -> DVec3 {
        for (i, bone) in BOOTS.into_iter().enumerate() {
            if !self.bound[i] {
                continue;
            }
            let foot = self.world[bone.idx()];
            for tree in self.trees.into_iter().flatten() {
                let base = foot.point(-ANKLE) + push - tree.position;
                let d = closest(self.shape, base, foot.q * DVec3::Z);
                let gap = d.length() - tree.radius - super::clearance::STOP_RADIUS;
                let room = if rolling { gap.max(0.) } else { gap };
                let out = d.normalize_or_zero();
                slide += out * (-slide.dot(out) - room).max(0.);
            }
        }
        slide
    }

    /// Room for the hips, chest and head. In a narrow opening a ski that
    /// has to clear one trunk must not push the head into the other.
    pub fn torso(&self, push: DVec3, mut slide: DVec3, pad: f64) -> DVec3 {
        use Bone::{Head, Pelvis, Spine3};
        let [hip, chest, head] = [Pelvis, Spine3, Head].map(|b| self.world[b.idx()].p + push);
        for _ in 0..3 {
            for tree in self.trees.into_iter().flatten() {
                for (from, to, radius) in [(hip, chest, 0.21), (chest, head, 0.16)] {
                    let start = (from + slide - tree.position).with_y(0.);
                    let line = (to - from).with_y(0.);
                    let t = (-start.dot(line) / line.length_squared().max(1e-6)).clamp(0., 1.);
                    let d = start + line * t;
                    let need = tree.radius + radius + pad - d.length();
                    slide += d.normalize_or_zero() * need.max(0.);
                }
            }
        }
        slide
    }

    /// With both skis off, a boot can lead the entire slide.
    pub fn legs(&self, push: DVec3, mut slide: DVec3) -> DVec3 {
        let mut keep_out = |tree: Obstacle, p: DVec3, pad: f64| {
            let d = (p + push + slide - tree.position).with_y(0.);
            slide += d.normalize_or_zero() * (tree.radius + pad - d.length()).max(0.);
        };
        let loose = self.bound == [false, false];
        if loose {
            for bone in BOOTS {
                for tree in self.trees.into_iter().flatten() {
                    for p in sole(self.world[bone.idx()]) {
                        keep_out(tree, p, BOOT_RADIUS);
                    }
                }
            }
        }
        for tree in self.trees.into_iter().flatten() {
            for (knee, boot) in [Bone::ShankL, Bone::ShankR].into_iter().zip(BOOTS) {
                keep_out(tree, self.world[knee.idx()].p, 0.119);
                keep_out(tree, self.world[boot.idx()].p, 0.148);
            }
        }
        // With both legs folded across the opening, one boot can push the
        // other shin against a tree, even though both joints are clear.
        if loose {
            for tree in self.trees.into_iter().flatten() {
                for (knee, boot) in [Bone::ShankL, Bone::ShankR].into_iter().zip(BOOTS) {
                    let leg = self.world[knee.idx()].p;
                    let shin = (self.world[boot.idx()].p - leg).with_y(0.);
                    let d = (leg + push + slide - tree.position).with_y(0.);
                    let t = (-d.dot(shin) / shin.length_squared().max(1e-6)).clamp(0., 1.);
                    let delta = d + shin * t;
                    slide +=
                        delta.normalize_or_zero() * (tree.radius + 0.101 - delta.length()).max(0.);
                }
            }
        }
        slide
    }
}
