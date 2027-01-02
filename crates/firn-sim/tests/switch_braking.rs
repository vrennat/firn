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
    let mut reversals = 0;
    for slope in [6., 13.] {
        let hill = Plane::preset(slope, SnowPreset::ColdPowder);
        for speed in [9., 17.8, 22.4] {
            for side in [-1., 1.] {
                let base = entry(&hill, side, speed);
                for steer in [-1., 1.] {
                    let brake = InputFrame::from_axes(steer, 0., 0., 1., Buttons::default());
                    let mut sim = base.clone();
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
                                reversals += 1;
                            }
                            previous = angle;
                        }
                    }
                    assert!(
                        across && sim.snapshot().velocity.length() < 1.,
                        "{slope}° {speed} m/s entry {side} stick {steer}"
                    );
                }
            }
        }
    }
    assert_eq!(reversals, 0);
}

#[test]
fn changing_sides_or_letting_go_ends_the_hold() {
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
        // Who lets go of the brake or of the stick stops braking so hard.
        let after = |stick, slow| {
            let input = InputFrame::from_axes(stick, 0., 0., slow, Buttons::default());
            let mut sim = sim.clone();
            for _ in 0..500 {
                sim.step(&hill, &input);
            }
            sim.snapshot().velocity.length()
        };
        let held = after(side, 1.);
        for (stick, slow, more) in [(side, 0., 0.25), (0., 1., 0.05)] {
            let speed = after(stick, slow);
            assert!(speed > held + more, "{speed} against {held} m/s");
        }
        // Keep holding the brake but deliberately turn the other way.
        let opposite = InputFrame::from_axes(-side, 0., 0., 1., Buttons::default());
        for _ in 0..200 {
            sim.step(&hill, &opposite);
        }
        // Turn is measured in boot space, skid in the direction of travel.
        assert!(side * sim.skier.control.turn() > 0.5);
        assert!(side * sim.skier.control.skid() <= 0.);
        assert!(sim.fall().is_none() && sim.skier.tricks.in_switch());
    }
}
