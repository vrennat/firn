//! Pushing off with poles and legs: from standing, on the flat, in every snow.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::SimEvent;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;
use std::thread;

fn button(down: bool) -> InputFrame {
    let buttons = if down {
        Buttons::POLE_PUSH
    } else {
        Buttons::default()
    };
    InputFrame {
        buttons,
        ..InputFrame::default()
    }
}

fn stand(hill: &Plane, speed: f64, ski: SkiPreset) -> Sim {
    let spawn = Spawn {
        x: 0.0,
        z: 0.0,
        heading: DVec3::Z,
        speed,
    };
    let setup = Setup {
        ski,
        ..Setup::default()
    };
    Sim::new(hill, spawn, setup)
}

/// Speed along the skis after each second, and the number of strokes.
fn pushing(
    sim: &mut Sim,
    hill: &Plane,
    seconds: usize,
    down: impl Fn(f64) -> bool,
) -> (Vec<f64>, usize) {
    let (mut speeds, mut strokes) = (vec![], 0);
    for i in 1..=seconds * 1000 {
        sim.step(hill, &button(down(i as f64 * TICK)));
        let s = sim.snapshot();
        strokes += s
            .events
            .iter()
            .filter(|e| **e == SimEvent::PolePush)
            .count();
        assert!(sim.fall().is_none(), "fell after {:.1} s", i as f64 * TICK);
        if i % 1000 == 0 {
            speeds.push(s.velocity.z);
        }
    }
    (speeds, strokes)
}

#[test]
fn a_held_brake_stops_on_the_flat_until_the_next_push() {
    let brake = InputFrame::from_axes(0., 0., 0., 1., Buttons::default());
    for snow in [
        SnowPreset::FirmGroomed,
        SnowPreset::Crust,
        SnowPreset::SettledPowder,
    ] {
        let hill = Plane::preset(0., snow);
        let mut sim = stand(&hill, 2., SkiPreset::AllMountain);
        for _ in 0..3500 {
            sim.step(&hill, &brake);
        }
        let at = sim.snapshot().com;
        assert!(at.z > 0.5);
        for _ in 0..1000 {
            sim.step(&hill, &brake);
            let s = sim.snapshot();
            assert!((s.com - at).with_y(0.).length() < 1e-8, "{snow:?}");
            assert!(s.velocity.with_y(0.).length() < 1e-8, "{snow:?}");
        }
        let (speed, _) = pushing(&mut sim, &hill, 2, |_| true);
        assert!(speed[1] > 0.5, "{snow:?} {speed:?}");
    }
}

#[test]
fn a_full_brake_holds_on_a_runout_wherever_the_skis_point() {
    let brake = InputFrame::from_axes(0., 0., 0., 1., Buttons::default());
    for (snow, heading) in [
        (SnowPreset::Crust, DVec3::Z),
        (SnowPreset::FirmGroomed, DVec3::X),
        (SnowPreset::ColdPowder, (DVec3::Z - DVec3::X).normalize()),
        (SnowPreset::SettledPowder, -DVec3::Z),
    ] {
        let hill = Plane::preset(8., snow);
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading,
                speed: 3.,
                ..Spawn::default()
            },
            Setup::default(),
        );
        for _ in 0..3000 {
            sim.step(&hill, &brake);
        }
        let at = sim.snapshot().com;
        for _ in 0..1000 {
            sim.step(&hill, &brake);
            let s = sim.snapshot();
            assert!((s.com - at).with_y(0.).length() < 1e-8, "{snow:?}");
            assert!(s.velocity.with_y(0.).length() < 1e-8, "{snow:?}");
        }
        if heading == DVec3::Z {
            for _ in 0..1500 {
                sim.step(&hill, &InputFrame::default());
            }
            assert!(sim.snapshot().velocity.z > 0.1);
        }
    }
}

#[test]
fn a_full_brake_sets_both_edges_across_a_steep_slope() {
    let brake = InputFrame::from_axes(0., 0., 0., 1., Buttons::default());
    for (snow, heading, holds) in [
        (SnowPreset::ColdPowder, DVec3::X, true),
        (SnowPreset::ColdPowder, -DVec3::X, true),
        (SnowPreset::FirmGroomed, DVec3::X, true),
        (SnowPreset::Crust, -DVec3::X, true),
        (SnowPreset::Ice, DVec3::X, false),
        (SnowPreset::ColdPowder, DVec3::Z, false),
    ] {
        // On this ice the static edge holds at 31 degrees but slips at 39.
        let pitch = if snow == SnowPreset::Ice { 39. } else { 31.4 };
        let hill = Plane::preset(pitch, snow);
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading,
                speed: 0.,
                ..Spawn::default()
            },
            Setup::default(),
        );
        for _ in 0..3000 {
            sim.step(&hill, &brake);
        }
        let at = sim.snapshot().com;
        for _ in 0..1000 {
            sim.step(&hill, &brake);
        }
        let movement = (sim.snapshot().com - at).with_y(0.).length();
        assert_eq!(movement < 0.01, holds, "{snow:?} {heading:?} {movement}");
        if holds {
            let at = sim.snapshot().com;
            for _ in 0..1000 {
                sim.step(&hill, &InputFrame::default());
            }
            assert!((sim.snapshot().com - at).with_y(0.).length() > 0.1);
        }
    }
}

#[test]
fn on_ice_a_stop_needs_enough_purchase_to_stay_put() {
    let brake = InputFrame::from_axes(0., 0., 0., 1., Buttons::default());
    for pitch in [4., 8.] {
        let hill = Plane::preset(pitch, SnowPreset::Ice);
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::X,
                speed: 2.,
                ..Spawn::default()
            },
            Setup::default(),
        );
        for _ in 0..4000 {
            sim.step(&hill, &brake);
        }
        let slide = sim.snapshot().velocity.with_y(0.).length();
        if pitch == 4. {
            assert!(slide < 1e-8, "{slide}");
        } else {
            assert!(slide > 0.5, "{slide}");
        }
    }
}

/// Holding the button has to get a skier moving wherever a run can end.
#[test]
fn holding_the_button_gets_you_across_the_flat() {
    // Snow, degrees downhill, and the least speed after six seconds, m/s.
    let cases = [
        (SnowPreset::FirmGroomed, 0.0, 5.0),
        (SnowPreset::FirmGroomed, -4.0, 2.0),
        (SnowPreset::SettledPowder, 0.0, 3.5),
        (SnowPreset::SettledPowder, -4.0, 1.0),
        (SnowPreset::ColdPowder, 0.0, 2.0),
        (SnowPreset::ColdPowder, 6.0, 4.5),
    ];
    let runs: Vec<_> = cases
        .into_iter()
        .flat_map(|case| [SkiPreset::Powder, SkiPreset::AllMountain].map(|ski| (case, ski)))
        .map(|((snow, slope, least), ski)| {
            thread::spawn(move || {
                let hill = Plane::preset(slope, snow);
                let (speeds, n) = pushing(&mut stand(&hill, 0.0, ski), &hill, 6, |_| true);
                let line: Vec<_> = speeds.iter().map(|v| format!("{v:5.2}")).collect();
                let name = format!("{:12} {snow:?} {slope} degrees", ski.name());
                (name, line.join(" "), n, speeds[5], least)
            })
        })
        .collect();
    let mut slow = vec![];
    for run in runs {
        let (name, line, n, last, least) = run.join().unwrap();
        println!("{name:44} {n} strokes {line}");
        if last < least {
            slow.push(name);
        }
    }
    assert!(slow.is_empty(), "too slow: {slow:?}");
}

/// On firm snow the legs push as well, the left and the right one in turn, and that is
/// good for about 30 mph. In deep snow only the poles do.
#[test]
fn skating_goes_faster_than_the_poles_alone() {
    let run = |snow| {
        let hill = Plane::preset(0.0, snow);
        let mut sim = stand(&hill, 0.0, SkiPreset::AllMountain);
        let (mut steps, mut fastest) = (vec![], 0.0_f64);
        for _ in 0..12_000 {
            sim.step(&hill, &button(true));
            let s = sim.snapshot();
            fastest = fastest.max(s.velocity.length());
            let up = s.boots[0].p.y - s.boots[1].p.y;
            let foot = usize::from(up < 0.0);
            if up.abs() > 0.03 && steps.last() != Some(&foot) {
                steps.push(foot);
            }
        }
        assert!(sim.fall().is_none(), "fell in {snow:?}");
        println!("{snow:?}: {fastest:.1} m/s, {} steps", steps.len());
        (fastest, steps.len())
    };
    let (firm, steps) = run(SnowPreset::FirmGroomed);
    let (powder, wading) = run(SnowPreset::ColdPowder);
    assert!(
        (13.2..14.2).contains(&firm) && steps >= 10,
        "{firm:.1} m/s, {steps} steps"
    );
    assert!(powder < 9.0 && wading < 3, "{powder:.1} m/s, {wading}");
}

/// Go held through a long turn on the flat keeps a skier moving, at 0.4.6's pace and not
/// at half of it, and no pole reaches forward at the speed of a carve.
#[test]
fn a_long_turn_keeps_its_speed() {
    let hill = Plane::preset(0.0, SnowPreset::FirmGroomed);
    for stick in [0.5, 1.0] {
        let mut sim = stand(&hill, 7.0, SkiPreset::AllMountain);
        let input = InputFrame::from_axes(stick, 0.0, 1.0, 0.0, Buttons::default());
        let (mut sum, mut fastest) = (0.0, 0.0_f64);
        for i in 0..12_000 {
            sim.step(&hill, &input);
            let s = sim.snapshot();
            let speed = s.velocity.length();
            if i >= 4_000 {
                sum += speed / 8_000.0;
            }
            if i > 1_000 && s.events.contains(&SimEvent::PolePush) {
                fastest = fastest.max(speed);
            }
        }
        assert!(
            fastest > 0.0,
            "stick {stick}: no pole push after the first second"
        );
        println!("stick {stick}: {sum:.1} m/s, fastest push at {fastest:.1}");
        assert!(sim.fall().is_none() && sum > 6.8 && fastest < 7.1);
    }
}

/// Nobody counts strokes: tapping in any rhythm works as well as holding.
#[test]
fn tapping_works_as_well_as_holding() {
    let hill = Plane::preset(0.0, SnowPreset::SettledPowder);
    let after = |down: fn(f64) -> bool| {
        let mut sim = stand(&hill, 0.0, SkiPreset::Powder);
        pushing(&mut sim, &hill, 4, down)
    };
    let (held, _) = after(|_| true);
    let (tapped, strokes) = after(|t| (t * 2.5).fract() < 0.2);
    println!("held {held:.1?}, tapped {tapped:.1?}, {strokes} strokes");
    assert!(tapped[3] > 0.9 * held[3], "{tapped:.1?} against {held:.1?}");
}

/// Around the speed where the poles stop helping, going must not switch between a push
/// and a tuck: the player's arms and back jerked there.
#[test]
fn a_push_and_a_tuck_never_mix() {
    for (slope, snow) in [
        (0.0, SnowPreset::FirmGroomed),
        (3.0, SnowPreset::FirmGroomed),
        (5.0, SnowPreset::SettledPowder),
        (14.0, SnowPreset::FirmGroomed),
    ] {
        let hill = Plane::preset(slope, snow);
        let mut sim = stand(&hill, 0.0, SkiPreset::Powder);
        let (mut mixed, mut strokes, mut fast) = (0.0_f64, 0, 0);
        for _ in 0..25_000 {
            sim.step(&hill, &button(true));
            let s = sim.snapshot();
            if s.control.stroke > 0.0 {
                mixed = mixed.max(s.control.tuck);
            }
            let speed = s.velocity.length();
            let pushed = s.events.contains(&SimEvent::PolePush);
            strokes += usize::from(pushed);
            // Skating goes on for longer than the poles alone.
            let last = if slope > 12.0 { 8.5 } else { 13.4 };
            fast += usize::from(pushed && speed > last);
        }
        println!("{slope} degrees: {strokes} strokes, tuck during one {mixed:.2}");
        assert!(sim.fall().is_none() && strokes > 1 && fast == 0, "{slope}");
        assert!(
            mixed < 0.1,
            "{slope} degrees: tucked {mixed:.2} in a stroke"
        );
    }
}

/// One tap is one stroke, and the next one does not start by itself.
#[test]
fn one_tap_is_one_stroke() {
    let hill = Plane::preset(0.0, SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, 0.0, SkiPreset::AllMountain);
    let (_, strokes) = pushing(&mut sim, &hill, 3, |t| t < 0.05);
    assert_eq!(strokes, 1);
}

/// Poles push at a run-out's pace, but not once the skis outrun them, and not
/// against the brakes.
#[test]
fn no_push_at_speed_or_against_the_brakes() {
    let hill = Plane::preset(6.0, SnowPreset::FirmGroomed);
    let strokes = |speed: f64, left: f64| {
        let mut sim = stand(&hill, speed, SkiPreset::AllMountain);
        let input = InputFrame::from_axes(0.0, 0.0, 0.0, left, Buttons::POLE_PUSH);
        (0..500)
            .filter(|_| {
                sim.step(&hill, &input);
                sim.snapshot().events.contains(&SimEvent::PolePush)
            })
            .count()
    };
    assert_eq!(strokes(6.0, 0.0), 1);
    assert_eq!(strokes(12.0, 0.0), 1);
    assert_eq!(strokes(13.6, 0.0), 0);
    assert_eq!(strokes(2.0, 1.0), 0);
}

#[test]
fn the_legs_can_start_without_a_pole_plant() {
    for snow in [SnowPreset::FirmGroomed, SnowPreset::ColdPowder] {
        let hill = Plane::preset(0., snow);
        let mut sim = stand(&hill, 0., SkiPreset::AllMountain);
        let go = InputFrame::from_axes(0., 0., 1., 0., Buttons::NO_POLES);
        let mut speeds = [0.; 4];
        let mut pushing = [false; 2];
        for ms in 0..4000 {
            sim.step(&hill, &go);
            let s = sim.snapshot();
            assert!(!s.events.contains(&SimEvent::PolePush));
            assert_eq!(s.control.stroke, 0.);
            assert_eq!(s.control.pole, 0.);
            for (active, step) in pushing.iter_mut().zip(sim.skier.skate.steps) {
                *active |= step.roll > 0.04 && step.at.x > 0.1 && step.at.y > 0.02;
            }
            if ms % 1000 == 999 {
                speeds[ms / 1000] = s.velocity.z;
            }
            assert!(sim.fall().is_none());
        }
        println!("unassisted {snow:?} {speeds:.2?}");
        if snow == SnowPreset::FirmGroomed {
            assert!(pushing == [true, true] && speeds[0] > 2.7 && speeds[3] > 7.5);
        } else {
            assert!(speeds[3] > 1.5);
        }
    }
}

#[test]
fn skating_without_poles_reaches_the_same_runout_speed() {
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, 0., SkiPreset::AllMountain);
    let go = InputFrame::from_axes(0., 0., 1., 0., Buttons::NO_POLES);
    let mut peak = 0_f64;
    for tick in 1..=16_000 {
        sim.step(&hill, &go);
        let s = sim.snapshot();
        assert!(!s.events.contains(&SimEvent::PolePush));
        assert!(sim.fall().is_none());
        if tick == 1000 {
            assert!(s.velocity.z > 3.5);
        }
        peak = peak.max(s.velocity.z);
    }
    assert!((13.2..14.2).contains(&peak), "{peak:.2} m/s");
}

#[test]
fn a_stride_reaches_the_inside_edge_early_and_yields_to_the_brake() {
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, 0., SkiPreset::AllMountain);
    let (v, n) = pushing(&mut sim, &hill, 3, |_| true);
    assert!(v[0] > 4.0 && v[2] > 9.0 && n == 4, "{v:.2?}, strokes {n}");
    let both = InputFrame::from_axes(0., 0., 1., 1., Buttons::default());
    for _ in 0..800 {
        sim.step(&hill, &both);
        assert_eq!(sim.snapshot().control.stroke, 0.);
        assert!(!sim.snapshot().events.contains(&SimEvent::PolePush));
    }
    assert!(sim.snapshot().velocity.length() < v[2] - 0.5);
}

#[test]
fn pitch_changes_the_handoff_from_skating_to_tuck_at_twenty_mph() {
    let mut tuck = vec![];
    for slope in [0., 6., 14., 18.] {
        let hill = Plane::preset(slope, SnowPreset::FirmGroomed);
        let mut sim = stand(&hill, 8.9408, SkiPreset::AllMountain);
        let go = InputFrame::from_axes(0., 0., 1., 0., Buttons::NO_POLES);
        let mut roll = 0.0_f64;
        for _ in 0..400 {
            sim.step(&hill, &go);
            for foot in sim.skier.skate.steps {
                roll = roll.max(foot.roll);
            }
        }
        let s = sim.snapshot();
        println!(
            "pitch {slope} speed {:.2} roll {roll:.3} tuck {:.3}",
            s.velocity.length(),
            s.control.tuck
        );
        assert!(sim.fall().is_none());
        if slope <= 6. {
            assert!(roll > 0.02 && s.control.tuck < 0.05);
        } else {
            assert!(roll < 0.02);
        }
        tuck.push(s.control.tuck);
    }
    assert!(tuck[3] > 0.45 && tuck[3] > tuck[2]);
}
