//! The skier of the wardrobe: stands at ease on a block of snow and turns.

use super::draw::Shown;
use super::people::plinth;
use super::{AnimView, Animator, Look};
use firn_sim::{
    input::InputFrame,
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset,
    snapshot::Snapshot,
    snow::SnowPreset,
    test_hill::Plane,
};
use glam::{DQuat, DVec3, Mat4};

pub struct Model {
    animator: Animator,
    standing: Snapshot,
    settling: Option<Box<Sim>>,
    skis: SkiPreset,
}

/// Long enough for the simulated skier to settle on level snow.
const SETTLE_TICKS: u64 = 500;

impl Model {
    pub fn new(skis: SkiPreset) -> Self {
        // The real skier on level snow, so that boots, skis and hands are
        // where they are when a run begins.
        let ground = Plane::preset(0., SnowPreset::FirmGroomed);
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
        let sim = Box::new(Sim::new(&ground, spawn, setup));
        static TUNING: std::sync::LazyLock<super::CharacterTuning> =
            std::sync::LazyLock::new(Default::default);
        let mut animator = Animator::new(&TUNING);
        // A breeze from ahead and a little from the side.
        animator.air = firn_sim::air::Air {
            mean: DVec3::new(-2.2, 0., -3.4),
            gusts: 0.7,
            change: 0.,
            seed: 5,
        };
        Self {
            animator,
            standing: sim.snapshot().clone(),
            settling: Some(sim),
            skis,
        }
    }

    /// Settle a few ticks at a time while the skier turns. Opening the
    /// wardrobe used to put half a second of skiing into one frame.
    fn settle(&mut self) {
        let Some(sim) = &mut self.settling else {
            return;
        };
        // On the opening frame we have already made the simulation.
        // Its starting pose is ready to use.
        if self.standing.time > 0. {
            let until = crate::shell::now() + 0.00025;
            let ground = Plane::preset(0., SnowPreset::FirmGroomed);
            while sim.snapshot().tick < SETTLE_TICKS && crate::shell::now() < until {
                sim.step(&ground, &InputFrame::default());
            }
        }
        let standing = &mut self.standing;
        let time = standing.time;
        standing.clone_from(sim.snapshot());
        standing.time = time;
        if standing.tick == SETTLE_TICKS {
            self.settling = None;
        }
        standing.events.clear();
        // Athletic ski ready-stance: ankles and knees flexed, weight forward
        // over the balls of the feet rather than bolt-upright.
        standing.pelvis.p += DVec3::new(0., -0.030, 0.018);
        standing.pelvis.q = DQuat::from_rotation_x(0.045) * standing.pelvis.q;
        standing.upper.p += DVec3::new(0., -0.038, 0.052);
        standing.upper.q = DQuat::from_rotation_x(0.115) * standing.upper.q;
    }

    /// The skier `dt` seconds on, in the middle of a block of snow at `at` and
    /// turned by `turn` radians from +Z toward +X.
    pub fn show(&mut self, look: &Look, dt: f64, at: DVec3, turn: f64) -> Shown {
        self.settle();
        self.animator.wear(look);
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
        Shown {
            pose,
            look: *look,
            skis: self.skis,
            fade: 1.,
            on_plinth: true,
        }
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
                let mut shown = model.show(&preset.look, 1. / 60., at, turn);
                for _ in 0..30 {
                    shown = model.show(&preset.look, 1. / 60., at, turn);
                }
                let ski = SkiShape::preset(skis);
                let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], preset.look.body);
                let place =
                    |b| skeleton.world_bone_position(b, shown.pose.origin, &shown.pose.bones) - at;
                let head = place(Bone::Head);
                assert!(head.x.hypot(head.z) < 0.35, "{head}");
                assert!((1.2..2.0).contains(&head.y), "{head}");
                for boot in [Bone::BootL, Bone::BootR] {
                    let p = place(boot);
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
