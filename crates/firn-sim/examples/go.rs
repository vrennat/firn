//! Going, in numbers: pushing off, tucking, and popping off the snow.
//!
//! `cargo run --release -p firn-sim --example go`. Gains can be tried with
//! `SET='pop.push=0.3'`, and `PUSH='600 900 9'` for the poles: N on firm and in deep
//! snow, and the speed at which they no longer help.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::SkierMode;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

#[allow(dead_code)]
mod knobs;

fn main() {
    let tune = knobs::tuned();
    let poles = std::env::var("PUSH").unwrap_or_default();
    let poles: Vec<f64> = poles.split(' ').filter_map(|v| v.parse().ok()).collect();
    let start = |hill: &Plane, speed: f64, ski| {
        let spawn = Spawn {
            heading: DVec3::Z,
            speed,
            ..Spawn::default()
        };
        let setup = Setup {
            ski,
            ..Setup::default()
        };
        let mut sim = Sim::with_tuning(hill, spawn, setup, tune.clone());
        if let [firm, deep, fastest] = poles[..] {
            (sim.falls.push.force, sim.falls.push.fastest) = ([firm, deep], fastest);
        }
        for _ in 0..500 {
            sim.step(hill, &InputFrame::default());
        }
        sim
    };
    let go = InputFrame::from_axes(0.0, 0.0, 1.0, 0.0, Buttons::default());
    let nothing = InputFrame::default();
    let snows = [
        ("firm", SnowPreset::FirmGroomed),
        ("powder", SnowPreset::SettledPowder),
        ("deep", SnowPreset::ColdPowder),
    ];

    println!("Go from standing: m/s after each second, on powder skis.");
    for (name, snow) in snows {
        for slope in [-4.0, 0.0, 8.0, 20.0] {
            let hill = Plane::preset(slope, snow);
            let mut sim = start(&hill, 0.0, SkiPreset::Powder);
            let mut line = String::new();
            for i in 1..=8000 {
                sim.step(&hill, &go);
                if i % 1000 == 0 {
                    line += &format!("{:5.1}", sim.snapshot().velocity.length());
                }
            }
            println!(
                "{name:7} {slope:5.0} deg {line}  fell {}",
                sim.fall().is_some()
            );
        }
    }

    println!("\nTen seconds down from 10 m/s: hands off, and going.");
    for (name, snow) in snows {
        for slope in [15.0, 25.0, 35.0] {
            let hill = Plane::preset(slope, snow);
            let speed = |input: &InputFrame| {
                let mut sim = start(&hill, 10.0, SkiPreset::Powder);
                for _ in 0..10_000 {
                    sim.step(&hill, input);
                }
                let s = sim.snapshot();
                let fell = if sim.fall().is_some() { " fell" } else { "" };
                format!("{:5.1}{fell}", s.velocity.length())
            };
            let hands_off = speed(&InputFrame::default());
            println!("{name:7} {slope:3.0} deg {hands_off} {}", speed(&go));
        }
    }

    println!("\nCrouch and flick up: seconds in the air, height of the body and m/s lost.");
    for (name, snow) in snows {
        for (slope, speed) in [(0.0, 5.0), (12.0, 10.0), (20.0, 18.0)] {
            let hill = Plane::preset(slope, snow);
            for held in [0.08, 0.25, 0.6] {
                let mut sim = start(&hill, speed, SkiPreset::Powder);
                let height = |sim: &Sim| {
                    let s = sim.snapshot();
                    let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
                    let n = DVec3::new(0.0, slope.to_radians().cos(), slope.to_radians().sin());
                    let ground = DVec3::new(feet.x, -feet.z * slope.to_radians().tan(), feet.z);
                    (feet - ground).dot(n)
                };
                let was = sim.snapshot().velocity.length();
                let rest = height(&sim);
                let (mut air, mut high) = (0.0, 0.0_f64);
                for i in 0..2500 {
                    let body = match i as f64 * TICK - held {
                        since if since < 0.0 => -1.0,
                        0.0..0.1 => 1.0,
                        _ => 0.0,
                    };
                    sim.step(&hill, &nothing.with_body(body, 0.0));
                    if sim.snapshot().mode == SkierMode::Airborne {
                        air += TICK;
                    }
                    high = high.max(height(&sim) - rest);
                }
                println!(
                    "{name:7} {slope:3.0} deg {speed:3.0} m/s held {held:.2}: {air:.2} s, {high:.2} m, {:+.1}{}",
                    sim.snapshot().velocity.length() - was,
                    if sim.fall().is_some() { " fell" } else { "" }
                );
            }
        }
    }

    println!("\nThe brake with the stick over, 20 degrees at 18 m/s: m/s lost and the furthest");
    println!("the skis swung off the path, degrees, 2 s after the pull began.");
    for (name, snow) in snows {
        for (pull, secs) in [
            (1.0, 0.25),
            (1.0, 0.5),
            (1.0, 1.0),
            (1.0, 2.0),
            (0.5, 2.0),
            (0.3, 2.0),
        ] {
            let hill = Plane::preset(20.0, snow);
            let mut sim = start(&hill, 18.0, SkiPreset::Powder);
            let turn = InputFrame::from_axes(1.0, 0.0, 0.0, 0.0, Buttons::default());
            let brake = InputFrame::from_axes(1.0, 0.0, 0.0, pull, Buttons::default());
            for _ in 0..300 {
                sim.step(&hill, &turn);
            }
            let (from, mut off) = (sim.skier.velocity().length(), 0.0_f64);
            for i in 0..2000 {
                let down = f64::from(i) * TICK < secs;
                sim.step(&hill, if down { &brake } else { &turn });
                off = off.max(sim.skier.control.sense.skid.abs().to_degrees());
            }
            println!(
                "{name:9} pull {pull:.1} for {secs:.2} s: {:5.1} m/s, {off:3.0} deg{}",
                from - sim.skier.velocity().length(),
                if sim.fall().is_some() { "  fell" } else { "" }
            );
        }
    }
}
