//! How the skier feels, in numbers: stopping, turning and answering the stick.
//!
//! `cargo run --release -p firn-sim --example feel`. Gains can be tried with
//! `SET='most_side=0.9 steady.side[1]=700'`.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::G;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

#[allow(dead_code)]
mod knobs;

fn stick(steer: f64, right: f64, left: f64) -> InputFrame {
    InputFrame::from_axes(steer, 0.0, 0.0, left, Buttons::default()).with_body(right, 0.0)
}

fn level(v: DVec3) -> DVec3 {
    DVec3::new(v.x, 0.0, v.z).normalize_or(DVec3::Z)
}

/// Degrees the path points to the right of straight down.
fn path(sim: &Sim) -> f64 {
    let v = level(sim.snapshot().velocity);
    -v.x.atan2(v.z).to_degrees()
}

/// Seconds as text, or a dash for never.
fn time(ticks: Option<usize>) -> String {
    ticks.map_or("   -".into(), |t| format!("{:4.2}", t as f64 * TICK))
}

fn main() {
    let tune = knobs::tuned();
    let hills = [
        ("firm 12", 12.0, SnowPreset::FirmGroomed),
        ("firm 20", 20.0, SnowPreset::FirmGroomed),
        ("firm 30", 30.0, SnowPreset::FirmGroomed),
        ("hard 20", 20.0, SnowPreset::Hardpack),
        ("ice 20", 20.0, SnowPreset::Ice),
        ("powder 20", 20.0, SnowPreset::SettledPowder),
        ("powder 30", 30.0, SnowPreset::SettledPowder),
    ];
    let start = |hill: &Plane, speed: f64| {
        let spawn = Spawn {
            x: 0.0,
            z: 0.0,
            heading: DVec3::Z,
            speed,
        };
        let mut sim = Sim::with_tuning(hill, spawn, Setup::default(), tune.clone());
        for _ in 0..500 {
            sim.step(hill, &InputFrame::default());
        }
        sim
    };
    let ticks = |t: f64| (t / TICK) as usize;

    println!("Hard stop: left trigger and full stick, then right trigger once sideways.");
    println!("L: the left trigger alone, held throughout.");
    println!("            from   time   metres  angle  push g  shake g  hand g");
    for (name, slope, snow) in hills {
        let hill = Plane::preset(slope, snow);
        for (speed, both) in [(10.0, true), (20.0, true), (10.0, false), (20.0, false)] {
            let mut sim = start(&hill, speed);
            let (from, mut swung, mut end) = (sim.snapshot().com, false, None);
            let (mut angle, mut push, mut square, mut n) = (0.0, 0.0, 0.0, 0.0);
            let mut hand = 0.0;
            for i in 0..ticks(12.0) {
                swung |= sim.skier.control.sense.skid.abs() > 0.9 || i > 1200;
                let input = if swung && both {
                    stick(1.0, 1.0, 0.0)
                } else {
                    stick(1.0, 0.0, 1.0)
                };
                let before = sim.snapshot().velocity.length();
                sim.step(&hill, &input);
                let now = sim.snapshot().velocity.length();
                if sim.fall().is_some() {
                    break;
                }
                if swung {
                    let g = (before - now) / TICK / G;
                    angle += sim.skier.control.sense.skid.to_degrees().abs();
                    push += g;
                    hand += sim.skier.outside.hand.guide.length() / G;
                    square += g * g;
                    n += 1.0;
                }
                if now < 1.0 {
                    end = Some(i);
                    break;
                }
            }
            let (angle, push) = (angle / n, push / n);
            println!(
                "{name:10} {speed:4.0} {} {}   {:6.1}  {angle:5.0}  {push:6.2}  {:6.2}  {:6.2}  {}",
                if both { " " } else { "L" },
                time(end),
                (sim.snapshot().com - from).length(),
                (square / n - push * push).max(0.0).sqrt(),
                hand / n,
                sim.fall().map_or("", |_| "FELL"),
            );
        }
    }

    if std::env::var("ONLY").is_ok_and(|only| only == "stop") {
        return;
    }

    println!("\nTurn: straight down, then the stick over and held.");
    println!("            from stick  edge   bends  45 deg  80 deg  lean  g    slows to");
    for (name, slope, snow) in hills {
        let hill = Plane::preset(slope, snow);
        for (speed, over) in [(8.0, 0.5), (8.0, 1.0), (15.0, 0.5), (15.0, 1.0)] {
            let mut sim = start(&hill, speed);
            let (mut edge, mut bends, mut half, mut across) = (None, None, None, None);
            let (mut lean, mut side): (f64, f64) = (0.0, 0.0);
            for i in 0..ticks(8.0) {
                let before = sim.snapshot().velocity;
                sim.step(&hill, &stick(over, 0.0, 0.0));
                if sim.fall().is_some() {
                    break;
                }
                let f = &sim.skier.control.sense;
                let at = path(&sim).abs();
                if f.edge[0].to_degrees() > 5.0 {
                    edge = edge.or(Some(i));
                }
                if at > 5.0 {
                    bends = bends.or(Some(i));
                }
                if at > 45.0 {
                    half = half.or(Some(i));
                }
                lean = lean.max(f.lean.abs().to_degrees());
                let v = sim.snapshot().velocity;
                let bend = level(before).cross(level(v)).length() * v.length() / TICK / G;
                side += (bend - side) * 0.01;
                if at > 80.0 {
                    across = Some(i);
                    break;
                }
            }
            println!(
                "{name:10} {speed:4.0}  {over:3.1}   {}   {}   {}    {}   {lean:3.0}  {side:4.2}  {:4.1}  {}",
                time(edge),
                time(bends),
                time(half),
                time(across),
                sim.snapshot().velocity.length(),
                sim.fall().map_or("", |_| "FELL"),
            );
        }
    }

    println!("\nLinked turns: stick over until the path is 40 degrees across, then the other way.");
    println!("            stick  turns in 20 s  seconds each  flip  speed at the end");
    for (name, slope, snow) in hills {
        let hill = Plane::preset(slope, snow);
        for over in [0.5, 1.0] {
            let mut sim = start(&hill, 8.0);
            let (mut side, mut turns, mut since) = (1.0, 0, 0);
            let (mut flips, mut flipped) = (Vec::new(), true);
            let mut stood = 0;
            for i in 0..ticks(20.0) {
                sim.step(&hill, &stick(side * over, 0.0, 0.0));
                if sim.fall().is_some() {
                    break;
                }
                stood = i;
                // From the stick going over to the body leaning the new way.
                if !flipped && sim.skier.control.sense.lean * side > 0.1 {
                    flips.push((i - since) as f64 * TICK);
                    flipped = true;
                }
                if path(&sim) * side > 40.0 {
                    side = -side;
                    turns += 1;
                    since = i;
                    flipped = false;
                }
            }
            println!(
                "{name:10}  {over:3.1}        {turns:3}          {:4.1}       {:4.2}   {:4.1}  {}",
                stood as f64 * TICK / f64::from(turns.max(1)),
                flips.iter().sum::<f64>() / flips.len().max(1) as f64,
                sim.snapshot().velocity.length(),
                sim.fall().map_or("", |_| "FELL"),
            );
        }
    }
}
