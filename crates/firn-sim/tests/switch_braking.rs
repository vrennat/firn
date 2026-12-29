use firn_sim::{
    glam::DVec3,
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset,
    snow::SnowPreset,
    test_hill::Plane,
};

fn entry(hill: &Plane, side: f64, speed: f64) -> Sim {
    let mut sim = Sim::new(
        hill,
        Spawn {
            speed,
            heading: DVec3::Z,
            ..Default::default()
        },
        Setup {
            ski: SkiPreset::TwinTip,
            ..Default::default()
        },
    );
    for ms in 0..2000 {
        let buttons = if (400..550).contains(&ms) {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        let steer = if (400..500).contains(&ms) { side } else { 0. };
        sim.step(hill, &InputFrame::from_axes(steer, 0., 0., 0., buttons));
    }
    assert!(sim.fall().is_none() && sim.skier.tricks.in_switch());
    sim
}

#[test]
fn a_held_powder_stop_keeps_its_side_down_to_walking_speed() {
    let mut reversals = [0; 2];
    for slope in [6., 13.] {
        let hill = Plane::preset(slope, SnowPreset::ColdPowder);
        for speed in [9., 17.8, 22.4] {
            for side in [-1., 1.] {
                let base = entry(&hill, side, speed);
                for steer in [-1., 1.] {
                    let brake = InputFrame::from_axes(steer, 0., 0., 1., Buttons::default());
                    for (i, count) in reversals.iter_mut().enumerate() {
                        let mut sim = base.clone();
                        sim.skier.tune.switch_slash = i == 1;
                        let mut previous = 0.;
                        let mut across = false;
                        for _ in 0..2800 {
                            sim.step(&hill, &brake);
                            assert!(sim.fall().is_none() && sim.skier.tricks.in_switch());
                            if sim.snapshot().velocity.length() < 1. {
                                break;
                            }
                            let angle = steer * sim.skier.control.sense.skid.to_degrees();
                            across |= angle > 15.;
                            if angle.abs() > 15. {
                                if previous * angle < 0. {
                                    *count += 1;
                                }
                                previous = angle;
                            }
                        }
                        assert!(
                            across && sim.snapshot().velocity.length() < 1.,
                            "{slope}° {speed} m/s entry {side} stick {steer} variant {i}"
                        );
                    }
                }
            }
        }
    }
    assert!(reversals[1] < reversals[0], "reversals {reversals:?}");
}

#[test]
fn changing_sides_or_releasing_the_brake_ends_the_hold() {
    let hill = Plane::preset(6., SnowPreset::ColdPowder);
    for side in [-1., 1.] {
        let mut sim = entry(&hill, side, 17.8);
        let brake = InputFrame::from_axes(side, 0., 0., 1., Buttons::default());
        for _ in 0..2800 {
            sim.step(&hill, &brake);
            if sim.skier.control.sense.travel.length() < 2.5 {
                break;
            }
        }
        assert!((1.0..2.5).contains(&sim.skier.control.sense.travel.length()));
        // Branch from identical skis so any extra hold after release is visible.
        for (stick, slow) in [(side, 0.), (0., 1.)] {
            let input = InputFrame::from_axes(stick, 0., 0., slow, Buttons::default());
            let mut old = sim.clone();
            old.skier.tune.switch_slash = false;
            let mut now = sim.clone();
            for _ in 0..500 {
                old.step(&hill, &input);
                now.step(&hill, &input);
                assert_eq!(now.snapshot(), old.snapshot());
            }
        }
        // Keep holding the brake but deliberately turn the other way.
        let opposite = InputFrame::from_axes(-side, 0., 0., 1., Buttons::default());
        for _ in 0..200 {
            sim.step(&hill, &opposite);
        }
        // Turn is measured in boot space, skid in the direction of travel.
        assert!(side * sim.skier.control.turn > 0.5);
        assert!(side * sim.skier.control.skid <= 0.);
        assert!(sim.fall().is_none() && sim.skier.tricks.in_switch());
    }
}
