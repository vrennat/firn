//! A robot skis each suggested line from its drop point to the valley, and gets
//! up after every fall: `cargo run --release --example descents`.
//! `PLACE=horseshoe` selects Horseshoe instead of Alderhorn.
//! `PUSH=1` uses the right trigger to push across flats below 7 m/s.
//! `WEATHER` picks a preset, `DROPS=1,4` limits the lines, `PACE=12,18` sets the
//! speeds it aims for, m/s. `slow` lists the metres down the line where 100 m took over 25 s.
//! `LINKS=1` follows each connecting way, skiing from the nearest main
//! run above its entrance to the nearest main run below its exit.
//! Set `FALLS=1` for the speed, location and contact events at each fall.
//! `THREADS=3` limits the number of simultaneous skiers.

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
    let push = std::env::var("PUSH").as_deref() == Ok("1");
    let explain = std::env::var("FALLS").as_deref() == Ok("1");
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
        let (x, z) = place::aim_ahead(path, &mut at, p.x, p.z);
        pilot.plan = Plan::Reach { x, z, speed: pace };
        out.top = out.top.max(s.velocity.length());
        let mut input = pilot.drive(&sim, world);
        if push && s.velocity.length() < 7. && input.slow == 0 {
            input.go = u16::MAX;
            input.steer /= 2;
        }
        sim.step(world, &input);
        out.seconds += TICK;
        out.parts[at / 100] += TICK;
        let airborne = sim.skier.skis.iter().all(|s| s.report.load <= 0.0);
        out.air += TICK * f64::from(u8::from(airborne));
        if sim.fall().is_some() {
            if explain {
                let s = sim.snapshot();
                let (x, z) = path[at];
                let pitch = world.surface(p.x, p.z).normal().y.acos().to_degrees();
                eprintln!(
                    "fall at {at} m aiming for {pace} m/s. At ({:.1},{:.1}) with {:.1} m/s, {:.1} m off line on a {:.1}° slope. {:.1?}",
                    p.x,
                    p.z,
                    s.velocity.length(),
                    (p.x - x).hypot(p.z - z),
                    pitch,
                    s.events
                );
            }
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

type Point = (f64, f64);

struct Line {
    drop: usize,
    name: String,
    path: Vec<Point>,
}

// Approach each junction with the speed and heading earned on the way
// down. Starting the pilot *at* the turn misses bumps on both approaches.
fn circuits<'a>(main: &[Line], ways: impl Iterator<Item = &'a [Point]>) -> Vec<Line> {
    let nearest = |(x, z): Point| {
        let mut best = (f64::INFINITY, 0, 0);
        for (i, line) in main.iter().enumerate() {
            for (k, &(a, b)) in line.path.iter().enumerate() {
                let d = (x - a).hypot(z - b);
                if d < best.0 {
                    best = (d, i, k);
                }
            }
        }
        (best.1, best.2)
    };
    ways.enumerate()
        .map(|(i, way)| {
            let (drop, start) = nearest(way[0]);
            let (exit, end) = nearest(*way.last().unwrap());
            let mut path = main[drop].path[..=start].to_vec();
            for &(x, z) in way.iter().chain(std::iter::once(&main[exit].path[end])) {
                let &(a, b) = path.last().unwrap();
                let n = (x - a).hypot(z - b).ceil() as usize;
                for j in 1..=n {
                    let t = j as f64 / n as f64;
                    path.push((a + t * (x - a), b + t * (z - b)));
                }
            }
            path.extend_from_slice(&main[exit].path[end + 1..]);
            Line {
                drop,
                name: format!("Link {} to {}", i + 1, main[exit].name),
                path,
            }
        })
        .collect()
}

fn main() {
    let list = |name: &str, all: &str| -> Vec<f64> {
        let text = std::env::var(name).unwrap_or_else(|_| all.into());
        text.split(',').filter_map(|v| v.parse().ok()).collect()
    };
    let mountain = match std::env::var("PLACE") {
        Ok(id) => firn_world::mountain(&id).expect("a known mountain"),
        Err(_) => place::home(),
    };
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
    let mut lines: Vec<_> = mountain
        .drops
        .iter()
        .enumerate()
        .map(|(drop, d)| Line {
            drop,
            name: d.name.clone(),
            path: mountain.route(drop).collect(),
        })
        .collect();
    if std::env::var("LINKS").as_deref() == Ok("1") {
        lines = circuits(&lines, mountain.connections());
    }
    let jobs: Vec<(usize, f64)> = (0..lines.len())
        .filter(|&i| drops.is_empty() || drops.contains(&(lines[i].drop as f64 + 1.0)))
        .flat_map(|d| paces.iter().map(move |p| (d, *p)))
        .collect();
    let next = AtomicUsize::new(0);
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = std::env::var("THREADS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(cores)
        .clamp(1, cores);
    println!("{}", preset.name);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(jobs.len()) {
            scope.spawn(|| {
                while let Some(&(i, pace)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let line=&lines[i];
                    let d = &world.drop_points()[line.drop];
                    let start = Spawn {
                        x: d.position.x,
                        z: d.position.z,
                        heading: d.facing.with_y(0.0).normalize_or(DVec3::Z),
                        speed: 2.5,
                    };
                    let r = descend(&world, &line.path, start, pace, setup);
                    // Where a skier has to push: 100 m that took over 25 s.
                    let slow: Vec<_> = (0..r.parts.len())
                        .filter(|k| r.parts[*k] > 25.0)
                        .map(|k| (k * 100, r.parts[k].round()))
                        .collect();
                    println!(
                        "{} {:18} at {pace:2.0} m/s  falls {:2}  {:3.0} s  done {:3.0}%  top {:2.0} m/s  air {:4.1} s  at z {:.0?}  slow {slow:?}",
                        line.drop + 1,
                        line.name,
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
