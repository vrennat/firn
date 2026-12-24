//! A robot skis each suggested line from its drop point to the valley, and gets
//! up after every fall: `cargo run --release --example descents`.
//! `PLACE` picks a mountain or park by the name of its file and `WEATHER` a
//! preset, `DROPS=1,4` limits the lines, `PACE=12,18` sets the speeds it aims
//! for, m/s. `slow` lists the metres down the line where 100 m took over 25 s.

mod place;

use std::sync::atomic::{AtomicUsize, Ordering};

use firn_sim::pilot::{Pilot, Plan};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::weather::presets;
use firn_world::World;
use glam::DVec3;

/// Longest descent, s.
const LIMIT: f64 = 400.0;

struct Descent {
    falls: Vec<f64>,
    seconds: f64,
    /// Share of the line covered.
    done: f64,
    top: f64,
    air: f64,
    /// Seconds spent on each 100 m of the line.
    parts: Vec<f64>,
}

fn descend(world: &World, path: &[(f64, f64)], start: Spawn, pace: f64, setup: Setup) -> Descent {
    let mut sim = Sim::with_tuning(world, start, setup, SkierTuning::default());
    let mut pilot = Pilot::new(Plan::Glide, 2);
    let mut at = 0;
    let mut out = Descent {
        falls: vec![],
        seconds: 0.0,
        done: 0.0,
        top: 0.0,
        air: 0.0,
        parts: vec![0.0; path.len() / 100 + 1],
    };
    while out.seconds < LIMIT && at + 40 < path.len() {
        let s = sim.snapshot();
        let p = s.com;
        // The nearest point of the line a little way on from the last one.
        let far = |k: usize| (path[k].0 - p.x).hypot(path[k].1 - p.z);
        at = (at..(at + 60).min(path.len()))
            .min_by(|a, b| far(*a).total_cmp(&far(*b)))
            .unwrap_or(at);
        let (x, z) = path[(at + 45).min(path.len() - 1)];
        pilot.plan = Plan::Reach { x, z, speed: pace };
        out.top = out.top.max(s.velocity.length());
        let input = pilot.drive(&sim, world);
        sim.step(world, &input);
        out.seconds += TICK;
        out.parts[at / 100] += TICK;
        let airborne = sim.skier.skis.iter().all(|s| s.report.load <= 0.0);
        out.air += TICK * f64::from(u8::from(airborne));
        if sim.fall().is_some() {
            out.falls.push(path[at].1);
            // Up again just past the place, so that each trap counts once.
            at = (at + 25).min(path.len() - 1);
            let (x, z) = path[at];
            let n = world.surface(x, z).normal();
            let heading = DVec3::new(n.x, 0.0, n.z).normalize_or(DVec3::Z);
            let spawn = Spawn {
                x,
                z,
                heading,
                speed: 2.5,
            };
            sim = Sim::with_tuning(world, spawn, setup, SkierTuning::default());
        }
    }
    out.done = (at + 40).min(path.len()) as f64 / path.len() as f64;
    out
}

fn main() {
    let list = |name: &str, all: &str| -> Vec<f64> {
        let text = std::env::var(name).unwrap_or_else(|_| all.into());
        text.split(',').filter_map(|v| v.parse().ok()).collect()
    };
    let mountain = place::place();
    let mut world = World::build(mountain).expect("mountain");
    let preset = &presets()[list("WEATHER", "2")[0] as usize];
    world.apply_conditions(preset, &SnowTuning::default());
    let wind = preset.hours.last().map_or(DVec3::ZERO, |h| {
        DVec3::new(-h.wind_from.sin(), 0.0, h.wind_from.cos()) * h.wind
    });
    let setup = Setup {
        wind,
        seed: preset.seed,
        ..Setup::default()
    };
    let paces = list("PACE", "12,18");
    let drops = list("DROPS", "");
    let jobs: Vec<(usize, f64)> = (0..mountain.drops.len())
        .filter(|d| drops.is_empty() || drops.contains(&(*d as f64 + 1.0)))
        .flat_map(|d| paces.iter().map(move |p| (d, *p)))
        .collect();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    println!("{}", preset.name);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(jobs.len()) {
            scope.spawn(|| {
                while let Some(&(i, pace)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let d = &world.drop_points()[i];
                    let start = Spawn {
                        x: d.position.x,
                        z: d.position.z,
                        heading: d.facing.with_y(0.0).normalize_or(DVec3::Z),
                        speed: 2.5,
                    };
                    let path: Vec<_> = mountain.route(i).collect();
                    let r = descend(&world, &path, start, pace, setup);
                    // Where a skier has to push: 100 m that took over 25 s.
                    let slow: Vec<_> = (0..r.parts.len())
                        .filter(|k| r.parts[*k] > 25.0)
                        .map(|k| (k * 100, r.parts[k].round()))
                        .collect();
                    println!(
                        "{} {:18} at {pace:2.0} m/s  falls {:2}  {:3.0} s  done {:3.0}%  top {:2.0} m/s  air {:4.1} s  at z {:.0?}  slow {slow:?}",
                        i + 1,
                        d.name,
                        r.falls.len(),
                        r.seconds,
                        100.0 * r.done,
                        r.top,
                        r.air,
                        r.falls
                    );
                }
            });
        }
    });
}
