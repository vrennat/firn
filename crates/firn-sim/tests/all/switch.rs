//! The input turns actual skis. A button held across many ticks only turns once.
use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::SnowPreset;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::Plane;

fn on(hill: &Plane, speed: f64) -> Sim {
    Sim::new(
        hill,
        Spawn {
            speed,
            heading: DVec3::Z,
            ..Default::default()
        },
        Setup::default(),
    )
}

fn travel(sim: &Sim) -> f64 {
    let s = sim.snapshot();
    let forward = s.boots[0].forward() + s.boots[1].forward();
    forward.normalize().dot(s.velocity.normalize())
}

fn press(sim: &mut Sim, hill: &Plane, side: f64) {
    let mut was = sim.snapshot().boots[0].forward();
    let mut sideways = false;
    for ms in 0..1800 {
        let button = if ms < 1500 {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        let stick = if ms < 100 { side } else { 0.0 };
        sim.step(hill, &InputFrame::from_axes(stick, 0., 0., 0., button));
        let s = sim.snapshot();
        assert!(sim.fall().is_none());
        assert_ne!(s.mode, SkierMode::Airborne, "took off at {ms} ms");
        assert!(s.events.iter().all(|e| !matches!(
            e,
            SimEvent::Takeoff | SimEvent::Landing { .. } | SimEvent::Trick { .. }
        )));
        let now = s.boots[0].forward();
        assert!(now.dot(was) > 0.998, "ski jumped at {ms} ms");
        sideways |= now.x.abs() > 0.8;
        was = now;
    }
    assert!(sideways);
}

#[test]
fn pivot_slides_both_boots_on_the_plane_without_a_pop() {
    let hill = Plane::preset(16., SnowPreset::FirmGroomed);
    let n = hill.surface(0., 0.).normal();
    for ski in SkiPreset::ALL {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                speed: 18.,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup {
                ski,
                ..Default::default()
            },
        );
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        for side in [-1., 1.] {
            let start = sim.snapshot().boots;
            for tick in 0..1600 {
                let tap = if tick == 0 {
                    Buttons::SWITCH
                } else {
                    Buttons::default()
                };
                let steer = if tick < 100 { 0.2 * side } else { 0. };
                sim.step(&hill, &InputFrame::from_axes(steer, 0., 0., 0., tap));
                for (a, b) in sim.snapshot().boots.iter().zip(&start) {
                    let rise = (a.p - b.p).dot(n);
                    assert!(rise < 0.05, "{ski:?} boot rose {rise} m at {tick} ms");
                }
            }
            assert!(travel(&sim) * side > 0.95);
        }
    }
}

#[test]
fn the_leading_tail_does_not_dive_and_rebound_in_deep_snow() {
    let hill = Plane::preset(25., SnowPreset::ColdPowder);
    for (ski, speed) in [(SkiPreset::Carver, 36.), (SkiPreset::AllMountain, 24.)] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                speed,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup {
                ski,
                ..Default::default()
            },
        );
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        // Keep checking after the turn. A buried tail can let go a second later.
        press(&mut sim, &hill, 0.2);
        assert!(travel(&sim) < -0.95);
        assert!(sim.skier.tricks.in_switch());
    }
}

#[test]
fn one_tap_rides_switch_and_the_next_comes_back() {
    for (snow, speed, side) in [
        (SnowPreset::FirmGroomed, 4., 1.),
        (SnowPreset::Ice, 24., -1.),
        (SnowPreset::ColdPowder, 12., 1.),
    ] {
        let hill = Plane::preset(16., snow);
        let mut sim = on(&hill, speed);
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        press(&mut sim, &hill, side);
        assert!(travel(&sim) < -0.95);
        assert!(sim.snapshot().velocity.z > 2.0);
        press(&mut sim, &hill, -side);
        assert!(travel(&sim) > 0.95);
    }
}

#[test]
fn switch_uses_the_tails_to_brake_and_does_not_push_with_poles() {
    let hill = Plane::preset(9., SnowPreset::FirmGroomed);
    let mut sim = on(&hill, 9.);
    for _ in 0..500 {
        sim.step(&hill, &InputFrame::default());
    }
    press(&mut sim, &hill, 1.);
    let mut coast = sim.clone();
    let mut pole = sim.clone();
    for _ in 0..1400 {
        sim.step(
            &hill,
            &InputFrame::from_axes(0., 0., 0., 1., Buttons::default()),
        );
        coast.step(&hill, &InputFrame::default());
        pole.step(
            &hill,
            &InputFrame::from_axes(0., 0., 0., 0., Buttons::POLE_PUSH),
        );
        assert_eq!(pole.snapshot().control.stroke, 0.);
    }
    assert!(travel(&sim) < -0.95);
    assert!(sim.snapshot().velocity.length() + 1. < coast.snapshot().velocity.length());
}
