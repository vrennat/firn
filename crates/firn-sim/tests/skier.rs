//! Stage 4 exit tests (SPEC section 16): the skier on firm snow. Assist level 1
//! unless stated. Everything goes through `Sim` and the robot pilots, so these
//! runs are the ones a player could make.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, ControlScheme, InputFrame};
use firn_sim::math::G;
use firn_sim::pilot::{Pilot, Plan, aim, ski};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::Assist;
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

use std::f64::consts::FRAC_PI_2;

fn start(heading: DVec3, speed: f64) -> Spawn {
    Spawn {
        x: 0.0,
        z: 0.0,
        heading,
        speed,
    }
}

fn stand(hill: &Plane, heading: DVec3, speed: f64, setup: Setup) -> Sim {
    Sim::new(hill, start(heading, speed), setup)
}

fn stick(steer: f64, right: f64, left: f64) -> InputFrame {
    InputFrame::from_axes(steer, 0.0, right, left, Buttons::default())
}

fn seconds(t: f64) -> usize {
    (t / TICK).round() as usize
}

#[test]
fn straight_run_reaches_the_terminal_speed_worked_out_by_hand() {
    let slope = 20.0f64.to_radians();
    let hill = Plane::preset(20.0, SnowPreset::FirmGroomed);
    let mu = SnowTuning::default().mu_packed;
    // The runs end near sea level.
    let rho = 1.225;
    let probe = stand(&hill, DVec3::Z, 20.0, Setup::default());
    let area = probe.skier.tune.drag_area[0];
    let weight = probe.skier.mass() * G;
    let by_hand = (weight * (slope.sin() - mu * slope.cos()) / (0.5 * rho * area)).sqrt();
    // Approach it from both sides.
    for factor in [0.93, 1.07] {
        let mut sim = stand(&hill, DVec3::Z, by_hand * factor, Setup::default());
        let r = ski(&mut sim, &hill, &mut Pilot::new(Plan::Glide, 0), 30.0);
        assert!(r.stood >= 30.0, "fell after {:.1} s", r.stood);
        let off = r.speed / by_hand - 1.0;
        println!("terminal {:.2} m/s, by hand {by_hand:.2}", r.speed);
        assert!(off.abs() < 0.05, "{:.2} against {by_hand:.2} m/s", r.speed);
    }
}

#[test]
fn traverse_holds_its_line() {
    let hill = Plane::preset(25.0, SnowPreset::FirmGroomed);
    for side in [1.0, -1.0] {
        let mut sim = stand(&hill, DVec3::X * side, 8.0, Setup::default());
        let from = sim.snapshot().com;
        for i in 0..seconds(20.0) {
            sim.step(&hill, &InputFrame::default());
            assert!(sim.fall().is_none(), "fell after {i} ticks");
            let d = sim.snapshot().com - from;
            assert!(-d.y < 1.0, "dropped 1 m in {:.0} m", d.x.abs());
            if d.x.abs() > 50.0 || sim.snapshot().velocity.length() < 0.5 {
                println!("{:.1} m across, dropped {:.2} m", d.x, -d.y);
                break;
            }
        }
    }
}

#[test]
fn flat_skis_slip_and_edges_stop_them() {
    let hill = Plane::preset(25.0, SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, DVec3::X, 0.5, Setup::default());
    let down = DVec3::new(0.0, -25.0f64.to_radians().sin(), 25.0f64.to_radians().cos());
    for _ in 0..seconds(1.0) {
        sim.step(&hill, &InputFrame::default());
    }
    assert!(
        sim.snapshot().velocity.length() < 1.0,
        "does not stand still"
    );
    for _ in 0..seconds(1.0) {
        sim.step(&hill, &stick(0.0, 0.0, 1.0));
    }
    let slip = sim.snapshot().velocity.dot(down);
    assert!(sim.fall().is_none() && slip > 1.0, "slips at {slip:.2} m/s");
    let from = sim.snapshot().com;
    for _ in 0..seconds(3.0) {
        sim.step(&hill, &InputFrame::default());
    }
    let s = sim.snapshot();
    let gone = (s.com - from).dot(down);
    println!("slip {slip:.2} m/s, stopped in {gone:.2} m");
    assert!(sim.fall().is_none(), "fell while stopping");
    assert!(s.velocity.dot(down) < 0.2 && gone < 2.0, "slid {gone:.2} m");
}

#[test]
fn ten_linked_carves() {
    // A ski cannot carve faster than about sqrt(g R), so this uses the slope,
    // ski and speed where a carve exists at all.
    let hill = Plane::preset(15.0, SnowPreset::SoftGroomed);
    let plan = Plan::Links {
        stick: 0.55,
        across: 0.8,
    };
    let mut sim = stand(&hill, DVec3::Z, 9.0, Setup::default());
    let mut pilot = Pilot::new(plan, 0);
    let (mut slips, mut mid, mut last) = (Vec::new(), Vec::new(), 0);
    for i in 0..seconds(45.0) {
        let input = pilot.drive(&sim, &hill);
        sim.step(&hill, &input);
        assert!(
            sim.fall().is_none(),
            "fell after {:.1} s and {} turns",
            i as f64 * TICK,
            pilot.turns
        );
        let sense = &sim.skier.control.sense;
        // Mid-turn: skis near the fall line and the body well inside.
        if sense.heading.x.abs() < 0.25 && sense.lean.abs() > 0.25 {
            mid.push(sense.skid.to_degrees().abs());
        }
        if pilot.turns != last {
            last = pilot.turns;
            if !mid.is_empty() {
                slips.push(mid.iter().sum::<f64>() / mid.len() as f64);
            }
            mid.clear();
            if last >= 11 {
                break;
            }
        }
    }
    println!("mid-turn slip by turn: {slips:.1?}");
    assert!(pilot.turns >= 10, "only {} turns", pilot.turns);
    let mean = slips.iter().sum::<f64>() / slips.len() as f64;
    assert!(mean < 3.0, "mid-turn slip averages {mean:.1} degrees");
}

#[test]
fn skidded_turns_hold_speed_down_a_steep_slope() {
    let hill = Plane::preset(30.0, SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, aim(0.5), 8.0, Setup::default());
    let mut pilot = Pilot::new(
        Plan::Reach {
            x: 0.0,
            z: 2000.0,
            speed: 9.0,
        },
        0,
    );
    let r = ski(&mut sim, &hill, &mut pilot, 25.0);
    println!("{r:?}");
    assert!(r.stood >= 25.0, "fell after {:.1} s", r.stood);
    assert!(r.top_speed <= 12.0, "reached {:.1} m/s", r.top_speed);
    assert!(r.turns >= 4, "{} turns", r.turns);
}

#[test]
fn hockey_stop() {
    let hill = Plane::preset(20.0, SnowPreset::FirmGroomed);
    for seed in [0, 1] {
        let mut sim = stand(&hill, DVec3::Z, 20.0, Setup::default());
        let mut pilot = Pilot::new(Plan::Stop, seed);
        // The pilot glides for half a second first.
        let glide = ski(&mut sim, &hill, &mut pilot, 0.5);
        let from = sim.snapshot().com;
        assert!(glide.stood >= 0.5);
        let mut far = None;
        for _ in 0..seconds(8.0) {
            let input = pilot.drive(&sim, &hill);
            sim.step(&hill, &input);
            assert!(
                sim.fall().is_none(),
                "fell at {:.1} m/s",
                sim.snapshot().velocity.length()
            );
            if sim.snapshot().velocity.length() < 1.0 {
                far = Some((sim.snapshot().com - from).length());
                break;
            }
        }
        let far = far.expect("never stopped");
        println!("stopped in {far:.1} m");
        assert!(far < 35.0, "took {far:.1} m");
    }
}

#[test]
fn edge_change_is_quick_and_light() {
    let hill = Plane::preset(15.0, SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, DVec3::Z, 10.0, Setup::default());
    let mut pilot = Pilot::new(
        Plan::Links {
            stick: 0.55,
            across: 0.6,
        },
        0,
    );
    let weight = sim.skier.mass() * G * 15.0f64.to_radians().cos();
    let (mut times, mut lightest) = (Vec::new(), Vec::new());
    let (mut since, mut least, mut settled) = (None, 1.0f64, false);
    for i in 0..seconds(20.0) {
        let input = pilot.drive(&sim, &hill);
        sim.step(&hill, &input);
        assert!(sim.fall().is_none(), "fell after {} ms", i);
        let e = &sim.skier.control.sense.edge;
        let edge = (0.5 * (e[0] + e[1])).to_degrees();
        let load = sim.skier.skis[0].report.load + sim.skier.skis[1].report.load;
        // From 15 degrees on one side to 15 on the other.
        match since {
            None if settled && edge.abs() < 15.0 => {
                since = Some((i, edge.signum()));
                least = 1.0;
                settled = false;
            }
            Some((from, side)) => {
                least = least.min(load / weight);
                if edge * side < -15.0 {
                    times.push((i - from) as f64 * TICK);
                    lightest.push(least);
                    since = None;
                }
            }
            None => settled |= edge.abs() > 20.0,
        }
    }
    println!("edge changes {times:.2?} s, lightest {lightest:.2?} of body weight");
    assert!(times.len() >= 2, "{} edge changes", times.len());
    for t in &times {
        assert!((0.3..=0.8).contains(t), "an edge change took {t:.2} s");
    }
    assert!(lightest.iter().all(|l| *l < 0.8), "no unweighting");
}

#[test]
fn harder_snow_lets_go_sooner() {
    // Largest sideways push that lasts through a full-stick turn, by snow.
    let hold = |snow| {
        let hill = Plane::preset(10.0, snow);
        let mut sim = stand(&hill, DVec3::Z, 9.0, Setup::default());
        let mut pilot = Pilot::new(Plan::Hold(1.0), 0);
        let (mut sum, mut n) = (0.0, 0.0);
        for i in 0..seconds(3.5) {
            let input = pilot.drive(&sim, &hill);
            sim.step(&hill, &input);
            if sim.fall().is_some() {
                break;
            }
            if i > 2000 {
                let s = &sim.skier;
                let right = s.control.sense.right;
                let f = s.skis[0].report.force + s.skis[1].report.force;
                sum += f.dot(right);
                n += s.mass() * G;
            }
        }
        sum / n
    };
    // Section 6.4: soft and firm groomed carve, hardpack lets go when pushed,
    // ice barely holds.
    let [soft, firm, hard, ice] = [
        SnowPreset::SoftGroomed,
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
        SnowPreset::Ice,
    ]
    .map(hold);
    println!(
        "sideways force over weight: soft {soft:.2} firm {firm:.2} hard {hard:.2} ice {ice:.2}"
    );
    assert!(firm > hard && hard > ice, "{firm:.2} {hard:.2} {ice:.2}");
    assert!(soft > hard, "{soft:.2} {hard:.2}");
}

#[test]
fn only_training_wheels_push_from_outside() {
    let hill = Plane::preset(15.0, SnowPreset::FirmGroomed);
    for assist in [Assist::Raw, Assist::SkilledLegs, Assist::TrainingWheels] {
        let setup = Setup {
            assist,
            ..Setup::default()
        };
        let mut sim = stand(&hill, DVec3::Z, 8.0, setup);
        let mut pilot = Pilot::new(Plan::Random, 7);
        let bound = sim.skier.tune.assist_torque;
        let mut most: f64 = 0.0;
        for _ in 0..seconds(6.0) {
            let input = pilot.drive(&sim, &hill);
            let before = sim.skier.clone();
            sim.step(&hill, &input);
            if sim.fall().is_some() {
                break;
            }
            let s = &sim.skier;
            // Momentum changes only by gravity, snow, air and poles.
            let snow = s.skis[0].report.force + s.skis[1].report.force;
            let push = snow + s.outside.drag + s.poles - DVec3::Y * (s.mass() * G);
            let change = (s.velocity() - before.velocity()) * (s.mass() / TICK);
            let miss = (change - push).length();
            assert!(miss < 1.0, "{assist:?}: {miss:.2} N from nowhere");
            most = most.max(s.outside.assist.length());
            assert!((0.0..=1.0).contains(&s.control.effort));
        }
        println!("{assist:?}: outside torque up to {most:.0} N m");
        match assist {
            Assist::TrainingWheels => assert!(most > 0.0 && most <= bound + 1e-9),
            _ => assert!(most == 0.0),
        }
    }
}

fn soak(seed: u64, length: f64) {
    let hill = Plane::preset(18.0, SnowPreset::FirmGroomed);
    let setup = Setup {
        scheme: if seed.is_multiple_of(2) {
            ControlScheme::ExtendFlex
        } else {
            ControlScheme::PopDrift
        },
        seed,
        ..Setup::default()
    };
    let mut sim = stand(&hill, DVec3::Z, 5.0, setup);
    let mut pilot = Pilot::new(Plan::Random, seed);
    let (mut down, mut falls) = (0, 0);
    for i in 0..seconds(length) {
        let input = pilot.drive(&sim, &hill);
        sim.step(&hill, &input);
        let s = sim.snapshot();
        assert!(
            s.com.is_finite() && s.velocity.is_finite(),
            "seed {seed} tick {i}"
        );
        assert!(
            s.velocity.length() < 80.0,
            "seed {seed}: {}",
            s.velocity.length()
        );
        if sim.fall().is_some() {
            down += 1;
            if down > 1500 {
                falls += 1;
                down = 0;
                let here = sim.here();
                sim.restart(
                    &hill,
                    Spawn {
                        heading: DVec3::Z,
                        speed: 5.0,
                        ..here
                    },
                );
            }
        }
    }
    println!("seed {seed}: {falls} falls in {length} s");
}

#[test]
fn random_input_never_breaks_the_numbers() {
    for seed in 0..20 {
        soak(seed, 12.0);
    }
}

/// The full test from the spec. About ten minutes:
/// `cargo test --release --test skier -- --ignored soak`.
#[test]
#[ignore = "takes minutes; run by `cargo xtask scenarios soak`"]
fn long_soak() {
    std::thread::scope(|scope| {
        for lane in 0..5 {
            scope.spawn(move || {
                for seed in (lane..20).step_by(5) {
                    soak(seed, 600.0);
                }
            });
        }
    });
}

#[test]
fn mirrored_input_gives_a_mirrored_run() {
    let hill = Plane::preset(12.0, SnowPreset::FirmGroomed);
    let mut a = stand(&hill, DVec3::Z, 9.0, Setup::default());
    let mut b = stand(&hill, DVec3::Z, 9.0, Setup::default());
    let mut worst: f64 = 0.0;
    for i in 0..seconds(5.0) {
        let steer = match i {
            0..800 => 0.0,
            800..2600 => 0.5,
            _ => -0.4,
        };
        let input = stick(steer, 0.0, 0.0);
        a.step(&hill, &input);
        b.step(&hill, &input.mirrored());
        let (p, q) = (a.snapshot().com, b.snapshot().com);
        worst = worst.max((p - DVec3::new(-q.x, q.y, q.z)).length());
    }
    println!("mirror error {:.2e} m", worst);
    assert!(a.fall().is_none());
    assert!(worst < 1.0e-3, "{worst:.2e} m apart");
}

#[test]
fn the_skis_answer_the_stick() {
    let hill = Plane::preset(12.0, SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, DVec3::Z, 9.0, Setup::default());
    for _ in 0..seconds(1.0) {
        sim.step(&hill, &InputFrame::default());
    }
    let edge = |sim: &Sim| {
        let e = sim.skier.control.sense.edge;
        (0.5 * (e[0] + e[1])).to_degrees()
    };
    let mut trace = Vec::new();
    for _ in 0..seconds(2.0) {
        sim.step(&hill, &stick(0.6, 0.0, 0.0));
        trace.push(edge(&sim));
    }
    let end = trace[1500..].iter().sum::<f64>() / 500.0;
    let first = trace.iter().position(|e| *e > 0.5).unwrap_or(9999);
    let most = trace.iter().position(|e| *e > 0.9 * end).unwrap_or(9999);
    println!("edge {end:.0} degrees; moves after {first} ms, 90% after {most} ms");
    assert!(first <= 50, "first moves after {first} ms");
    assert!((250..=400).contains(&most), "90% after {most} ms");
}

#[test]
fn both_schemes_and_all_skis_link_turns() {
    for ski_kind in SkiPreset::ALL {
        for scheme in [ControlScheme::ExtendFlex, ControlScheme::PopDrift] {
            let hill = Plane::preset(14.0, SnowPreset::SoftGroomed);
            let setup = Setup {
                ski: ski_kind,
                scheme,
                ..Setup::default()
            };
            let mut sim = stand(&hill, aim(FRAC_PI_2 * 0.2), 8.0, setup);
            let mut pilot = Pilot::new(
                Plan::Links {
                    stick: 0.5,
                    across: 0.6,
                },
                1,
            );
            let r = ski(&mut sim, &hill, &mut pilot, 12.0);
            assert!(
                r.stood >= 12.0 && r.turns >= 2,
                "{} {scheme:?}: stood {:.1} s, {} turns",
                ski_kind.name(),
                r.stood,
                r.turns
            );
        }
    }
}

#[test]
fn gliding_slightly_off_the_fall_line_stays_quiet() {
    // A perfectly aligned start on a uniform plane can hide an unstable
    // lateral controller. Start a fraction of a degree across soft snow.
    let hill = Plane::preset(31.0, SnowPreset::SettledPowder);
    for side in [-1.0, 1.0] {
        let mut sim = stand(&hill, aim(side * 0.005), 2.5, Setup::default());
        let mut peak_edge = 0.0_f64;
        let mut peak_twist = 0.0_f64;
        for _ in 0..seconds(4.0) {
            sim.step(&hill, &InputFrame::default());
            let s = &sim.skier;
            let f = &s.control.sense;
            let chest = s.upper.pose.forward();
            let twist = chest.dot(f.right).atan2(chest.dot(f.heading));
            peak_edge = peak_edge.max(s.control.edge.abs().to_degrees());
            peak_twist = peak_twist.max(twist.abs().to_degrees());
            assert!(sim.fall().is_none());
            assert_eq!(s.poles, DVec3::ZERO);
            assert_eq!(s.outside.assist, DVec3::ZERO);
        }
        assert!(
            peak_edge < 5.0 && peak_twist < 5.0,
            "side {side}: peak edge request {peak_edge:.2}°, twist {peak_twist:.2}°"
        );
    }
}

#[test]
fn a_buried_ski_still_turns_on_stick_alone() {
    // Damping the neutral oscillation would be easy if the skier never turned.
    let hill = Plane::preset(31.0, SnowPreset::SettledPowder);
    for side in [-1.0, 1.0] {
        let mut sim = stand(&hill, DVec3::Z, 2.5, Setup::default());
        for i in 0..seconds(4.0) {
            let steer = if i < seconds(1.0) { 0.0 } else { side };
            sim.step(&hill, &stick(steer, 0.0, 0.0));
            assert!(sim.fall().is_none());
            assert_eq!(sim.skier.poles, DVec3::ZERO);
            assert_eq!(sim.skier.outside.assist, DVec3::ZERO);
        }
        let v = sim.snapshot().velocity;
        let turn = (-side * v.x).atan2(v.z).to_degrees();
        println!("side {side}: path turned {turn:.2}°");
        assert!(turn > 10.0, "side {side}: path turned {turn:.2}°");
    }
}
