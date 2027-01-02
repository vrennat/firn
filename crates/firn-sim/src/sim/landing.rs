//! When a touch of the snow is too light to be a landing.

use crate::math::G;
use crate::skier::Skier;

/// How long a ski may brush the snow before it counts as landing, s.
/// A landing is watched for longer than this, so one that lasts is still judged.
const BRUSH: f64 = 0.1;

/// A wound-up spin turns the shoulders far ahead of the hips, and a ski can
/// still touch the snow then. Less than the skier's weight for a moment does
/// not stop the skis under them, so the twist can go on into the spin.
pub(super) fn brushing(s: &Skier) -> bool {
    let load: f64 = s.skis.iter().map(|ski| ski.report.load).sum();
    !s.grind.lost()
        && s.tricks.plain_landing().is_some_and(|time| time < BRUSH)
        && load < s.mass() * G
}

#[cfg(test)]
mod tests {
    use super::super::{Setup, Sim, Spawn, folded_landing};
    use super::*;
    use crate::skier::Trick;
    use crate::test_hill::{Lane, TestHill};
    use glam::{DQuat, DVec3};

    fn skier() -> Skier {
        let hill = TestHill::default();
        let spawn = Spawn {
            x: Lane::Groomed.centre(),
            z: 284.,
            heading: DVec3::Z,
            speed: 10.,
        };
        let mut s = Sim::new(&hill, spawn, Setup::default()).skier;
        s.skis[1].report.load = 0.;
        s
    }

    fn folds(s: &mut Skier, twist: f64, load: f64, time: f64) -> bool {
        s.upper.pose.q = s.pelvis.pose.q * DQuat::from_rotation_y(twist.to_radians());
        s.skis[0].report.load = load;
        s.tricks.came_down(Trick::default(), time);
        folded_landing(s, DVec3::Y)
    }

    #[test]
    fn only_a_brief_brush_under_body_weight_forgives_a_twist() {
        let mut s = skier();
        let weight = s.mass() * G;
        for side in [-1., 1.] {
            for (twist, load, time, falls) in [
                (69., 22., 0.001, false),
                (71., 2., 0.001, false),
                (71., 22., 0.001, false),
                (75., 400., 0.001, false),
                (75., weight - 0.1, 0.001, false),
                (75., weight, 0.001, true),
                (75., 3. * weight, 0.001, true),
                (75., 22., 0., false),
                (75., 22., BRUSH - 0.001, false),
                (75., 22., BRUSH, true),
                (69., 3. * weight, BRUSH, false),
            ] {
                let fell = folds(&mut s, side * twist, load, time);
                assert_eq!(fell, falls, "{side} {twist} {load} {time}");
            }
        }
    }

    #[test]
    fn a_trick_or_a_bent_body_is_judged_at_the_first_touch() {
        let mut s = skier();
        assert!(!folds(&mut s, 75., 22., 0.001));
        s.tricks.came_down(
            Trick {
                spins: 1,
                ..Default::default()
            },
            0.001,
        );
        assert!(folded_landing(&s, DVec3::Y));
        s.tricks.came_down(Trick::default(), 0.001);
        s.upper.pose.q = s.pelvis.pose.q * DQuat::from_rotation_x(75_f64.to_radians());
        assert!(brushing(&s) && folded_landing(&s, DVec3::Y));
    }

    #[test]
    fn a_lost_rail_is_judged_at_once() {
        let mut s = skier();
        s.grind.lose();
        assert!(folds(&mut s, 75., 22., 0.001));
    }

    #[test]
    fn a_twist_that_stays_on_the_snow_is_caught() {
        let hill = TestHill::default();
        let spawn = Spawn {
            x: Lane::Groomed.centre(),
            z: 284.,
            heading: DVec3::Z,
            speed: 10.,
        };
        for side in [-1., 1.] {
            let mut sim = Sim::new(&hill, spawn, Setup::default());
            assert!(sim.skier.tune.tricks.settled[0] > BRUSH);
            // The slope is felt from the first step on.
            sim.step(&hill, &Default::default());
            sim.skier.tricks.came_down(Trick::default(), 0.);
            let (mut forgiven, mut caught) = (0, 0);
            for ms in 1.. {
                sim.step(&hill, &Default::default());
                if !sim.skier.tricks.landing() {
                    break;
                }
                // The loads and the time are those of a real landing.
                let mut s = sim.skier.clone();
                let twist = DQuat::from_rotation_y(side * 80_f64.to_radians());
                s.upper.pose.q = s.pelvis.pose.q * twist;
                if folded_landing(&s, DVec3::Y) {
                    caught += 1;
                } else {
                    assert!(
                        f64::from(ms) * 0.001 < BRUSH,
                        "{side} let through at {ms} ms"
                    );
                    forgiven += 1;
                }
            }
            assert!(forgiven > 0 && caught >= 100, "{forgiven} {caught}");
        }
    }
}
