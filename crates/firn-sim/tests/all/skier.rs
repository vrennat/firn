//! Stage 4 exit tests (SPEC section 16): the skier on firm snow. Everything goes through `Sim` and the robot pilots, so these
//! runs are the ones a player could make.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::G;
use firn_sim::pilot::{Pilot, Plan, aim, ski};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::Skier;
use firn_sim::snapshot::SkierMode;
use firn_sim::snow::{ContactProfile, SnowPreset, SnowTuning, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, SurfacePoint, Terrain};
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
    InputFrame::from_axes(steer, 0.0, 0.0, left, Buttons::default()).with_body(right, 0.0)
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
        let across = (sim.snapshot().com.x - from.x) * side;
        assert!(across > 1.0, "only traversed {across:.2} m");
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
        sim.step(&hill, &stick(0.0, 0.0, 0.75));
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

    let start = s.com;
    for _ in 0..seconds(1.0) {
        sim.step(&hill, &stick(0.0, 0.0, 1.0));
    }
    let s = sim.snapshot();
    let drift = (s.com - start).dot(down).abs();
    println!("full brake drift {drift:.3} m in 1 s");
    assert!(sim.fall().is_none() && drift < 0.1, "drifted {drift:.3} m");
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

/// At the waist of a linked turn the skis pass flat together. The inside
/// edges that steady a straight run should not catch against each other.
#[test]
fn rolling_across_flat_does_not_set_both_inside_edges() {
    for snow in [SnowPreset::Ice, SnowPreset::FirmGroomed] {
        let hill = Plane::preset(15., snow);
        let mut sim = stand(&hill, DVec3::Z, 13., Setup::default());
        let mut pilot = Pilot::new(
            Plan::Links {
                stick: 0.72,
                across: 0.65,
            },
            0,
        );
        let mut last = 0.;
        let mut gaps = Vec::new();
        for _ in 0..seconds(15.) {
            let input = pilot.drive(&sim, &hill);
            sim.step(&hill, &input);
            assert!(sim.fall().is_none());
            let [l, r] = sim.skier.control.sense.edge.map(f64::to_degrees);
            let edge = (l + r) * 0.5;
            if edge.abs() > 15. {
                last = edge;
            } else if edge * last < 0. {
                gaps.push((l - r).abs());
                last = 0.;
            }
        }
        println!("{snow:?}: {gaps:.2?} degrees between edges at flat");
        assert!(gaps.len() >= 3);
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        assert!(mean < 3., "opposing edges on {snow:?}: {mean:.2} degrees");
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
fn nothing_pushes_from_outside() {
    let hill = Plane::preset(15.0, SnowPreset::FirmGroomed);
    let mut sim = stand(&hill, DVec3::Z, 8.0, Setup::default());
    let mut pilot = Pilot::new(Plan::Random, 7);
    for _ in 0..seconds(6.0) {
        let input = pilot.drive(&sim, &hill);
        let before = sim.skier.clone();
        sim.step(&hill, &input);
        if sim.fall().is_some() {
            break;
        }
        let s = &sim.skier;
        // Momentum changes only by gravity, snow, air, poles and the hand.
        let snow = s.skis[0].report.force + s.skis[1].report.force;
        let push = snow + s.outside.drag + s.poles - DVec3::Y * (s.mass() * G)
            + s.outside.hand.hold
            + s.outside.hand.catch
            + s.outside.hand.guide * s.mass();
        // Evaluate the force against the velocity it was applied to.
        // Across the skis is not necessarily across the path during a skid.
        let hand = &s.outside.hand;
        for force in [hand.hold, hand.catch, hand.guide * s.mass()] {
            let power = force.dot(before.velocity());
            assert!(power < 1e-7, "steadying hand added {power} W");
        }
        let change = (s.velocity() - before.velocity()) * (s.mass() / TICK);
        let miss = (change - push).length();
        assert!(miss < 1.0, "{miss:.2} N from nowhere");
        assert!((0.0..=1.0).contains(&s.control.effort));
    }
}

fn soak(seed: u64, length: f64) {
    let hill = Plane::preset(18.0, SnowPreset::FirmGroomed);
    let setup = Setup {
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
    assert_eq!(sim.snapshot().tick, seconds(length) as u64, "seed {seed}");
    println!("seed {seed}: {falls} falls in {length} s");
}

#[test]
fn random_input_never_breaks_the_numbers() {
    for seed in 0..20 {
        soak(seed, 12.0);
    }
}

#[test]
fn mirrored_input_gives_a_mirrored_run() {
    let hill = Plane::preset(12.0, SnowPreset::FirmGroomed);
    let mut a = stand(&hill, DVec3::Z, 9.0, Setup::default());
    let mut b = stand(&hill, DVec3::Z, 9.0, Setup::default());
    let mut worst: f64 = 0.0;
    let mut apart: f64 = 0.0;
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
        apart = apart.max(q.x - p.x);
        worst = worst.max((p - DVec3::new(-q.x, q.y, q.z)).length());
    }
    println!("mirror error {:.2e} m", worst);
    assert!(a.fall().is_none());
    assert!(apart > 2.0, "mirrored turns separated by only {apart:.2} m");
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

/// The stick goes from full left to full right. A player sees the path stop turning
/// left, turn right and go on turning right, and the body roll over without a snap.
#[test]
fn a_turn_the_other_way_comes_at_once() {
    let late = |snow, slope: f64, speed: f64| {
        let hill = Plane::preset(slope, snow);
        let setup = Setup {
            ski: SkiPreset::AllMountain,
            ..Setup::default()
        };
        let mut sim = stand(&hill, DVec3::Z, speed, setup);
        for _ in 0..seconds(1.0) {
            sim.step(&hill, &stick(-1.0, 0.0, 0.0));
        }
        let way = |sim: &Sim| {
            let v = sim.skier.velocity();
            (-v.x).atan2(v.z).to_degrees()
        };
        let (mut ways, mut chest) = (vec![way(&sim)], 0.0f64);
        for _ in 0..seconds(2.0) {
            sim.step(&hill, &stick(1.0, 0.0, 0.0));
            assert!(sim.fall().is_none());
            ways.push(way(&sim));
            let turns = sim.skier.upper.spin.dot(sim.skier.control.sense.normal);
            chest = chest.max(turns.abs().to_degrees());
        }
        // Degrees per second over the last 80 ms.
        let rate = |i: usize| (ways[i] - ways[i - 80]) / (80.0 * TICK);
        let end = (1500..2000).map(rate).sum::<f64>() / 500.0;
        let from = |share: f64| (80..2000).find(|i| rate(*i) > share * end).unwrap_or(9999);
        let marks = [0.0, 0.7, 0.9].map(from);
        let dip = (marks[1]..1400).map(rate).fold(f64::MAX, f64::min) / end;
        println!(
            "{snow:?} {slope} deg {speed} m/s: {end:.0} deg/s; stops the old way after {}, \
             70% after {}, 90% after {} ms, then at least {dip:.2}; chest {chest:.0} deg/s",
            marks[0], marks[1], marks[2]
        );
        (marks, dip, chest)
    };
    use SnowPreset::{FirmGroomed, SettledPowder};
    for (snow, slope, longer) in [
        (FirmGroomed, 12.0, 1.0),
        (FirmGroomed, 25.0, 1.0),
        (SettledPowder, 25.0, 1.33),
    ] {
        for speed in [9.0, 16.0] {
            let (marks, dip, chest) = late(snow, slope, speed);
            let within = [240.0, 700.0, 1000.0].map(|ms| ms * longer);
            for (at, within) in marks.into_iter().zip(within) {
                assert!(at as f64 <= within, "{at} ms, not within {within:.0}");
            }
            assert!(dip > 0.5, "falls back to {dip:.2} of the turn");
            assert!(chest < 85.0, "the chest whips round at {chest:.0} deg/s");
        }
    }
}

/// A slope of wind-packed snow with low swells of a few metres, up to some 3 cm.
struct Swells(Plane);

impl Terrain for Swells {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut at = self.0.surface(x, z);
        for (long, way) in [(3.1, 0.4), (4.3, -0.7), (6.2, 0.1), (9.0, 1.2)] {
            let (across, along) = f64::sin_cos(way);
            let k = std::f64::consts::TAU / long;
            let (rise, slope) = (k * (x * across + z * along) + long).sin_cos();
            let high = 0.0015 * long;
            at.height += high * rise;
            at.dhdx += high * k * across * slope;
            at.dhdz += high * k * along * slope;
        }
        at
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.0.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.0.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.0.bounds()
    }
}

/// "Still a lot of wobble on both inside and outside ski on turns" (the player,
/// 2026-12-24). The skier leaned on what the snow gave a tenth of a second ago, the
/// snow answered the lean, and both edges swung with it all through the turn.
#[test]
fn both_skis_lie_still_in_a_settled_turn() {
    let hill = Swells(Plane::preset(24.0, SnowPreset::WindPacked));
    let (mut squares, mut n) = ([0.0; 2], 0.0);
    for speed in [16.0, 20.0, 24.0, 28.0] {
        for side in [1.0, -1.0] {
            let setup = Setup {
                ski: SkiPreset::Powder,
                ..Setup::default()
            };
            let mut sim = Sim::new(&hill, start(DVec3::Z, speed), setup);
            let edges: Vec<[f64; 2]> = (0..seconds(2.8))
                .map(|_| {
                    sim.step(&hill, &stick(side, 0.0, 0.0));
                    assert!(sim.fall().is_none(), "fell at {speed} m/s");
                    let e = sim.skier.control.sense.edge.map(f64::to_degrees);
                    // Outside first.
                    if side > 0.0 { e } else { [e[1], e[0]] }
                })
                .collect();
            assert!(side * sim.snapshot().com.x < -1.0, "no turn at {speed} m/s");
            // What changes faster than the turn itself, some 1.5 Hz.
            let half = seconds(0.2);
            for i in seconds(1.2)..edges.len() - half {
                let near = &edges[i - half..=i + half];
                for k in 0..2 {
                    let mean = near.iter().map(|e| e[k]).sum::<f64>() / near.len() as f64;
                    squares[k] += (edges[i][k] - mean).powi(2);
                }
                n += 1.0;
            }
        }
    }
    let [outside, inside] = squares.map(|s| (s / n).sqrt());
    println!("edges swing: outside {outside:.2}, inside {inside:.2} degrees");
    assert!(outside < 0.9, "the outside ski rolls {outside:.2} degrees");
    assert!(inside < 0.8, "the inside ski rolls {inside:.2} degrees");
}

#[test]
fn all_skis_link_turns() {
    for ski_kind in SkiPreset::ALL {
        let hill = Plane::preset(14.0, SnowPreset::SoftGroomed);
        let setup = Setup {
            ski: ski_kind,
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
            "{}: stood {:.1} s, {} turns",
            ski_kind.name(),
            r.stood,
            r.turns
        );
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
            peak_edge = peak_edge.max(s.control.edge().abs().to_degrees());
            peak_twist = peak_twist.max(twist.abs().to_degrees());
            assert!(sim.fall().is_none());
            assert_eq!(s.poles, DVec3::ZERO);
        }
        assert!(
            sim.snapshot().com.z > 1.0,
            "side {side}: never glided downhill"
        );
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
        }
        let v = sim.snapshot().velocity;
        let turn = (-side * v.x).atan2(v.z).to_degrees();
        println!("side {side}: path turned {turn:.2}°");
        assert!(turn > 10.0, "side {side}: path turned {turn:.2}°");
    }
}

/// Deep snow that rolls over from a gentle slope into a steep one, 40 m down.
struct Roll {
    snow: Plane,
    /// Slopes above and below, and over how many metres one becomes the other.
    grade: [f64; 2],
    over: f64,
}

impl Terrain for Roll {
    fn surface(&self, _: f64, z: f64) -> SurfacePoint {
        let [above, below] = self.grade;
        let in_roll = (z - 40.0).clamp(0.0, self.over);
        let past = (z - 40.0 - self.over).max(0.0);
        let bend = (below - above) / self.over;
        SurfacePoint {
            height: -above * (z - past) - 0.5 * bend * in_roll * in_roll - below * past,
            dhdx: 0.0,
            dhdz: -(above + bend * in_roll),
        }
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.snow.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.snow.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.snow.bounds()
    }
}

fn tan(degrees: f64) -> f64 {
    degrees.to_radians().tan()
}

/// A run-in of 18 degrees, a lip, a drop down a steep face, and a long landing.
struct Jump {
    snow: Plane,
    /// Height every quarter metre, from 60 m before the lip.
    heights: Vec<f64>,
}

impl Jump {
    const POSTS: f64 = 0.25;

    fn new(snow: SnowPreset, lip: f64, drop: f64, landing: f64) -> Self {
        Self::shaped(snow, |z| match z {
            z if z < -8.0 => tan(18.0),
            z if z < 0.0 => tan(18.0) + (tan(lip) - tan(18.0)) * (z / 8.0 + 1.0),
            z if z < 0.9 * drop => 1.0 / 0.9,
            _ => tan(landing),
        })
    }

    /// A face of ledges and cliff bands below a flat lip, 45 degrees on average.
    fn cliffs() -> Self {
        Self::shaped(SnowPreset::ColdPowder, |z| match z {
            z if z < 0.0 => tan(10.0),
            z if z < 130.0 && (z / 16.0).fract() < 0.4 => tan(68.0),
            z if z < 130.0 => tan(12.0),
            _ => tan(40.0),
        })
    }

    fn shaped(snow: SnowPreset, slope: impl Fn(f64) -> f64) -> Self {
        let mut heights = vec![0.0];
        for i in 0..2400 {
            let z = (f64::from(i) + 0.5) * Self::POSTS - 60.0;
            heights.push(heights[heights.len() - 1] - slope(z) * Self::POSTS);
        }
        Self {
            snow: Plane::preset(0.0, snow),
            heights,
        }
    }
}

impl Terrain for Jump {
    fn surface(&self, _: f64, z: f64) -> SurfacePoint {
        // A quadratic spline, so that the slope has no steps.
        let at = ((z + 60.0) / Self::POSTS).clamp(1.0, self.heights.len() as f64 - 3.0);
        let post = at.round();
        let u = at - post;
        let near = &self.heights[post as usize - 1..post as usize + 2];
        let share = [
            0.5 * (0.5 - u).powi(2),
            0.75 - u * u,
            0.5 * (0.5 + u).powi(2),
        ];
        let change = [u - 0.5, -2.0 * u, u + 0.5];
        let sum = |by: [f64; 3]| near.iter().zip(by).map(|(h, b)| h * b).sum::<f64>();
        SurfacePoint {
            height: sum(share),
            dhdx: 0.0,
            dhdz: sum(change) / Self::POSTS,
        }
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.snow.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.snow.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.snow.bounds()
    }
}

/// How a jump went, with the stick held from the lip on.
struct Flight {
    air: f64,
    /// How far the skis pointed away from the path on landing, degrees.
    astray: f64,
    /// Speed into the slope on landing, m/s.
    hit: f64,
    /// Furthest the skis are off the path in the half second after the touch,
    /// degrees.
    swung: f64,
    /// Seconds upright after first contact, capped at the end of the trial.
    upright: f64,
    fell: bool,
}

/// What a player does who steers over a lip: the stick comes back in the air, and is over
/// again on the snow. One that stays over up there is a spin.
fn steering(steer: f64, air: f64, landed: bool) -> f64 {
    if landed || air < 0.1 { steer } else { 0.0 }
}

/// The stick and trigger first differ past the lip. Ski up to it once for
/// this hill and speed, then give each jump its own copy of the whole sim.
fn run_in(hill: &Jump, speed: f64) -> impl Fn(f64, f64) -> Flight + '_ {
    let spawn = Spawn {
        z: -1.2 * speed,
        ..start(DVec3::Z, speed)
    };
    let setup = Setup {
        ski: SkiPreset::Powder,
        ..Setup::default()
    };
    let mut lip = Sim::new(hill, spawn, setup);
    crate::ski_until(3_000, "the lip", || {
        lip.step(hill, &InputFrame::default());
        assert!(lip.fall().is_none(), "fell on the run-in at {speed} m/s");
        lip.snapshot().com.z > 0.0
    });
    move |steer, grab| jump(hill, lip.clone(), steer, grab)
}

/// Hold the left trigger from the air to a second after the touch.
fn jump(hill: &Jump, mut sim: Sim, steer: f64, grab: f64) -> Flight {
    let (mut air, mut astray, mut landed, mut hit) = (0.0, 0.0, 0.0, 0.0);
    let mut swung = 0.0f64;
    crate::ski_until(15_000, "a landing below the lip", || {
        let falling = sim.snapshot().velocity;
        let left = if air > 0.15 && landed < 1.0 {
            grab
        } else {
            0.0
        };
        let steer = steering(steer, air, landed > 0.0);
        sim.step(hill, &stick(steer, 0.0, left));
        let s = &sim.skier;
        let loaded = s.skis.iter().any(|ski| ski.report.load > 0.0);
        if landed > 0.0 || air > 0.2 && loaded {
            if landed == 0.0 {
                let c = s.com();
                hit = -falling.dot(hill.surface(c.x, c.z).normal());
            }
            landed += TICK;
            if landed < 0.5 {
                swung = swung.max(s.control.sense.skid.abs().to_degrees());
            }
        } else if !loaded {
            air += TICK;
            astray = s.control.sense.skid.abs().to_degrees();
        }
        landed >= 2.5 || sim.fall().is_some()
    });
    Flight {
        air,
        astray,
        hit,
        swung,
        upright: landed,
        fell: sim.fall().is_some(),
    }
}

/// Drops of 2 to 6 m onto a slope are for skiing away from, whatever the stick
/// does, and the same drop onto flat ground is not.
#[test]
fn jumps_onto_a_slope_land_and_onto_the_flat_do_not() {
    for snow in [SnowPreset::ColdPowder, SnowPreset::FirmGroomed] {
        for (drop, landing) in [(2.0, 15.0), (3.0, 20.0), (4.0, 25.0), (5.0, 30.0)] {
            let hill = Jump::new(snow, 15.0, drop, landing);
            let fly = run_in(&hill, 16.0);
            for steer in [0.0, 1.0, -1.0] {
                let f = fly(steer, 0.0);
                println!(
                    "{snow:?} {drop} m onto {landing}, stick {steer}: {:.1} s of air, down at {:.1} m/s",
                    f.air, f.hit
                );
                assert!(
                    !f.fell,
                    "{snow:?}: fell off {drop} m onto {landing} degrees"
                );
            }
        }
        let flat = Jump::new(snow, 15.0, 7.0, 0.0);
        let fly = run_in(&flat, 16.0);
        let f = fly(0.0, 0.0);
        assert!(f.fell, "{snow:?}: skied away from {:.1} m/s", f.hit);
    }
}

/// Nothing pushes on a body whose skis have just left a steep face. A trunk
/// that swings up there looks like it is thrown back.
#[test]
fn the_trunk_keeps_its_lean_off_a_steep_face() {
    let hill = Jump::shaped(SnowPreset::ColdPowder, |z| match z {
        z if z < 0.0 => tan(30.0),
        z if z < 3.0 => 2.0,
        _ => tan(38.0),
    });
    let spawn = Spawn {
        z: -16.8,
        ..start(DVec3::Z, 14.0)
    };
    let mut sim = Sim::new(&hill, spawn, Setup::default());
    let tucked = InputFrame::from_axes(0.0, 0.0, 1.0, 0.0, Buttons::default());
    // How far the trunk leans ahead of the path, degrees.
    let lean = |sim: &Sim| {
        let s = sim.snapshot();
        let up = s.upper.q * DVec3::Y;
        (up.z.atan2(up.y) - (-s.velocity.y).atan2(s.velocity.z)).to_degrees()
    };
    let (mut air, mut left, mut swing) = (0.0, 0.0, 0.0_f64);
    crate::ski_until(6_000, "a landing below the drop", || {
        sim.step(&hill, &tucked);
        assert!(sim.fall().is_none(), "fell after {air:.2} s of air");
        let loaded = sim.skier.skis.iter().any(|ski| ski.report.load > 0.0);
        if sim.snapshot().com.z < 0.0 || loaded && air < 0.3 {
            left = lean(&sim);
        } else if !loaded {
            air += TICK;
            if air < 0.6 {
                swing = swing.max((lean(&sim) - left).abs());
            }
        }
        air > 0.3 && loaded
    });
    assert!(air > 0.8, "only {air:.2} s of air");
    assert!(swing < 5.0, "the trunk swung {swing:.1} degrees");
    for _ in 0..seconds(1.5) {
        sim.step(&hill, &tucked);
        assert!(sim.fall().is_none(), "fell on the landing");
    }
}

/// The player fell in 6 of 6 big landings on 24 December: upright, skis along the path,
/// 35 to 43 m/s, onto slopes of 27 to 47 degrees. The snow stopped the boots at
/// once, the legs ran to their stop and the body tipped over in 0.1 s. A flight that
/// ends like that should hold on hardpack. At the 4 m/s assist limit the
/// skier can sink and fold after touching down in deep powder.
#[test]
fn big_flights_onto_steep_slopes_land() {
    for snow in [SnowPreset::ColdPowder, SnowPreset::Hardpack] {
        for (cliff, landing) in [(7.0, 28.0), (9.0, 28.0), (10.0, 28.0), (10.0, 36.0)] {
            let mut falls = 0;
            let hill = Jump::shaped(snow, |z| match z {
                z if z < 0.0 => tan(12.0),
                z if z < 0.5 * cliff => 2.0,
                _ => tan(landing),
            });
            let fly = run_in(&hill, 22.0);
            for steer in [-1.0, -0.5, 0.0, 0.5, 1.0] {
                let f = fly(steer, 0.0);
                println!(
                    "{snow:?} {cliff} m cliff onto {landing}, stick {steer}: {:.1} s of air, down \
                     at {:.1} m/s{}",
                    f.air,
                    f.hit,
                    if f.fell { ", fell" } else { "" }
                );
                assert!(
                    f.upright > 0.2,
                    "{snow:?}: collapsed on contact off {cliff} m onto {landing}"
                );
                falls += usize::from(f.fell);
            }
            // Ten metres down into deep powder one in five may fold.
            match (snow, cliff) {
                (SnowPreset::ColdPowder, 10.0) => assert!(falls <= 1),
                _ => assert_eq!(falls, 0, "{snow:?}: fell off {cliff} m onto {landing}"),
            }
        }
        // Three metres down onto nearly flat snow, hands off.
        let flat = Jump::new(snow, 15.0, 2.5, 3.0);
        let fly = run_in(&flat, 16.0);
        let f = fly(0.0, 0.0);
        println!("{snow:?} hop onto the flat: down at {:.1} m/s", f.hit);
        assert!(!f.fell, "{snow:?}: tipped over at {:.1} m/s", f.hit);
    }
}

/// A dip that ends at a cliff. The hips follow the changing slope before the
/// shoulders do. Hands off, the skier used to fold almost in half and then
/// spin back upright in the air, even on a straight run.
#[test]
fn the_waist_takes_a_compression_before_a_drop() {
    for over in [1.75, 2.5] {
        let hill = Jump::shaped(SnowPreset::ColdPowder, |z| match z {
            z if z < -over => tan(55.0),
            z if z < 0.0 => tan(12.0 - 43.0 * z / over),
            z if z < 2.0 => tan(12.0 + 26.0 * z),
            z if z < 5.0 => tan(64.0),
            _ => tan(18.0),
        });
        let spawn = Spawn {
            z: -over - 1.5,
            ..start(DVec3::Z, 12.0)
        };
        let setup = Setup {
            ski: SkiPreset::Carver,
            ..Setup::default()
        };
        let mut sim = Sim::new(&hill, spawn, setup);
        let mut bend = 0.0_f64;
        let mut spin = 0.0_f64;
        let mut air = 0;
        for _ in 0..seconds(2.4) {
            sim.step(&hill, &InputFrame::default());
            let s = sim.snapshot();
            assert!(sim.fall().is_none(), "fell at {:.1} m", s.com.z);
            if s.mode == SkierMode::Airborne {
                air += 1;
            }
            if s.com.z < 5.0 {
                let k = &sim.skier;
                bend = bend.max(k.pelvis.pose.up().angle_between(k.upper.pose.up()));
                spin = spin.max(k.upper.spin.length());
            }
        }
        let bend = bend.to_degrees();
        println!("{over} m dip: {bend:.1}° at the waist, chest {spin:.1} rad/s, {air} ms airborne");
        assert!(air > seconds(0.8) && sim.snapshot().com.z > 10.0);
        assert!(bend < 70.0, "waist folded {bend:.1}°");
        assert!(spin < 5.0, "chest spun at {spin:.1} rad/s");
    }
}

/// The foot of a steep face. The player sank onto the hip twice where it flattened at
/// 30 m/s: the bend alone wants four or five times the skier's weight.
#[test]
fn a_face_that_flattens_at_speed_does_not_fold_the_skier() {
    let ride = |snow, (from, to, over, speed): (f64, f64, f64, f64), steer| {
        let hill = Jump::shaped(snow, |z| match z {
            z if z < 0.0 => tan(from),
            z if z < over => tan(from + (to - from) * z / over),
            _ => tan(to),
        });
        let spawn = Spawn {
            z: -0.6 * speed,
            ..start(DVec3::Z, speed)
        };
        let setup = Setup {
            ski: SkiPreset::Powder,
            ..Setup::default()
        };
        let mut sim = Sim::new(&hill, spawn, setup);
        let (mut low, mut along) = (f64::MAX, 0.0f64);
        for _ in 0..seconds(3.0) {
            let past = sim.snapshot().com.z > -5.0;
            let path = sim.skier.velocity().normalize_or_zero();
            sim.step(&hill, &stick(if past { steer } else { 0.0 }, 0.0, 0.0));
            low = low.min(sim.skier.control.sense.offset.z);
            along = along.max(sim.skier.outside.hand.catch.dot(path));
        }
        let fell = sim.fall().is_some();
        let how = format!("{snow:?} {from} to {to} degrees at {speed} m/s, stick {steer}");
        assert!(
            sim.snapshot().com.z > over,
            "{how}: never crossed the transition"
        );
        println!(
            "{how}: hips down to {low:.2} m, hand along the path {along:.1} N{}",
            if fell { ", fell" } else { "" }
        );
        assert!(along < 10.0, "{how}: the hand pushed on with {along:.0} N");
        fell
    };
    let faces = [(38.0, 12.0, 11.0, 32.0), (60.0, 38.0, 9.0, 26.0)];
    for snow in [
        SnowPreset::ColdPowder,
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
    ] {
        for face in faces {
            for steer in [0.0, 0.5, 1.0] {
                // A turn through the steep one in deep powder is counted below.
                if snow == SnowPreset::ColdPowder && face == faces[1] && steer > 0.0 {
                    continue;
                }
                assert!(!ride(snow, face, steer), "{snow:?} {face:?} {steer}: fell");
            }
        }
    }
    // There a quarter of a metre per second once decided who falls, so one run says
    // nothing.
    let (from, to, over, _) = faces[1];
    let falls = (0..18)
        .filter(|i| {
            let speed = 24.0 + 0.5 * f64::from(i / 2);
            let steer = if i % 2 == 0 { 0.5 } else { 1.0 };
            ride(SnowPreset::ColdPowder, (from, to, over, speed), steer)
        })
        .count();
    assert_eq!(falls, 0, "of 18 in the powder");
}

/// The hand has its limits: a cliff that ends on the flat stops anybody.
#[test]
fn the_foot_of_a_cliff_at_speed_is_a_crash() {
    for snow in [
        SnowPreset::ColdPowder,
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
    ] {
        for (from, over) in [(75.0, 3.0), (75.0, 8.0), (60.0, 3.0), (60.0, 8.0)] {
            let hill = Jump::shaped(snow, |z| match z {
                z if z < 0.0 => tan(from),
                z if z < over => tan(from * (1.0 - z / over)),
                _ => 0.0,
            });
            for steer in [0.0, 0.5, 1.0] {
                let spawn = Spawn {
                    z: -4.0,
                    ..start(DVec3::Z, 40.0)
                };
                let mut sim = Sim::new(&hill, spawn, Setup::default());
                for _ in 0..seconds(2.0) {
                    sim.step(&hill, &stick(steer, 0.0, 0.0));
                }
                assert!(
                    sim.fall().is_some(),
                    "{snow:?}: skied away from the foot of {from} degrees over {over} m"
                );
            }
        }
    }
}

/// In the air the left trigger is a grab, and nobody lets go of it at the very
/// moment of the touch. It must not throw the skis into a hard stop there.
#[test]
fn a_grab_held_through_the_landing_costs_no_falls() {
    let mut falls = [0, 0];
    for snow in [
        SnowPreset::ColdPowder,
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
    ] {
        for (drop, landing) in [(4.0, 25.0), (15.0, 28.0), (25.0, 36.0)] {
            let hill = Jump::new(snow, 15.0, drop, landing);
            let fly = run_in(&hill, 20.0);
            for steer in [0.0, 0.7, 1.0] {
                let [free, held] = [0.0, 1.0].map(|grab| fly(steer, grab));
                let how = format!("{snow:?} {drop} m onto {landing}, stick {steer}");
                println!(
                    "{how}: skis {:.0} off the path, with a grab {:.0}",
                    free.swung, held.swung
                );
                falls[0] += i32::from(free.fell);
                falls[1] += i32::from(held.fell);
                assert!(
                    held.swung < free.swung + 12.0,
                    "{how}: skis {:.0} degrees across the landing",
                    held.swung
                );
            }
        }
    }
    println!("{} falls of 27, with a grab {}", falls[0], falls[1]);
    assert!(falls[1] <= falls[0], "falls without and with: {falls:?}");
}

/// The player let go of a hard stop on Boilerplate and went the other way. The skis
/// whipped back along the path at 300 degrees a second under a body that still
/// leaned 43 degrees, left it half a metre behind and the hip sank onto the snow.
#[test]
fn letting_go_of_a_hard_stop_stands_the_skier_up() {
    for snow in [
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
        SnowPreset::Ice,
    ] {
        let hill = Plane::preset(22.0, snow);
        for (speed, held) in [(17.0, 0.4), (17.0, 0.6), (22.0, 0.5), (22.0, 0.8)] {
            let mut stopped = Sim::new(&hill, start(DVec3::Z, speed), Setup::default());
            for i in 0..seconds(0.6 + held) {
                let brake = if i < seconds(0.6) { 0.0 } else { 1.0 };
                stopped.step(&hill, &stick(-1.0, 0.0, brake));
            }
            for after in [0.0, 1.0, -1.0] {
                let mut sim = stopped.clone();
                let (mut low, mut most) = (f64::MAX, 0.0f64);
                for i in 0..seconds(1.5) {
                    let steer = if i < seconds(0.1) { 0.0 } else { after };
                    sim.step(&hill, &stick(steer, 0.0, 0.0));
                    let f = sim.skier.control.sense;
                    low = low.min(f.offset.z);
                    most = most.max(f.lean * after);
                }
                let f = sim.skier.control.sense;
                let how = format!("{snow:?} from {speed} m/s, held {held} s, then stick {after}");
                assert!(
                    after == 0.0 || most.to_degrees() > 10.0,
                    "{how}: leaned only {:.1} degrees into the next turn",
                    most.to_degrees()
                );
                println!(
                    "{how}: hips down to {low:.2} m, skis {:.0} off the path, leans {:.0}",
                    f.skid.to_degrees(),
                    most.to_degrees()
                );
                assert!(sim.fall().is_none(), "{how}: fell");
            }
        }
    }
}

/// A new steering press just off the lip used to commit the skier to a
/// partial spin. Check the actual trick state even if the skier stays up.
#[test]
fn steering_taps_at_takeoff_leave_room_for_a_deliberate_spin() {
    let hill = Jump::new(SnowPreset::FirmGroomed, 0.0, 3.0, 30.0);
    let flight = |side: f64, from: usize, until: usize| {
        let spawn = Spawn {
            z: -19.2,
            ..start(DVec3::Z, 16.0)
        };
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        let mut air = 0;
        let mut spun = false;
        for _ in 0..4500 {
            let steer = if (from..until).contains(&air) {
                side
            } else {
                0.
            };
            sim.step(&hill, &stick(steer, 0., 0.));
            spun |= sim.snapshot().trick.on;
            if sim.skier.skis.iter().all(|ski| ski.report.load <= 20.) {
                air += 1;
            } else if air > 300 {
                break;
            } else {
                air = 0;
            }
        }
        assert!(air > 800, "only {air} ms of air");
        spun
    };
    for side in [-1., 1.] {
        assert!(!flight(side, 50, 170), "120 ms tap started a spin");
        assert!(flight(side, 220, 600), "midair spin ignored");
    }
}

/// Nothing turns the path in the air. Skis that turned with the stick would land
/// across it and throw the skier over them.
#[test]
fn a_held_stick_does_not_turn_the_skis_across_a_jump() {
    let hill = Jump::new(SnowPreset::FirmGroomed, 0.0, 3.0, 30.0);
    let fly = run_in(&hill, 16.0);
    for steer in [-1.0, 1.0] {
        let f = fly(steer, 0.0);
        assert!(f.air > 1.0, "only {:.2} s of air", f.air);
        assert!(f.astray < 8.0, "skis {:.0} degrees off the path", f.astray);
    }
}

/// How far a leg points out to its own side and to the front, seen from the
/// hips, degrees. Straight down is 0.
fn leg_swing(s: &Skier, i: usize) -> [f64; 2] {
    let down = (s.ankle(i) - s.hip(i)).normalize();
    let d = s.pelvis.pose.q.conjugate() * down;
    let out = if i == 0 { d.x } else { -d.x };
    [out.asin(), d.z.atan2(-d.y)].map(f64::to_degrees)
}

/// A ski clipped a rock at takeoff. In the air its leg swung up past the head and
/// stayed there until the skier landed on the other one (another tester,
/// run-02ef2 at 152.6 s).
#[test]
fn a_ski_knocked_aside_in_the_air_comes_back() {
    let hill = Jump::cliffs();
    let spawn = Spawn {
        z: -25.0,
        ..start(DVec3::Z, 30.0)
    };
    let mut sim = Sim::new(&hill, spawn, Setup::default());
    let mut air = 0.0;
    crate::ski_until(3_000, "takeoff over the cliffs", || {
        sim.step(&hill, &InputFrame::default());
        let touching = sim.skier.skis.iter().any(|ski| ski.report.load > 0.0);
        air = if touching { 0.0 } else { air + TICK };
        air >= 0.1
    });
    let mut bad = Vec::new();
    for foot in 0..2 {
        for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
            for spin in [-25.0, -12.0, 12.0, 25.0] {
                for kick in [DVec3::ZERO, DVec3::X * 6.0, DVec3::X * -6.0, DVec3::Y * 6.0] {
                    let mut sim = sim.clone();
                    let foot_body = &mut sim.skier.feet[foot];
                    foot_body.spin += foot_body.pose.q * (axis * spin);
                    foot_body.velocity += kick;
                    let (mut far, mut last) = ([0.0f64; 2], [0.0; 2]);
                    for _ in 0..seconds(0.8) {
                        sim.step(&hill, &InputFrame::default());
                        last = leg_swing(&sim.skier, foot);
                        for (far, last) in far.iter_mut().zip(last) {
                            *far = far.max(last.abs());
                        }
                    }
                    assert_eq!(sim.snapshot().mode, SkierMode::Airborne);
                    if far[0] > 65.0
                        || far[1] > 125.0
                        || last[0].abs() > 30.0
                        || last[1].abs() > 80.0
                    {
                        bad.push(format!(
                            "foot {foot} spun {:.0} and kicked {kick}: out {:.0}, front {:.0}, after 0.8 s {:.0} and {:.0}",
                            axis * spin, far[0], far[1], last[0], last[1]
                        ));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of 96\n{}", bad.len(), bad.join("\n"));
}

/// The player flew for 4.6 s over cliff bands and the skier flailed: the body squared
/// up to whatever slope went by below, and the skis followed the stick. A long
/// flight has to look calm, and end with the skis along the path.
#[test]
fn a_long_flight_over_cliffs_is_calm() {
    let hill = Jump::cliffs();
    let holds: [fn(f64) -> f64; 4] = [
        |_| 1.0,
        |_| -1.0,
        |t| if t < 1.2 { 1.0 } else { -1.0 },
        |t| {
            if ((t / 0.4) as usize).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            }
        },
    ];
    for (which, hold) in holds.iter().enumerate() {
        let spawn = Spawn {
            z: -25.0,
            ..start(DVec3::Z, 30.0)
        };
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        let (mut air, mut tilt, mut quick) = (0.0, 0.0f64, 0.0f64);
        let mut spine = Vec::new();
        let (mut astray, mut held) = (0.0, 0.0);
        let mut landed = false;
        for _ in 0..seconds(8.0) {
            // Short of what starts a spin.
            let steer = if held > 0.0 { 0.55 * hold(held) } else { 0.0 };
            if sim.snapshot().com.z > -8.0 {
                held += TICK;
            }
            sim.step(&hill, &stick(steer, 0.0, 0.0));
            let s = &sim.skier;
            let touching = s.skis.iter().any(|ski| ski.report.load > 0.0);
            // A drop of 100 m ends in a crash, so only the flight has to be clean.
            landed = touching && air > 1.0;
            assert!(
                landed || sim.fall().is_none(),
                "fell at {:?}",
                sim.snapshot().com
            );
            if landed {
                break;
            }
            air = if touching { 0.0 } else { air + TICK };
            if touching {
                spine.clear();
                continue;
            }
            let up = s.upper.pose.up();
            if spine.len() >= 100 {
                let turned = up.angle_between(spine[spine.len() - 100]).to_degrees();
                quick = quick.max(turned);
            }
            spine.push(up);
            let left = s.control.flight.left;
            if air > 1.0 && left > 0.7 {
                tilt = tilt.max(up.y.acos().to_degrees());
            }
            let (path, skis) = (
                s.velocity(),
                s.feet[0].pose.forward() + s.feet[1].pose.forward(),
            );
            astray = path
                .with_y(0.0)
                .angle_between(skis.with_y(0.0))
                .to_degrees();
        }
        println!(
            "stick {which}: {air:.1} s of air, chest {tilt:.0} degrees off vertical and {quick:.0} \
             in 0.1 s, skis {astray:.0} off the path at the end"
        );
        assert!(landed, "stick {which}: never touched down");
        assert!(air > 2.5, "only {air:.1} s of air");
        assert!(tilt < 25.0, "chest {tilt:.0} degrees off vertical");
        assert!(quick < 15.0, "chest turned {quick:.0} degrees in 0.1 s");
        // Over to the other side in the middle of the air is a small correction that stays.
        let most = if which > 1 { 24.0 } else { 15.0 };
        assert!(astray < most, "came down {astray:.0} degrees off the path");
    }
}

/// Dips in a row across a slope, as an old traverse or a wind-worked face has.
struct Dips {
    hill: Plane,
    deep: f64,
    long: f64,
}

const FIRST_DIP: f64 = 25.0;

impl Terrain for Dips {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut p = self.hill.surface(x, z);
        let (k, u) = (std::f64::consts::TAU / self.long, x.abs() - FIRST_DIP);
        if u > 0.0 {
            p.height -= self.deep * 0.5 * (1.0 - (k * u).cos());
            p.dhdx -= self.deep * 0.5 * k * (k * u).sin() * x.signum();
        }
        p
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.hill.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.hill.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.hill.bounds()
    }
}

/// A dip presses the skier down. A body that sinks on bent legs leans further
/// without moving over, and the skier used to lower themselves to match that
/// lean, which sank them more, until the hip was on the snow.
#[test]
fn a_dip_at_speed_does_not_swallow_the_skier() {
    let mut fell = Vec::new();
    for (slope, deep, long, steer) in [
        (30.0, 1.0, 20.0, 0.0),
        (30.0, 1.0, 20.0, 0.2),
        (36.0, 1.0, 20.0, 0.0),
        (36.0, 1.5, 30.0, 0.2),
    ] {
        let hill = Dips {
            hill: Plane::preset(slope, SnowPreset::FirmGroomed),
            deep,
            long,
        };
        let mut sim = Sim::new(&hill, start(aim(1.35), 22.0), Setup::default());
        let mut low = f64::MAX;
        for _ in 0..seconds(5.0) {
            sim.step(&hill, &stick(steer, 0.0, 0.0));
            low = low.min(sim.skier.control.sense.offset.z);
        }
        assert!(
            sim.snapshot().com.x.abs() > FIRST_DIP + long,
            "never crossed a full dip at {slope} degrees"
        );
        println!("{slope} degrees, dips of {deep} m: body down to {low:.2} m over the feet");
        if sim.fall().is_some() {
            fell.push((slope, deep, steer));
        }
    }
    assert!(fell.is_empty(), "fell in {fell:?}");
}

/// Over a roll the skis go light and only the tails touch. They must not tip
/// over their tails and spear the snow, which is how two of the player's runs ended.
#[test]
fn ski_tips_stay_up_over_a_roll() {
    for (speed, over) in [(14.0, 8.0), (18.0, 12.0), (18.0, 20.0), (23.0, 20.0)] {
        for ski in SkiPreset::ALL {
            let hill = Roll {
                snow: Plane::preset(18.0, SnowPreset::ColdPowder),
                grade: [18.0f64, 34.0].map(|a| a.to_radians().tan()),
                over,
            };
            let setup = Setup {
                ski,
                ..Setup::default()
            };
            let mut sim = Sim::new(&hill, start(DVec3::Z, speed), setup);
            let mut nose = 0.0f64;
            crate::ski_until(20_000, "the skier to clear the roll", || {
                sim.step(&hill, &InputFrame::default());
                let s = sim.snapshot();
                assert!(sim.fall().is_none(), "{ski:?} fell at {:.0} m", s.com.z);
                let n = hill.surface(s.com.x, s.com.z).normal();
                for boot in &s.boots {
                    nose = nose.min(boot.forward().dot(n).asin().to_degrees());
                }
                s.com.z >= 40.0 + over + 40.0
            });
            println!("{ski:?} at {speed} m/s over {over} m: tips {nose:.0} deg below the slope");
            assert!(nose > -20.0, "{ski:?} dived {nose:.0} deg");
        }
    }
}

/// What slowed a skier, m/s²: the snow and the hidden hand.
fn slowed_by(sim: &Sim) -> [f64; 2] {
    let k = &sim.skier;
    let path = sim.snapshot().velocity.normalize_or_zero();
    let snow = k.skis[0].report.force + k.skis[1].report.force;
    [snow.dot(path) / -k.mass(), -k.outside.hand.guide.dot(path)]
}

/// The left trigger on its own is a wedge the player can see, and the snow under
/// it does all of the slowing.
#[test]
fn the_left_trigger_alone_is_a_wedge() {
    for (snow, slope) in [
        (SnowPreset::FirmGroomed, 15.0),
        (SnowPreset::ColdPowder, 20.0),
    ] {
        let hill = Plane::preset(slope, snow);
        let run = |flex: f64| {
            let mut sim = stand(&hill, DVec3::Z, 12.0, Setup::default());
            let (mut toes, mut hand) = (0.0f64, 0.0f64);
            for i in 0..seconds(5.0) {
                sim.step(&hill, &stick(0.0, 0.0, flex));
                assert!(sim.fall().is_none(), "{snow:?}: fell");
                hand = hand.max(slowed_by(&sim)[1]);
                let s = sim.snapshot();
                assert!(s.com.x.abs() < 1.0, "{snow:?}: left its line");
                if i > seconds(1.0) {
                    let [left, right] = [0, 1].map(|i| s.boots[i].forward());
                    toes = toes.max(left.angle_between(right).to_degrees());
                }
            }
            (sim.snapshot().velocity.length(), toes, hand)
        };
        let (free, _, _) = run(0.0);
        let (slow, toes, hand) = run(1.0);
        println!("{snow:?}: {free:.1} m/s gliding, {slow:.1} in a wedge of {toes:.0} deg");
        assert!(toes > 25.0, "{snow:?}: skis only {toes:.0} deg apart");
        assert!(
            slow < free - 3.0,
            "{snow:?}: {slow:.1} against {free:.1} m/s"
        );
        assert!(hand < 0.1, "{snow:?}: the hand brakes {hand:.1} m/s²");
    }
}

/// A hard stop in deep snow swings the skis across, and the hidden hand helps
/// only while they are.
#[test]
fn a_stop_in_deep_snow_shows() {
    let hill = Plane::preset(22.0, SnowPreset::ColdPowder);
    for side in [1.0, -1.0] {
        let mut sim = stand(&hill, DVec3::Z, 14.0, Setup::default());
        let (mut most, mut sum, mut stopped) = (0.0f64, [0.0; 2], None);
        for i in 0..seconds(6.0) {
            let on = if i < seconds(1.0) { 0.0 } else { 1.0 };
            sim.step(&hill, &stick(side * on, 0.0, on));
            assert!(sim.fall().is_none(), "fell after {i} ticks");
            let speed = sim.snapshot().velocity.length();
            let skid = sim.skier.control.sense.skid.abs();
            let [snow, hand] = slowed_by(&sim);
            assert!(
                hand < 1.0 || skid > 0.05 || speed < 3.0,
                "{hand:.1} m/s² on straight skis at {speed:.1} m/s"
            );
            if speed > 3.0 && on > 0.0 {
                most = most.max(skid.to_degrees());
                sum = [sum[0] + snow, sum[1] + hand];
            }
            if speed < 1.0 {
                stopped = Some(i as f64 * TICK - 1.0);
                break;
            }
        }
        let share = sum[1] / (sum[0] + sum[1]);
        println!("stopped after {stopped:?} s, skis {most:.0} deg across, hand {share:.2}");
        assert!(stopped.is_some_and(|t| t < 4.0), "took {stopped:?} s");
        assert!(most > 25.0, "skis only {most:.0} deg across");
        assert!(share < 0.45, "the hand does {share:.2} of it");
    }
}

/// The drawn skier drags the pole that the snapshot says is pulled on.
#[test]
fn a_hard_stop_reports_the_pole_it_drags() {
    let hill = Plane::preset(15.0, SnowPreset::FirmGroomed);
    let most = |side: f64, buttons| {
        let mut sim = stand(&hill, DVec3::Z, 14.0, Setup::default());
        let (mut gliding, mut stopping) = (0.0f64, 0.0f64);
        for i in 0..seconds(3.0) {
            let on = if i < seconds(1.0) { 0.0 } else { 1.0 };
            sim.step(
                &hill,
                &InputFrame {
                    buttons,
                    ..stick(side * on, 0., on)
                },
            );
            let pull = sim.snapshot().control.pole;
            let most = if on > 0.0 {
                &mut stopping
            } else {
                &mut gliding
            };
            if pull.abs() > most.abs() {
                *most = pull;
            }
        }
        assert!(gliding.abs() < 1.0, "{gliding:.0} N while gliding");
        stopping
    };
    let (right, left) = (
        most(1.0, Buttons::default()),
        most(-1.0, Buttons::default()),
    );
    for side in [-1., 1.] {
        assert_eq!(most(side, Buttons::NO_POLES), 0.);
    }
    println!("{right:.0} N turning right, {left:.0} N turning left");
    assert!(right.abs() > 25.0 && left.abs() > 25.0 && right * left < 0.0);
}

/// Runs that brake at walking pace with the left trigger and the given stick.
/// Returns how far the skis ever splayed on the snow, degrees, and the most often one run
/// started a wedge.
fn slow_stops(snow: SnowPreset, stick_at: fn(f64) -> f64) -> (f64, usize) {
    let cases = [8.0, 18.0]
        .into_iter()
        .flat_map(|slope| [0.8, 2.0].map(|speed| (slope, speed)))
        .flat_map(|(slope, speed)| [0.0, 45.0, 85.0f64].map(|aim| (slope, speed, aim)));
    let runs: Vec<_> = cases
        .map(|(slope, speed, aim)| {
            std::thread::spawn(move || {
                let hill = Plane::preset(slope, snow);
                let heading = aim.to_radians();
                let heading = DVec3::new(heading.sin(), 0.0, heading.cos());
                let mut sim = stand(&hill, heading, speed, Setup::default());
                let (mut splay, mut wedges, mut wedged) = (0.0f64, 0, false);
                let mut touched = false;
                for i in 0..seconds(3.0) {
                    let t = i as f64 * TICK;
                    let left = if t > 0.2 { 1.0 } else { 0.0 };
                    sim.step(&hill, &stick(stick_at(t), 0.0, left));
                    if sim.fall().is_some() {
                        break;
                    }
                    let [a, b] = sim.skier.feet.each_ref().map(|f| f.pose.forward());
                    // Both skis leave the snow as a fall begins, and then
                    // nothing here holds them.
                    if sim.skier.skis.iter().any(|ski| ski.report.contact) {
                        touched = true;
                        splay = splay.max(a.angle_between(b).to_degrees());
                    }
                    let wedge = sim.skier.control.wedge();
                    wedges += usize::from(!wedged && wedge > 0.6);
                    wedged = wedge > if wedged { 0.3 } else { 0.6 };
                }
                assert!(
                    touched,
                    "no contact at {speed} m/s, {slope} degrees, heading {aim}"
                );
                (splay, wedges)
            })
        })
        .collect();
    runs.into_iter()
        .map(|run| run.join().unwrap())
        .fold((0.0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
}

/// Edged skis turn about a tip or tail at walking pace, where no glide pulls
/// them straight. They used to end up pointing opposite ways.
#[test]
fn a_slow_side_stop_keeps_the_skis_together() {
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Ice] {
        let (splay, _) = slow_stops(snow, |_| 1.0);
        println!("{snow:?}: skis at most {splay:.0} degrees apart");
        assert!(splay < 30.0, "{snow:?}: skis {splay:.0} degrees apart");
    }
}

/// "inside ski is lifting a lot on turns" (Playtest, 2026-12-26). It lay on the snow, but
/// in hard turns on wide skis it pointed up to 13 degrees across the outer one.
#[test]
fn skis_stay_parallel_in_fast_turns() {
    let hill = Swells(Plane::preset(28.0, SnowPreset::Crust));
    let slope = 28.0f64.to_radians();
    let up = DVec3::new(0.0, slope.cos(), slope.sin());
    let mut most = 0.0f64;
    for seed in 0..4 {
        let setup = Setup {
            ski: SkiPreset::Float,
            ..Setup::default()
        };
        let mut sim = Sim::new(&hill, start(DVec3::Z, 28.0), setup);
        let links = Plan::Links {
            stick: 1.0,
            across: 0.8,
        };
        let mut pilot = Pilot::new(links, seed);
        let (mut left, mut right) = (false, false);
        for _ in 0..seconds(8.0) {
            let input = pilot.drive(&sim, &hill);
            sim.step(&hill, &input);
            assert!(sim.fall().is_none(), "run {seed} fell");
            if sim.skier.skis.iter().all(|ski| ski.report.contact) {
                let across = sim.snapshot().velocity.x;
                left |= across > 1.0;
                right |= across < -1.0;
                let [a, b] = (sim.skier.feet.each_ref())
                    .map(|f| f.pose.forward().reject_from_normalized(up));
                most = most.max(a.angle_between(b).to_degrees());
            }
        }
        assert!(
            left && right,
            "run {seed}: never turned both ways on the snow"
        );
    }
    println!("skis at most {most:.1} degrees apart");
    assert!(most < 5.0, "skis {most:.1} degrees apart");
}

/// Snow that gives way before it pushes back must not set the legs swinging. On an even
/// slope there is nothing for them to give over.
#[test]
fn a_turn_in_powder_keeps_the_weight_on_the_outside_leg() {
    let hill = Plane::preset(24.0, SnowPreset::SettledPowder);
    for speed in [10.0, 20.0] {
        let mut sim = stand(&hill, DVec3::Z, speed, Setup::default());
        for _ in 0..seconds(0.3) {
            sim.step(&hill, &InputFrame::default());
        }
        let turn = InputFrame::from_axes(1.0, 0.0, 1.0, 0.0, Buttons::default());
        let mut seen = Vec::new();
        let mut extra_load = 0.0;
        for i in 0..seconds(4.5) {
            sim.step(&hill, &turn);
            assert!(sim.fall().is_none(), "fell at {speed} m/s");
            if i > seconds(1.5) {
                extra_load += sim.skier.skis[0].report.load - sim.skier.skis[1].report.load;
                seen.push([
                    sim.skier.skis[0].report.load,
                    100.0 * sim.skier.legs[0].length,
                ]);
            }
        }
        // Tiny differences between the skis on a straight glide don't count.
        let extra = extra_load / seen.len() as f64;
        assert!(
            extra > 1.0,
            "outside ski carried {extra:.1} N more at {speed} m/s"
        );
        // How far it strays from its mean, N and cm.
        let stray = [0, 1].map(|k| {
            let mean = seen.iter().map(|s| s[k]).sum::<f64>() / seen.len() as f64;
            let square = seen.iter().map(|s| (s[k] - mean).powi(2)).sum::<f64>();
            (square / seen.len() as f64).sqrt()
        });
        assert!(stray[0] < 80.0, "{:.0} N at {speed} m/s", stray[0]);
        assert!(stray[1] < 0.8, "{:.2} cm at {speed} m/s", stray[1]);
    }
}

/// A thumb resting on the stick must not trade the wedge for a side stop.
#[test]
fn an_unsteady_thumb_keeps_the_wedge() {
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Crust] {
        let (_, wedges) = slow_stops(snow, |t| 0.25 + 0.2 * (t * 7.0).sin());
        assert_eq!(wedges, 1, "{snow:?}: wedges started in one run");
    }
}

/// Skis off a ledge at 11 m/s, `drop` metres above the slope below. Returns whether
/// the skier fell and how low the hips came over the snow, m.
fn straight_drop(snow: SnowPreset, drop: f64, landing: f64, steer: f64) -> (bool, f64) {
    let [fell, low, _] = ledge(snow, 11.0, drop, landing, steer);
    (fell > 0.0, low)
}

/// The same at any speed: whether they fell (1 or 0), how low the hips came, m, and the
/// speed they had left 1.5 s later, or when they fell, over that at the touch.
fn ledge(snow: SnowPreset, speed: f64, drop: f64, landing: f64, steer: f64) -> [f64; 3] {
    let hill = Jump::shaped(snow, |z| match z {
        z if z < 0.0 => tan(8.0),
        z if z < drop / 2.5 => 2.5,
        _ => tan(landing),
    });
    let spawn = Spawn {
        z: -8.0,
        ..start(DVec3::Z, speed)
    };
    let setup = Setup {
        ski: SkiPreset::Powder,
        ..Setup::default()
    };
    let mut sim = Sim::new(&hill, spawn, setup);
    let (mut air, mut landed, mut low, mut touch) = (0.0, 0.0, f64::MAX, 1.0);
    crate::ski_until(15_000, "a landing below the ledge", || {
        let past = sim.snapshot().com.z > 0.0;
        let steer = steering(steer, air, landed > 0.0);
        sim.step(&hill, &stick(if past { steer } else { 0.0 }, 0.0, 0.0));
        let loaded = sim.skier.skis.iter().any(|k| k.report.load > 0.0);
        if landed > 0.0 || air > 0.3 && loaded {
            landed += TICK;
            low = low.min(sim.skier.control.sense.offset.z);
        } else if past && !loaded {
            air += TICK;
            touch = sim.snapshot().velocity.length();
        }
        assert!(air < 12.0, "never came down");
        landed >= 1.5 || sim.fall().is_some()
    });
    let kept = sim.snapshot().velocity.length() / touch;
    [f64::from(u8::from(sim.fall().is_some())), low, kept]
}

/// What came of a spin off a lip onto a steep slope, with the stick over from just before
/// the lip for `held` seconds.
struct Spun {
    fell: bool,
    /// Turned to the right, degrees.
    turned: f64,
    /// How far the hips came down behind the boots, along the slope, m.
    behind: f64,
    /// Where they came down across the hill, m.
    aside: f64,
}

fn spin_off_a_lip(setup: Setup, landing: f64, held: f64) -> Spun {
    let hill = Jump::new(SnowPreset::ColdPowder, -5.0, 6.0, landing);
    let spawn = Spawn {
        z: -20.0,
        ..start(DVec3::Z, 16.0)
    };
    let mut sim = Sim::new(&hill, spawn, setup);
    let (mut air, mut landed) = (0.0, 0.0);
    let mut spun = Spun {
        fell: false,
        turned: 0.0,
        behind: 0.0,
        aside: 0.0,
    };
    crate::ski_until(10_000, "a landing after the spin", || {
        let past = sim.snapshot().com.z > -1.5;
        let on = if past && air < held { 1.0 } else { 0.0 };
        sim.step(&hill, &stick(on, 0.0, 0.0));
        let s = sim.snapshot();
        let loaded = sim.skier.skis.iter().any(|ski| ski.report.load > 0.0);
        if landed > 0.0 || air > 0.3 && loaded {
            landed += TICK;
        } else if past && !loaded {
            air += TICK;
            if air > 0.1 {
                let n = hill.surface(s.com.x, s.com.z).normal();
                let down = s.velocity.reject_from(n).normalize();
                let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
                spun.turned = s.trick.turned[0].to_degrees();
                spun.behind = (feet - s.pelvis.p).dot(down);
                spun.aside = s.com.x;
            }
        }
        assert!(air < 6.0, "never came down");
        landed >= 1.5 || sim.fall().is_some()
    });
    spun.fell = sim.fall().is_some();
    spun
}

/// On the keyboard the key that is `go` on the snow throws a frontflip in the air. In 11
/// logged flights the player had it down again 0.25 to 0.5 s before the snow and fell in 10.
#[test]
fn a_push_just_before_the_snow_is_no_flip() {
    let hill = Jump::new(SnowPreset::FirmGroomed, -5.0, 4.0, 30.0);
    let spawn = Spawn {
        z: -20.0,
        ..start(DVec3::Z, 16.0)
    };
    for before in [0.2, 0.35, 0.5, 0.7] {
        for way in [1.0, -1.0] {
            let mut sim = Sim::new(&hill, spawn, Setup::default());
            let (mut air, mut landed) = (0.0, 0.0);
            crate::ski_until(10_000, "a landing after the push", || {
                let left = sim.skier.control.flight.left;
                let push = air > 0.3 && landed == 0.0 && left < before;
                let ahead = if push { way } else { 0.0 };
                let input = InputFrame::from_axes(0.0, ahead, 0.0, 0.0, Buttons::default());
                sim.step(&hill, &input);
                assert!(
                    sim.fall().is_none(),
                    "pushed {way} at {before} s: fell {landed:.2} s after the touch"
                );
                let s = sim.snapshot();
                // It trims a little, and that is all.
                let over = s.trick.turned[1];
                assert!(
                    over.abs() < 1.0,
                    "pushed {way} at {before} s: {over:.1} rad over"
                );
                let loaded = sim.skier.skis.iter().any(|ski| ski.report.load > 0.0);
                if landed > 0.0 || air > 0.3 && loaded {
                    landed += TICK;
                } else if s.com.z > 0.0 && !loaded {
                    air += TICK;
                }
                assert!(air < 6.0, "never came down");
                landed >= 1.0
            });
        }
    }
}

/// Off a lip onto a steep slope a skier in a spin tips to it as one who only flies does.
/// They used to come down with the hips far behind the boots, where legs push nothing.
#[test]
fn a_spin_comes_down_square_to_a_steep_slope() {
    for held in [0.4, 0.8, 1.0, 1.7] {
        let Spun {
            fell,
            turned,
            behind,
            ..
        } = spin_off_a_lip(Setup::default(), 48.0, held);
        println!("held {held} s: turned {turned:.0}, hips {behind:.2} m behind the boots");
        assert!(turned > 150.0, "held {held} s: only {turned:.0} degrees");
        assert!(behind < 0.4, "held {held} s: hips {behind:.2} m behind");
        // The other two are let go of between a half and a full turn.
        let round = held < 0.5 || held > 1.5;
        assert!(
            !fell || !round,
            "held {held} s: fell after {turned:.0} degrees"
        );
    }
}

/// The storm day blows from every side here. It is felt in the air, and still leaves a
/// spin that works by itself alone.
#[test]
fn a_storm_moves_a_spin_but_does_not_throw_it() {
    let mut presets = firn_sim::weather::presets().into_iter();
    let storm = presets.find(|w| w.name == "Storm day").expect("a storm");
    let storm = Setup::in_weather(SkiPreset::default(), &storm);
    let speed = storm.wind.length();
    assert!(
        speed > 8.0 && storm.gusts > 0.4,
        "{speed:.1} m/s is no storm"
    );
    // Let go in time for one round.
    let held = 1.4;
    let calm = spin_off_a_lip(Setup::default(), 35.0, held);
    assert!(!calm.fell, "fell without any wind");
    let mut felt = 0.0f64;
    for way in [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z] {
        for seed in 0..3 {
            let setup = Setup {
                wind: way * speed,
                seed,
                ..storm
            };
            let Spun {
                fell,
                turned,
                aside,
                ..
            } = spin_off_a_lip(setup, 35.0, held);
            let moved = aside - calm.aside;
            println!(
                "wind {way}, seed {seed}: turned {turned:.0}, {moved:+.2} m aside, fell: {fell}"
            );
            felt = felt.max(moved.abs());
            assert!(!fell, "wind {way}, seed {seed}: thrown by the wind");
        }
    }
    assert!(felt > 0.1, "a storm moves them {felt:.2} m");
}

/// Drops of 2 to 20 m onto flat to steep, on firm snow and in powder. A higher drop onto
/// the same slope never goes better. What decides is how hard they hit the slope: 5 m onto
/// firm flat ground is too much, deep snow takes some of that, and 10 m needs a slope.
#[test]
fn a_harder_landing_never_goes_better() {
    const DROPS: [f64; 7] = [2.0, 4.0, 5.0, 7.0, 10.0, 13.0, 20.0];
    for speed in [6.0, 11.0] {
        for landing in [0.0, 15.0, 30.0, 45.0] {
            let [firm, deep] = [SnowPreset::Hardpack, SnowPreset::ColdPowder].map(|snow| {
                let row = DROPS.map(|drop| ledge(snow, speed, drop, landing, 0.0));
                let text: String = row
                    .iter()
                    .map(|&[fell, low, kept]| match fell > 0.0 {
                        true => "    fell    ".into(),
                        false => format!(" {low:.2}m {:3.0}% ", 100.0 * kept),
                    })
                    .collect();
                println!("{speed:2.0} m/s onto {landing:2.0}: {text} {snow:?}");
                let stood = row.iter().take_while(|r| r[0] == 0.0).count();
                let later = row[stood..].iter().all(|r| r[0] > 0.0);
                assert!(
                    later,
                    "{snow:?}, {speed} m/s onto {landing}: a higher drop stands"
                );
                stood
            });
            if landing == 0.0 {
                let first = [DROPS[firm], DROPS[deep]];
                assert!(
                    first[0] == 5.0 && first[1] >= 7.0,
                    "first falls at {first:?} m"
                );
            } else if landing >= 30.0 {
                assert!(firm >= 5 && deep >= 5, "10 m onto {landing} is too much");
            }
        }
    }
}

/// Playtest, 2026-12-24: "seems like there's too much assist on landing (couldn't bail
/// just from a straight drop but felt like I should have)". They had come down 100 m
/// onto 43 degrees, 17 m/s straight into the snow, and stood there.
#[test]
fn a_long_straight_drop_is_a_bail() {
    for snow in [SnowPreset::ColdPowder, SnowPreset::Hardpack] {
        for (drop, landing) in [(7.0, 5.0), (20.0, 22.0), (26.0, 32.0), (34.0, 42.0)] {
            for steer in [0.0, 1.0] {
                let (fell, _) = straight_drop(snow, drop, landing, steer);
                assert!(fell, "{snow:?}: stood after {drop} m onto {landing}");
            }
        }
        for (drop, landing) in [(3.0, 5.0), (9.0, 22.0), (12.0, 32.0), (12.0, 42.0)] {
            for steer in [0.0, 1.0] {
                let (fell, low) = straight_drop(snow, drop, landing, steer);
                println!("{snow:?} {drop} m onto {landing}, stick {steer}: hips to {low:.2} m");
                assert!(!fell, "{snow:?}: fell after {drop} m onto {landing}");
            }
        }
    }
}

/// The same help also hid the landings that hold: hips that stay up look as if
/// nothing had happened.
#[test]
fn a_hard_landing_folds_the_legs() {
    let snow = SnowPreset::ColdPowder;
    let [small, big] = [3.0, 12.0].map(|drop| straight_drop(snow, drop, 22.0, 0.0).1);
    println!("hips down to {small:.2} m after 3 m, {big:.2} m after 9 m");
    assert!(
        big < small - 0.1,
        "{big:.2} m after 9 m, {small:.2} after 3 m"
    );
}

/// A crust lip kicks the outside ski up and out while the inside ski
/// still tracks the slope. Allow the rebound, but arrest the split.
#[test]
fn one_ski_rebounding_in_a_fast_turn_stays_with_its_partner() {
    let hill = Plane::preset(38., SnowPreset::Crust);
    for (outside, turn) in [(0, 1.), (1, -1.)] {
        let setup = Setup {
            ski: SkiPreset::Powder,
            ..Setup::default()
        };
        let mut sim = stand(&hill, DVec3::Z, 35., setup);
        let steer = stick(turn, 0., 0.);
        for i in 0..600 {
            let input = if i < 200 {
                InputFrame::default()
            } else {
                steer
            };
            sim.step(&hill, &input);
        }
        // Change edges over the bigger lip. The boots can stay close
        // even as the free tip dives and its tail swings up.
        for (kick, next) in [(5., steer), (6., stick(-turn, 0., 0.))] {
            let mut sim = sim.clone();
            let f = sim.skier.control.sense;
            sim.skier.feet[outside].velocity += f.normal * kick - f.right * (turn * 2.);
            let (mut height, mut gap, mut angle) = (0_f64, 0_f64, 0_f64);
            for _ in 0..500 {
                sim.step(&hill, &next);
                assert!(sim.fall().is_none());
                let s = &sim.skier;
                let apart = s.ankle(outside) - s.ankle(1 - outside);
                if !s.skis[outside].report.contact && s.skis[1 - outside].report.contact {
                    height = height.max(apart.dot(s.control.sense.normal));
                }
                gap = gap.max(apart.length());
                let [a, b] = s.feet.each_ref().map(|foot| foot.pose.forward());
                angle = angle.max(a.angle_between(b).to_degrees());
            }
            assert!(height > 0.15, "outside ski never lifted: {height:.3} m");
            assert!(gap < 0.70, "ankles spread {gap:.3} m in turn {turn}");
            assert!(angle < 19., "skis opened {angle:.1}° in turn {turn}");
        }
    }
}

#[test]
fn a_bump_cannot_drive_one_boot_through_the_other() {
    use firn_sim::test_hill::{Lane, TestHill};
    let hill = TestHill::default();
    for (ski, side, speed, splaying) in [
        (SkiPreset::AllMountain, -0.65, 12., true),
        (SkiPreset::Carver, 0., 20., true),
        (SkiPreset::AllMountain, -0.65, 12., false),
        (SkiPreset::Carver, 0., 20., false),
    ] {
        let spawn = Spawn {
            x: Lane::Moguls.centre() + side,
            z: 42.,
            speed,
            heading: DVec3::Z,
        };
        let mut sim = Sim::with_tuning(
            &hill,
            spawn,
            Setup {
                ski,
                ..Default::default()
            },
            crate::gains(splaying),
        );
        let mut nearest = f64::MAX;
        for _ in 0..5000 {
            sim.step(&hill, &InputFrame::default());
            let [a, b] = sim.snapshot().boots;
            nearest = nearest.min(a.p.distance(b.p));
        }
        assert!(sim.fall().is_none(), "{ski:?}");
        // Only skis that splay press the boots together here.
        let most = if splaying { 0.22 } else { f64::INFINITY };
        assert!(
            (0.17..most).contains(&nearest),
            "{ski:?} ankle separation {nearest}"
        );
    }
}

/// Same approach and cliff. A clean match with the runout still goes,
/// but after four seconds falling it takes too much force to turn the
/// skier onto even the steeper landing.
#[test]
fn a_long_fast_drop_can_overload_the_legs_on_a_steep_landing() {
    for landing in [36., 50.] {
        let hill = Jump::shaped(SnowPreset::Hardpack, |z| match z {
            z if z < 0. => tan(24.),
            z if z < 3.5 => 2.,
            _ => tan(landing),
        });
        let fly = run_in(&hill, 33.);
        let f = fly(0., 0.);
        assert_eq!(
            f.fell,
            landing == 50.,
            "{landing} degrees, {} s, {} m/s into snow",
            f.air,
            f.hit
        );
    }
}
