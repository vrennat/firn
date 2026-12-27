//! The skier of the wardrobe: stands at ease on a block of snow and turns.

use super::draw::{Fitting, Shown};
use super::people::plinth;
use super::{AnimView, Animator, Look};
use firn_sim::{
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset,
    snapshot::Snapshot,
    snow::SnowPreset,
    test_hill::Plane,
};
use glam::{DQuat, DVec3, Mat4};
use std::sync::LazyLock;

pub struct Model {
    animator: Animator,
    standing: Snapshot,
}

static GROUND: LazyLock<Plane> = LazyLock::new(|| Plane::preset(0., SnowPreset::FirmGroomed));
static TUNING: LazyLock<super::CharacterTuning> = LazyLock::new(Default::default);

impl Model {
    pub fn new(skis: SkiPreset) -> Self {
        // The real skier on level snow, so that boots, skis and hands are
        // where they are when a run begins.
        let spawn = Spawn {
            x: 0.,
            z: 0.,
            heading: DVec3::Z,
            speed: 0.,
        };
        let setup = Setup {
            ski: skis,
            ..Default::default()
        };
        // On a level block the starting stance already balances over the
        // boots. Bend the knees and lean forward a little for the picture.
        let mut standing = Sim::new(&*GROUND, spawn, setup).snapshot().clone();
        standing.events.clear();
        standing.pelvis.p += DVec3::new(0., -0.030, 0.018);
        standing.pelvis.q = DQuat::from_rotation_x(0.045) * standing.pelvis.q;
        standing.upper.p += DVec3::new(0., -0.038, 0.052);
        standing.upper.q = DQuat::from_rotation_x(0.115) * standing.upper.q;
        let mut animator = Animator::new(&TUNING);
        // A breeze from ahead and a little from the side.
        animator.air = firn_sim::air::Air {
            mean: DVec3::new(-2.2, 0., -3.4),
            gusts: 0.7,
            change: 0.,
            seed: 5,
        };
        Self { animator, standing }
    }

    /// The skier `dt` seconds on, in the middle of a block of snow at `at` and
    /// turned by `turn` radians from +Z toward +X.
    pub(crate) fn show(
        &mut self,
        fitting: Fitting,
        look: &Look,
        dt: f64,
        at: DVec3,
        turn: f64,
    ) -> Shown {
        self.animator.fitting = fitting;
        self.animator.requested = *look;
        self.standing.time += dt;
        let ground = |_: f64, _: f64| 0.;
        let view = AnimView {
            ground: &ground,
            look_ahead: None,
            dt,
        };
        let mut pose = self.animator.update(&self.standing, &view);
        let [left, right] = self.standing.boots.map(|b| b.p);
        let middle = DVec3::new((left.x + right.x) * 0.5, 0., (left.z + right.z) * 0.5);
        let q = DQuat::from_rotation_y(turn);
        pose.origin = at + q * (pose.origin - middle);
        let spin = Mat4::from_quat(q.as_quat());
        for bone in &mut pose.bones {
            *bone = spin * *bone;
        }
        pose.bones.resize(plinth::BONE, spin);
        let block = (at - pose.origin).as_vec3();
        pose.bones.push(Mat4::from_translation(block) * spin);
        pose.snow_cling = 0.;
        pose.packed_snow = 0.;
        self.animator.shown(pose, 1., true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{
        Bone,
        look::{Part, presets},
        people::RACE_POLE,
        skeleton::Skeleton,
    };
    use firn_sim::ski::SkiShape;

    #[test]
    fn stands_upright_in_the_middle_of_the_block() {
        let at = DVec3::new(300., 900., -40.);
        for skis in SkiPreset::ALL {
            let mut model = Model::new(skis);
            for (i, preset) in presets().iter().enumerate() {
                let turn = i as f64 * 0.7;
                let mut shown = model.show(Fitting::default(), &preset.look, 1. / 60., at, turn);
                let ski = SkiShape::preset(skis);
                let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], preset.look.body);
                let place = |s: &Shown, b| {
                    skeleton.world_bone_position(b, s.pose.origin, &s.pose.bones) - at
                };
                let first = place(&shown, Bone::Head);
                for _ in 0..30 {
                    shown = model.show(Fitting::default(), &preset.look, 1. / 60., at, turn);
                }
                let head = place(&shown, Bone::Head);
                if i == 0 {
                    assert!((head.y - first.y).abs() < 0.005, "{first} to {head}");
                }
                assert!(head.x.hypot(head.z) < 0.35, "{head}");
                assert!((1.2..2.0).contains(&head.y), "{head}");
                for boot in [Bone::BootL, Bone::BootR] {
                    let p = place(&shown, boot);
                    assert!((0.05..0.25).contains(&p.y) && p.x.hypot(p.z) < 0.5, "{p}");
                }
                if preset.look.part(Part::Poles).style == RACE_POLE {
                    // Both bends point out, even when the hands roll inward.
                    let across = |b| skeleton.world_bone_rotation(b, &shown.pose.bones) * DVec3::X;
                    for pole in [Bone::PoleL, Bone::PoleR] {
                        assert!(across(pole).dot(across(Bone::Spine3)) > 0.);
                    }
                }
                assert_eq!(shown.pose.bones.len(), plinth::BONE + 1);
            }
        }
    }
}
