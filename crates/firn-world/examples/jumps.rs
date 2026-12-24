//! Skis straight at every jump with hands off and tells how it went:
//! `cargo run --release --example jumps`. `WEATHER` picks a preset and
//! `PACE=12,18` sets the speeds 25 m above the lip, m/s.

use std::sync::atomic::{AtomicUsize, Ordering};

use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::weather::presets;
use firn_world::{DEFAULT_SEED, Jump, MOUNTAIN, Mountain, World};
use glam::DVec3;

fn main() {
    let list = |name: &str, all: &str| -> Vec<f64> {
        let text = std::env::var(name).unwrap_or_else(|_| all.into());
        text.split(',').filter_map(|v| v.parse().ok()).collect()
    };
    let mut world = World::generate(DEFAULT_SEED).expect("mountain");
    let preset = &presets()[list("WEATHER", "2")[0] as usize];
    world.apply_conditions(preset, &SnowTuning::default());
    let mountain = Mountain::parse(MOUNTAIN).expect("mountain");
    let paces = list("PACE", "12,18");
    println!("{}", preset.name);
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let mut told: Vec<(usize, String, usize)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(jump) = mountain.jumps().get(i) else {
                            return mine;
                        };
                        let (text, landed) = tell(&world, jump, mountain.lip(jump), &paces);
                        mine.push((i, text, landed));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("jump"))
            .collect()
    });
    told.sort();
    for (_, text, _) in &told {
        println!("{text}");
    }
    let landed: usize = told.iter().map(|t| t.2).sum();
    println!("landed {landed} of {}", told.len() * paces.len());
}

/// One line on a jump, and how many of the tries stayed up.
fn tell(
    world: &World,
    jump: &Jump,
    ((x, z), (dx, dz)): ((f64, f64), (f64, f64)),
    paces: &[f64],
) -> (String, usize) {
    let pitch = |a: f64, b: f64| {
        let y = |d: f64| world.height(x + dx * d, z + dz * d);
        ((y(a) - y(b)) / (b - a)).atan().to_degrees()
    };
    let mut text = format!(
        "{} at {:4} {:6} {:.1} m  approach {:3.0}  lip {:3.0}  face {:3.0}  landing {:3.0}",
        jump.line + 1,
        jump.at,
        format!("{:?}", jump.lip),
        jump.height,
        pitch(-45.0, -30.0),
        pitch(-4.0, 0.0),
        pitch(0.0, 4.0),
        pitch(10.0, 40.0),
    );
    let mut landed = 0;
    for speed in paces {
        let spawn = Spawn {
            x: x - dx * 25.0,
            z: z - dz * 25.0,
            heading: DVec3::new(dx, 0.0, dz),
            speed: *speed,
        };
        let mut sim = Sim::with_tuning(world, spawn, Setup::default(), SkierTuning::default());
        let (mut air, mut longest, mut high) = (0.0, 0.0_f64, 0.0_f64);
        let mut fell = false;
        for _ in 0..(6.0 / TICK) as usize {
            sim.step(world, &InputFrame::default());
            let light = sim.skier.skis.iter().all(|s| s.report.load <= 0.0);
            air = if light { air + TICK } else { 0.0 };
            longest = longest.max(air);
            let p = sim.snapshot().com;
            high = high.max(p.y - world.height(p.x, p.z) - 1.0);
            if sim.fall().is_some() {
                fell = true;
                break;
            }
        }
        landed += usize::from(!fell);
        let end = if fell { "FELL" } else { "ok" };
        text += &format!("  | {speed:2.0} m/s: air {longest:3.1} s, {high:3.1} m, {end:4}");
    }
    (text, landed)
}
