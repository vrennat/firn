//! Stage 4 exit tests (SPEC section 16): the skier on firm snow. Everything goes through `Sim` and the robot pilots, so these
//! runs are the ones a player could make.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::G;
use firn_sim::pilot::{Pilot, Plan, aim, ski};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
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
            peak_edge = peak_edge.max(s.control.edge.abs().to_degrees());
            peak_twist = peak_twist.max(twist.abs().to_degrees());
            assert!(sim.fall().is_none());
            assert_eq!(s.poles, DVec3::ZERO);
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
            while sim.snapshot().com.z < 40.0 + over + 40.0 {
                sim.step(&hill, &InputFrame::default());
                let s = sim.snapshot();
                assert!(sim.fall().is_none(), "{ski:?} fell at {:.0} m", s.com.z);
                let n = hill.surface(s.com.x, s.com.z).normal();
                for boot in &s.boots {
                    nose = nose.min(boot.forward().dot(n).asin().to_degrees());
                }
            }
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
    let most = |side: f64| {
        let mut sim = stand(&hill, DVec3::Z, 14.0, Setup::default());
        let (mut gliding, mut stopping) = (0.0f64, 0.0f64);
        for i in 0..seconds(3.0) {
            let on = if i < seconds(1.0) { 0.0 } else { 1.0 };
            sim.step(&hill, &stick(side * on, 0.0, on));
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
    let (right, left) = (most(1.0), most(-1.0));
    println!("{right:.0} N turning right, {left:.0} N turning left");
    assert!(right.abs() > 25.0 && left.abs() > 25.0 && right * left < 0.0);
}

/// Runs that brake at walking pace with the left trigger and the given stick.
/// Returns how far the skis ever splayed, degrees, and the most often one run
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
                for i in 0..seconds(3.0) {
                    let t = i as f64 * TICK;
                    let left = if t > 0.2 { 1.0 } else { 0.0 };
                    sim.step(&hill, &stick(stick_at(t), 0.0, left));
                    if sim.fall().is_some() {
                        break;
                    }
                    let [a, b] = sim.skier.feet.each_ref().map(|f| f.pose.forward());
                    splay = splay.max(a.angle_between(b).to_degrees());
                    let wedge = sim.skier.control.wedge;
                    wedges += usize::from(!wedged && wedge > 0.6);
                    wedged = wedge > if wedged { 0.3 } else { 0.6 };
                }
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

/// A thumb resting on the stick must not trade the wedge for a side stop.
#[test]
fn an_unsteady_thumb_keeps_the_wedge() {
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Crust] {
        let (_, wedges) = slow_stops(snow, |t| 0.25 + 0.2 * (t * 7.0).sin());
        assert_eq!(wedges, 1, "{snow:?}: wedges started in one run");
    }
}
