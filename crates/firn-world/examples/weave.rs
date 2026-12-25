//! How closely can this skier link turns? Robots hold the stick left and right in
//! turn on wide firm snow, at several pitches, with and without go held:
//! `cargo run --release -p firn-world --example weave`.

use std::sync::Arc;

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_world::park::trial::share;
use firn_world::{Mountain, World};
use glam::DVec3;

const MIDDLE: f64 = 160.0;

fn hill(pitch: f64) -> World {
    let drop = 600.0 * pitch.to_radians().tan();
    let text = format!(
        "(name: \"Weave\", about: \"Even poles\", kind: Park, size: 640, heights: (1600, {}), seed: 1,
          trees: (full: 0, none: 1),
          ground: Lanes((
            build: (start: 24, push: 9, friction: (0.055, 0.085), press: (1.2, 0.9),
              range: (0.8, 1.05, 1.35), late: 2.3, steady: (0.5, 4.5), step: 0.12, shoulder: 0.6),
            ridge: 0, sides: 2,
            lanes: [(name: \"a\", tagline: \"\", level: Red, x: {MIDDLE}, half: 60, drop: {}, parts: [Slope({pitch}, 600)])],
          )))",
        1600.0 + drop + 20.0,
        drop
    );
    World::build(&Arc::new(
        Mountain::parse("weave", &text, &[]).expect("a hill"),
    ))
    .expect("a world")
}

#[derive(Clone, Copy)]
struct Try {
    pitch: usize,
    beat: f64,
    way: Way,
    ski: SkiPreset,
}

/// What the triggers do.
#[derive(Clone, Copy)]
enum Way {
    Glide,
    Go,
    /// Go held for this share of the time, in presses of a second or so.
    Often(f64),
    /// Slow held all the time, this much.
    Slow(f64),
    /// Slow fully pressed for this share of every turn, from its start.
    Tap(f64),
}

#[derive(Clone, Copy, Default)]
struct Told {
    fell: bool,
    /// Between the turning points: metres down the hill, metres across.
    step: f64,
    swing: f64,
    speed: f64,
    /// Farthest the path points from the fall line, degrees.
    across: f64,
}

/// Holds the stick left and right in turn, `beat` seconds each.
fn ride(world: &World, t: &Try) -> Told {
    let setup = Setup {
        ski: t.ski,
        ..Setup::default()
    };
    let spawn = Spawn {
        x: MIDDLE,
        z: 26.0,
        heading: DVec3::Z,
        speed: 9.0,
    };
    let mut sim = Sim::with_tuning(world, spawn, setup, SkierTuning::default());
    let (mut time, mut side, mut next) = (0.0, 1.0, 1.0 + 0.5 * t.beat);
    // Where the path turned from one side to the other.
    let mut turns: Vec<DVec3> = Vec::new();
    let (mut speed, mut n, mut across, mut last) = (0.0, 0.0, 0.0f64, 0.0);
    while time < 45.0 && sim.snapshot().com.z < 560.0 {
        if time > next {
            next += t.beat;
            side = -side;
        }
        let steer = if time < 1.0 { 0.0 } else { side };
        let turned = 1.0 - (next - time) / t.beat;
        let (go, slow) = match t.way {
            Way::Glide => (0.0, 0.0),
            Way::Go => (1.0, 0.0),
            Way::Often(share) => (f64::from((time / 1.7).fract() < share), 0.0),
            Way::Slow(much) => (0.0, much),
            Way::Tap(share) => (0.0, f64::from(time > 1.0 && turned < share)),
        };
        let input = InputFrame::from_axes(steer, 0.0, go, slow, Buttons::default());
        sim.step(world, &input);
        time += TICK;
        if sim.fall().is_some() {
            return Told {
                fell: true,
                ..Told::default()
            };
        }
        let s = sim.snapshot();
        let v = DVec3::new(s.velocity.x, 0.0, s.velocity.z);
        if last * v.x < 0.0 {
            turns.push(s.com);
        }
        last = v.x;
        if s.com.z > 300.0 {
            speed += s.velocity.length();
            n += 1.0;
            across = across.max((v.x / v.length()).abs().asin().to_degrees());
        }
    }
    let late: Vec<_> = turns.windows(2).filter(|w| w[0].z > 300.0).collect();
    let count = late.len().max(1) as f64;
    Told {
        fell: false,
        step: late.iter().map(|w| w[1].z - w[0].z).sum::<f64>() / count,
        swing: late.iter().map(|w| (w[1].x - w[0].x).abs()).sum::<f64>() / count,
        speed: speed / n,
        across,
    }
}

fn main() {
    let pitches = [6.0, 9.0, 12.0, 15.0, 18.0, 22.0];
    let hills = pitches.map(hill);
    let ski = match std::env::var("SKI").as_deref() {
        Ok("carver") => SkiPreset::Carver,
        Ok("powder") => SkiPreset::Powder,
        _ => SkiPreset::AllMountain,
    };
    let beats = [0.4, 0.6, 0.8, 1.0, 1.2, 1.5, 1.8];
    let mut tries = Vec::new();
    let ways = [
        ("glide", Way::Glide),
        ("go", Way::Go),
        ("go 60%", Way::Often(0.6)),
        ("slow 0.3", Way::Slow(0.3)),
        ("tap 0.25", Way::Tap(0.25)),
    ];
    for (_, way) in ways {
        for pitch in 0..pitches.len() {
            tries.extend(beats.map(|beat| Try {
                pitch,
                beat,
                way,
                ski,
            }));
        }
    }
    let told = share(&tries, |t| ride(&hills[t.pitch], t));
    println!(
        "Full stick left and right in turn: metres down x across from one turn to the next, m/s, most degrees off the fall line"
    );
    print!("seconds a turn |");
    beats.iter().for_each(|b| print!("{b:^23}|"));
    println!();
    let rows = tries.chunks(beats.len()).zip(told.chunks(beats.len()));
    for (i, (group, told)) in rows.enumerate() {
        let way = ways[i / pitches.len()].0;
        print!("{:4.0}°, {way:9}|", pitches[group[0].pitch]);
        for r in told {
            if r.fell {
                print!("{:^23}|", "fell");
            } else {
                print!(
                    " {:4.1} x {:4.1} {:4.1} {:3.0}°  |",
                    r.step, r.swing, r.speed, r.across
                );
            }
        }
        println!();
    }
}
