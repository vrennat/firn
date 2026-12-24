//! The simulation as a whole: restart, pin, recording and what it publishes.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Recording, Setup, Sim, Spawn};
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

fn hill() -> Plane {
    Plane::preset(12.0, SnowPreset::FirmGroomed)
}

fn start() -> Spawn {
    Spawn {
        x: 0.0,
        z: 0.0,
        heading: DVec3::Z,
        speed: 8.0,
    }
}

fn hold(buttons: Buttons) -> InputFrame {
    InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, buttons)
}

#[test]
fn a_continuous_crust_fracture_has_one_onset_per_ski() {
    let hill = Plane::preset(20.0, SnowPreset::Crust);
    let input = InputFrame::from_axes(0.65, 0.0, 0.0, 0.0, Buttons::default());
    let mut sim = Sim::new(&hill, start(), Setup::default());
    for _ in 0..2 {
        let mut broken = [0; 2];
        let mut heard = [0; 2];
        let mut last = [None; 2];
        for tick in 0..1500 {
            sim.step(&hill, &input);
            for (i, ski) in sim.skier.skis.iter().enumerate() {
                broken[i] += usize::from(ski.report.crust_broke);
            }
            for event in &sim.snapshot().events {
                if let SimEvent::CrustBreak { ski } = *event {
                    assert!(sim.skier.skis[ski].report.crust_broke);
                    assert!(last[ski].is_none_or(|before| tick - before >= 100));
                    last[ski] = Some(tick);
                    heard[ski] += 1;
                }
            }
        }
        for i in 0..2 {
            assert!(broken[i] > 50, "no sustained fracture on ski {i}");
            assert!(
                (1..=6).contains(&heard[i]),
                "{} onsets on ski {i}",
                heard[i]
            );
        }
        sim.clear_tracks();
        sim.restart(&hill, start());
    }
}

#[test]
fn a_recording_runs_the_same_twice() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    let mut tape = Recording::new(start(), Setup::default());
    for i in 0..3000 {
        let steer = if i < 1000 { 0.0 } else { 0.5 };
        let input = InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default());
        tape.push(input);
        sim.step(&hill, &input);
    }
    let mut again = Sim::new(&hill, tape.spawn, tape.setup);
    for input in tape.ticks() {
        again.step(&hill, &input);
    }
    assert_eq!(sim.snapshot(), again.snapshot());
    assert_eq!(sim.marks, again.marks);
    assert_eq!(sim.tiles.net_mass(), again.tiles.net_mass());
}

#[test]
fn restart_returns_to_the_pin_and_keeps_tracks() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    for _ in 0..500 {
        sim.step(&hill, &hold(Buttons::default()));
    }
    sim.step(&hill, &hold(Buttons::SET_PIN));
    let pin = sim.pin().expect("pin is set");
    for _ in 0..1000 {
        sim.step(&hill, &hold(Buttons::default()));
    }
    let tracks = sim.tiles.len();
    let mut restarts = 0;
    for _ in 0..800 {
        sim.step(&hill, &hold(Buttons::RESTART));
        restarts += sim
            .snapshot()
            .events
            .iter()
            .filter(|e| matches!(e, SimEvent::Restart))
            .count();
    }
    assert_eq!(restarts, 1);
    let at = sim.snapshot().com;
    assert!((at.x - pin.x).hypot(at.z - pin.z) < 2.0, "{at} {pin:?}");
    assert!(sim.tiles.len() >= tracks);
}

#[test]
fn a_fall_becomes_a_ragdoll_and_restart_stands_up_again() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    sim.skier.pelvis.velocity.x += 9.0;
    sim.skier.upper.velocity.x += 9.0;
    let mut crashed = false;
    for _ in 0..4000 {
        sim.step(&hill, &hold(Buttons::default()));
        crashed |= sim.snapshot().mode == SkierMode::Crashed;
        assert!(sim.snapshot().com.is_finite());
    }
    assert!(crashed);
    for _ in 0..400 {
        sim.step(&hill, &hold(Buttons::RESTART));
    }
    assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
}

#[test]
fn marks_follow_both_skis_without_gaps() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    for _ in 0..1000 {
        sim.step(&hill, &hold(Buttons::default()));
    }
    let marks = sim.marks.drain();
    for ski in 0..2 {
        let mut last: Option<DVec3> = None;
        let mut worst = 0.0f64;
        for m in marks.iter().filter(|m| m.ski == ski) {
            assert!(m.depth[0] > -0.02 && m.depth[0] < 0.05, "{:?}", m.depth);
            if let Some(p) = last {
                worst = worst.max(m.position.distance(p) - f64::from(m.length));
            }
            last = Some(m.position);
        }
        assert!(last.is_some());
        assert!(worst < 0.01, "gap of {worst} m");
    }
}
