//! Snow on head, arms and legs. Each part picks it up on the side that it rubs over the
//! slope, and loses it again to warmth, to the air and to every hard jolt.

use firn_sim::math::{G, smoothstep};
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::{DVec3, Vec4};

use super::CharacterTuning;
use super::skeleton::{BONE_COUNT, Bone, RigidTransform, Skeleton};
use crate::fall::normal;

/// Bones of the body, without skis and poles.
pub const PARTS: usize = 20;
/// Snow on the left, right, front and back of each.
pub type Coat = [Vec4; PARTS];

/// A part, the one it ends at, and how thick it is in its clothes, m.
const LIMBS: [(Bone, Bone, f64); 11] = [
    (Bone::Head, Bone::Head, 0.15),
    (Bone::UpperArmL, Bone::ForearmL, 0.07),
    (Bone::ForearmL, Bone::HandL, 0.06),
    (Bone::HandL, Bone::HandL, 0.06),
    (Bone::UpperArmR, Bone::ForearmR, 0.07),
    (Bone::ForearmR, Bone::HandR, 0.06),
    (Bone::HandR, Bone::HandR, 0.06),
    (Bone::ThighL, Bone::ShankL, 0.10),
    (Bone::ShankL, Bone::BootL, 0.08),
    (Bone::ThighR, Bone::ShankR, 0.10),
    (Bone::ShankR, Bone::BootR, 0.08),
];

/// Picked up for each metre that a part is pressed into the snow.
const PRESSED: f64 = 1.6;
/// A jolt that begins to shake snow off, and one that takes most of it in a third of a
/// second, m/s².
const JOLT: [f64; 2] = [3. * G, 9. * G];
const SHED: f64 = 4.;
/// The time over which a jolt is felt, s.
const FELT: f64 = 0.03;

/// How one part has moved.
#[derive(Clone, Copy, Debug, Default)]
struct Moved {
    at: DVec3,
    /// Smoothed, to tell a jolt from the steps between pictures.
    steady: DVec3,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Dusted {
    pub coat: Coat,
    last: Option<[Moved; LIMBS.len()]>,
}

/// Across a part on the standing skier, to its left. Arms hang at a slant there. The
/// same as in `skier.wgsl`.
fn left(bone: Bone) -> DVec3 {
    match bone {
        Bone::UpperArmL | Bone::ForearmL | Bone::HandL => DVec3::new(0.697, 0.717, 0.),
        Bone::UpperArmR | Bone::ForearmR | Bone::HandR => DVec3::new(0.697, -0.717, 0.),
        _ => DVec3::X,
    }
}

impl Dusted {
    /// `supply` is how much snow there is to pick up, 0 to 1.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        s: &Snapshot,
        tuning: &CharacterTuning,
        skel: &Skeleton,
        world: &[RigidTransform; BONE_COUNT],
        ground: &dyn Fn(f64, f64) -> f64,
        supply: f64,
        dt: f64,
    ) {
        let tune = tuning.cling;
        let middle = |from: Bone, to: Bone| (world[from.idx()].p + world[to.idx()].p) * 0.5;
        let speed = s.velocity.length();
        let wear = tune.thaw + tune.wear[0] * (speed / tune.wear[1]).min(tune.wear[2]);
        let fade = dt * wear / tuning.snow_cling_fade_secs.max(1.);
        let down = s.mode == SkierMode::Crashed && s.rise < 0.3;
        let last = self.last;
        self.last = Some(std::array::from_fn(|i| {
            let (bone, end, thick) = LIMBS[i];
            let at = middle(bone, end);
            let coat = &mut self.coat[bone.idx()];
            let Some(last) = last.map(|l| l[i]) else {
                return Moved {
                    at,
                    steady: s.velocity,
                };
            };
            let moved = (at - last.at) / dt;
            let keep = (-dt / FELT).exp();
            let steady = moved + (last.steady - moved) * keep;
            // What the snow on it feels, standing still one g.
            let felt = ((steady - last.steady) / dt + DVec3::Y * G).length();
            let shed = SHED * smoothstep(JOLT[0], JOLT[1], felt);
            *coat = (*coat * (-shed * dt).exp() as f32 - Vec4::splat(fade as f32)).max(Vec4::ZERO);

            let gap = at.y - ground(at.x, at.z);
            if down && gap < thick + 0.3 {
                let n = normal(ground, at);
                let touch = 1. - smoothstep(0.02, 0.10, gap * n.y - thick * skel.scale);
                let into = -moved.dot(n).min(0.);
                let along = moved.reject_from_normalized(n).length().min(tune.slide[1]);
                let more = touch * supply * (tune.slide[0] * along + PRESSED * into) * dt;
                let turn = world[bone.idx()].q * skel.bind[bone.idx()].q.conjugate();
                let side = turn.conjugate() * -n;
                let x = side.dot(left(bone)) as f32;
                let z = side.z as f32;
                let face = Vec4::new(x, -x, z, -z).max(Vec4::ZERO);
                let room = (Vec4::splat(supply as f32) - *coat).max(Vec4::ZERO);
                *coat += (face * more as f32).min(room);
            }
            Moved { at, steady }
        }));
    }
}

/// How long snow lasts under water, s.
const SOAK: f64 = 0.35;

/// Share of the snow that is left after `dt` at `deep` m under water. A splash on the
/// surface washes nothing off.
pub(super) fn soaked(deep: f64, dt: f64) -> f64 {
    (-dt / SOAK * smoothstep(0., 0.12, deep)).exp()
}

impl Dusted {
    /// Washes off what is below `level`.
    pub fn wash(&mut self, world: &[RigidTransform; BONE_COUNT], level: f64, dt: f64) {
        for (bone, end, _) in LIMBS {
            let at = (world[bone.idx()].p.y + world[end.idx()].p.y) * 0.5;
            self.coat[bone.idx()] *= soaked(level - at, dt) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    /// The standing skier, turned by `q` with the hips at `at`.
    fn lying(skel: &Skeleton, q: DQuat, at: DVec3) -> [RigidTransform; BONE_COUNT] {
        let hips = skel.bind[Bone::Pelvis.idx()].p;
        skel.bind
            .map(|b| RigidTransform::new(at + q * (b.p - hips), q * b.q))
    }

    fn crashed() -> Snapshot {
        Snapshot {
            mode: SkierMode::Crashed,
            ..Default::default()
        }
    }

    /// Slides on the left side for a second, at 6 m/s.
    fn slid(fps: f64, supply: f64) -> Dusted {
        let skel = Skeleton::default();
        let mut dusted = Dusted::default();
        let q = DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2);
        let (s, tune) = (crashed(), CharacterTuning::default());
        for i in 0..fps as usize {
            let at = DVec3::new(0., 0.12, 6. * i as f64 / fps);
            let world = lying(&skel, q, at);
            dusted.step(&s, &tune, &skel, &world, &|_, _| 0., supply, 1. / fps);
        }
        dusted
    }

    #[test]
    fn the_side_that_rubs_the_snow_picks_it_up_and_the_other_arm_stays_clean() {
        for fps in [30., 60., 240.] {
            let coat = slid(fps, 1.).coat;
            let leg = coat[Bone::ThighL.idx()];
            assert!(leg.x > 0.3 && leg.y == 0., "{fps}: {leg}");
            let far = coat[Bone::UpperArmR.idx()];
            assert_eq!(far, Vec4::ZERO, "{fps}");
        }
        let [a, b] = [30., 240.].map(|fps| slid(fps, 1.).coat[Bone::ThighL.idx()].x);
        assert!((a - b).abs() < 0.06, "{a} {b}");
        assert!(slid(60., 0.14).coat.iter().all(|c| c.max_element() <= 0.14));
        assert!(slid(60., 0.).coat.iter().all(|c| *c == Vec4::ZERO));
    }

    #[test]
    fn a_hard_shake_throws_it_off_and_standing_still_keeps_it() {
        let skel = Skeleton::default();
        let tune = CharacterTuning::default();
        let left = |shake: f64, fps: f64| {
            let mut dusted = Dusted::default();
            dusted.coat[Bone::ForearmL.idx()] = Vec4::X;
            let s = Snapshot::default();
            for i in 0..fps as usize {
                let t = i as f64 / fps;
                let at = DVec3::new(shake * (t * 30.).sin(), 1., 0.);
                let world = lying(&skel, DQuat::IDENTITY, at);
                dusted.step(&s, &tune, &skel, &world, &|_, _| 0., 1., 1. / fps);
            }
            dusted.coat[Bone::ForearmL.idx()].x
        };
        for fps in [60., 240.] {
            assert!(left(0., fps) > 0.95, "{}", left(0., fps));
            assert!(left(0.01, fps) > 0.95, "{}", left(0.01, fps));
            assert!(left(0.12, fps) < 0.45, "{}", left(0.12, fps));
        }
    }

    #[test]
    fn the_lake_washes_off_what_is_under_it_and_nothing_above() {
        let skel = Skeleton::default();
        let world = lying(&skel, DQuat::IDENTITY, DVec3::Y * 1.);
        for fps in [30., 240.] {
            let mut dusted = Dusted {
                coat: [Vec4::ONE; PARTS],
                ..Default::default()
            };
            // Up to the hips.
            for _ in 0..(1.5 * fps) as usize {
                dusted.wash(&world, 1., 1. / fps);
            }
            let shin = dusted.coat[Bone::ShankL.idx()];
            assert!(shin.x < 0.05, "{fps}: {shin}");
            assert_eq!(dusted.coat[Bone::Head.idx()], Vec4::ONE);
        }
    }

    #[test]
    fn the_shader_lays_arms_out_the_same_way() {
        let shader = include_str!("../skier.wgsl");
        assert!(shader.contains("vec3f(.697, .717 * side, 0.)"));
        assert!(shader.contains(&format!("limbSnow: array<vec4f, {PARTS}>")));
    }
}
