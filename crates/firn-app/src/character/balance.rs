//! Keeping the balance on a rail. The simulation says where on each ski the steel bears,
//! how much, and what ankles and hips do about it. The hips go over the support, the
//! knees give while there is work to do, and arms and chest lean against the sway. A body
//! follows more slowly than steel answers.

use firn_sim::grind::GrindSnap;
use firn_sim::math::smoothstep;
use glam::DVec3;

use super::skeleton::RigidTransform;
use super::springs::DampedSpring1;

/// How quickly the hips follow, 1/s. Touching down moves the support by the length of a
/// boot within a few hundredths of a second.
const QUICK: f64 = 9.;
/// Share of the way to the support, and the most, m.
const ALONG: [f64; 2] = [0.30, 0.13];
/// The same from the middle between the boots to the one that bears more.
const ACROSS: [f64; 2] = [0.45, 0.09];
/// A rail that bears less than this is hardly stood on, N.
const LIGHT: [f64; 2] = [60., 350.];

/// Time in which ankles and hips get used to what they hold, s. Only a change is work:
/// standing across a rail the hips hold about 100 Nm all the time.
const USED: f64 = 0.6;
/// Changes that are hard work, at the ankles and at the hips, Nm.
const HARD: [f64; 2] = [90., 180.];
/// How far the hips sink with the knees, m, and the chest tips against them, rad.
const SINK: f64 = 0.07;
const TIP: f64 = 0.12;
/// How much wider the arms swing for a small sway.
const LIVELY: f64 = 2.;
/// How long ahead the arms answer a sway that grows, s.
const AHEAD: f64 = 0.16;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Balance {
    over: [DampedSpring1; 3],
    effort: DampedSpring1,
    tip: DampedSpring1,
    sway: DampedSpring1,
    /// What ankles and hips are used to, Nm, and how long the skis have been borne, s.
    used: [f64; 2],
    borne: f64,
}

/// What the body does about it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Lean {
    /// Hips from where they would be, m.
    pub hips: DVec3,
    /// Chest bent forward against the hips, rad.
    pub chest: f64,
    /// Work to stay up, 0 to 1.
    pub effort: f64,
    /// The sway that the arms answer, a little ahead of the body.
    pub sway: f64,
}

/// Where the hips would go, m.
fn target(grind: &GrindSnap, boots: &[RigidTransform; 2]) -> DVec3 {
    let load = grind.load.map(|n| n.max(0.));
    let all = load[0] + load[1];
    if !grind.on || all <= 0. {
        return DVec3::ZERO;
    }
    let share = load.map(|n| n / all);
    let along = boots[0].q * DVec3::Z * (share[0] * grind.pressure[0])
        + boots[1].q * DVec3::Z * (share[1] * grind.pressure[1]);
    let across = (boots[0].p - boots[1].p) * (0.5 * (share[0] - share[1]));
    let way = (along * ALONG[0]).clamp_length_max(ALONG[1])
        + (across * ACROSS[0]).clamp_length_max(ACROSS[1]);
    way.with_y(0.) * smoothstep(LIGHT[0], LIGHT[1], all) * grind.stance
}

impl Balance {
    pub fn step(&mut self, grind: &GrindSnap, boots: &[RigidTransform; 2], dt: f64) -> Lean {
        let to = target(grind, boots).to_array();
        for (spring, to) in self.over.iter_mut().zip(to) {
            spring.step(to, QUICK, 1., dt);
        }
        let sway = if grind.on { grind.sway } else { 0. };
        self.sway.step(sway.clamp(-1., 1.), 16., 1., dt);
        let ahead = (self.sway.pos + AHEAD * self.sway.vel).clamp(-1., 1.);

        let borne = smoothstep(LIGHT[0], LIGHT[1], grind.load[0] + grind.load[1]);
        let holds = [grind.ankle, grind.hip].map(|m| m[0] + m[1]);
        let (mut effort, mut tip) = (0., 0.);
        if grind.on && borne > 0. {
            if self.borne == 0. {
                self.used = holds;
            }
            self.borne += dt;
            // Touching down is for the landing to absorb.
            let share = borne * grind.stance * smoothstep(0.08, 0.35, self.borne);
            let change = [0, 1].map(|i| (holds[i] - self.used[i]) / HARD[i]);
            effort = share * (change[0].abs() + change[1].abs()).min(1.);
            effort = effort.max(share * smoothstep(0.08, 0.6, ahead.abs()));
            // The hips turn the trunk by it, and the legs the other way.
            tip = share * change[1].clamp(-1., 1.);
            let keep = (-dt / USED).exp();
            for (used, hold) in self.used.iter_mut().zip(holds) {
                *used = hold + (*used - hold) * keep;
            }
        } else if !grind.on {
            self.borne = 0.;
        }
        self.effort.step(effort, 8., 1., dt);
        self.tip.step(tip, 10., 1., dt);
        let effort = self.effort.pos.clamp(0., 1.);
        // The arms are quick and light: they answer a small sway with a wide swing, and a
        // large one with little more than before.
        let lively = if self.borne > 0. { LIVELY } else { 0. };
        let sway = (ahead * (1. + lively * (-ahead.abs() / 0.25).exp())).clamp(-1., 1.);
        Lean {
            hips: DVec3::from_array(self.over.map(|spring| spring.pos)) - DVec3::Y * SINK * effort,
            chest: TIP * self.tip.pos,
            effort: 1. - (-2.5 * effort).exp(),
            sway,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    const BOOTS: [RigidTransform; 2] = [
        RigidTransform {
            p: DVec3::new(0.15, 0., 0.),
            q: DQuat::IDENTITY,
        },
        RigidTransform {
            p: DVec3::new(-0.15, 0., 0.),
            q: DQuat::IDENTITY,
        },
    ];

    fn grind(load: [f64; 2], pressure: [f64; 2]) -> GrindSnap {
        GrindSnap {
            on: true,
            stance: 1.,
            load,
            pressure,
            ..Default::default()
        }
    }

    fn settle(g: &GrindSnap) -> DVec3 {
        let mut balance = Balance::default();
        let last = (0..240).map(|_| balance.step(g, &BOOTS, 1. / 120.)).last();
        last.unwrap().hips
    }

    #[test]
    fn hips_go_over_what_bears_them_and_stay_where_nothing_does() {
        let tip = settle(&grind([400., 400.], [0.25, 0.25]));
        let tail = settle(&grind([400., 400.], [-0.25, -0.25]));
        assert!(tip.z > 0.05 && tail.z < -0.05, "{tip} {tail}");
        assert!(tip.x.abs() < 1e-6);
        let left = settle(&grind([800., 0.], [0., 0.]));
        assert!(left.x > 0.04, "{left}");
        // In the air, and for friends online, of whom no load is known.
        assert_eq!(settle(&grind([0., 0.], [0.; 2])), DVec3::ZERO);
        assert_eq!(settle(&GrindSnap::default()), DVec3::ZERO);
    }

    #[test]
    fn a_jump_of_the_support_does_not_jerk_the_hips() {
        for fps in [60., 250.] {
            let mut balance = Balance::default();
            let mut last = DVec3::ZERO;
            for i in 0..(fps as usize) {
                let at = if i % 20 < 10 { 0.5 } else { -0.5 };
                let now = balance
                    .step(&grind([900., 300.], [at, at]), &BOOTS, 1. / fps)
                    .hips;
                assert!((now - last).length() * fps < 1.1, "{} at {fps}", now - last);
                last = now;
            }
        }
    }

    /// Standing across a rail for `t` s, holding `hip` Nm and swaying by `sway`.
    fn after(fps: f64, t: f64, hip: impl Fn(f64) -> f64, sway: impl Fn(f64) -> f64) -> Lean {
        let mut balance = Balance::default();
        let mut lean = Lean::default();
        for i in 0..(t * fps) as usize {
            let now = i as f64 / fps;
            let mut g = grind([500., 500.], [0.; 2]);
            (g.hip[0], g.sway) = (hip(now), sway(now));
            lean = balance.step(&g, &BOOTS, 1. / fps);
        }
        lean
    }

    #[test]
    fn only_a_change_is_work_and_a_steady_hold_is_calm() {
        let calm = after(120., 3., |_| -140., |_| 0.);
        assert!(calm.effort < 0.01 && calm.hips.y.abs() < 1e-3, "{calm:?}");
        for fps in [60., 250.] {
            let push = after(fps, 2.3, |t| if t < 2. { -140. } else { 60. }, |_| 0.);
            assert!(push.effort > 0.5 && push.hips.y < -0.035, "{push:?}");
            assert!(push.chest > 0.03, "{push:?}");
        }
        let a = after(60., 2.3, |t| if t < 2. { -140. } else { 60. }, |_| 0.);
        let b = after(240., 2.3, |t| if t < 2. { -140. } else { 60. }, |_| 0.);
        assert!((a.hips - b.hips).length() < 0.005, "{a:?} {b:?}");
    }

    #[test]
    fn arms_answer_a_growing_sway_before_the_body_is_far_over() {
        let falls = |t: f64| (0.5 * (t - 1.)).clamp(0., 1.);
        let lean = after(120., 1.8, |_| 0., falls);
        assert!(lean.sway > falls(1.8), "{lean:?}");
        let calm = after(120., 1.8, |_| 0., |_| 0.);
        assert!(lean.effort > calm.effort + 0.3, "{lean:?}");
    }

    #[test]
    fn friends_without_a_known_load_keep_their_sway_and_nothing_else() {
        let g = GrindSnap {
            on: true,
            stance: 1.,
            sway: 0.3,
            ..Default::default()
        };
        let mut balance = Balance::default();
        let last = (0..240).map(|_| balance.step(&g, &BOOTS, 1. / 120.)).last();
        let lean = last.unwrap();
        assert!((lean.sway - 0.3).abs() < 1e-3, "{lean:?}");
        assert_eq!((lean.hips, lean.chest, lean.effort), (DVec3::ZERO, 0., 0.));
    }

    /// On a thin bar at rest the body sways by a few hundredths.
    #[test]
    fn arms_show_a_small_sway_and_do_not_overdo_a_large_one() {
        let arms = |sway: f64| after(120., 3., |_| -40., |_| sway).sway;
        let small = arms(0.07) / 0.07;
        assert!((2. ..3.).contains(&small), "{small}");
        assert!(arms(0.6) < 0.8, "{}", arms(0.6));
        let mut last = 0.;
        for i in 1..=20 {
            let now = arms(f64::from(i) * 0.05);
            assert!(now >= last, "{now} after {last}");
            last = now;
        }
    }
}
