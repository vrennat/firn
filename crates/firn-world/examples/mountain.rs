//! Skis the real mountain with fixed stick patterns from every drop point and
//! scores what a player would see: `cargo run --release --example mountain`.
//! `SET` changes gains, `WEATHER` picks a preset, `DROPS=6` or `ONLY=hold`
//! limits the runs, and `ALL=1` prints each run.

#[path = "../../firn-sim/examples/knobs/mod.rs"]
mod knobs;

use std::sync::atomic::{AtomicUsize, Ordering};

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::snapshot::SkierMode;
use firn_sim::snow::SnowTuning;
use firn_sim::weather::presets;
use firn_world::{DEFAULT_SEED, World};
use glam::DVec3;

const SECONDS: f64 = 15.0;

type Stick = fn(f64) -> f64;

/// The stick over time. The first second is always hands off.
const PATTERNS: [(&str, Stick); 11] = [
    ("no stick", |_| 0.0),
    ("hold 0.2", |_| 0.2),
    ("hold -0.2", |_| -0.2),
    ("hold 0.5", |_| 0.5),
    ("hold -0.5", |_| -0.5),
    ("hold 1", |_| 1.0),
    ("hold -1", |_| -1.0),
    ("wave 0.4", |t| 0.4 * side(t / 2.0)),
    ("wave 1", |t| side(t / 1.5)),
    ("tap 1", |t| tap(t)),
    ("tap -1", |t| -tap(t)),
];

fn side(t: f64) -> f64 {
    if t % 2.0 < 1.0 { 1.0 } else { -1.0 }
}

fn tap(t: f64) -> f64 {
    f64::from(t % 3.0 > 2.4)
}

#[derive(Clone, Copy, Debug, Default)]
struct Run {
    /// Seconds before the first fall.
    stood: f64,
    /// Most the skis pointed off the path, and the chest off the skis, degrees.
    skid: f64,
    twist: f64,
    /// Times the edges changed side by more than 3 degrees, less the number the
    /// stick asked for, per 10 s.
    wag: f64,
    /// Mean speed of the chest against the skis, degrees per second.
    swing: f64,
}

fn angle(a: DVec3, b: DVec3) -> f64 {
    let (a, b) = (a.with_y(0.0), b.with_y(0.0));
    a.cross(b).y.atan2(a.dot(b)).to_degrees()
}

fn run(world: &World, drop: usize, stick: Stick, setup: Setup) -> Run {
    let at = &world.drop_points()[drop];
    let spawn = Spawn {
        x: at.position.x,
        z: at.position.z,
        heading: at.facing.with_y(0.0).normalize_or(DVec3::Z),
        speed: 2.5,
    };
    let mut sim = Sim::with_tuning(world, spawn, setup, knobs::tuned());
    let mut r = Run::default();
    let (mut edged, mut asked, mut wags, mut last) = (0.0, 0.0, 0.0, None::<f64>);
    for i in 0..(SECONDS / TICK) as usize {
        let t = i as f64 * TICK;
        let steer = if t < 1.0 { 0.0 } else { stick(t) };
        sim.step(
            world,
            &InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default()),
        );
        let s = sim.snapshot();
        if s.mode != SkierMode::Skiing {
            break;
        }
        r.stood = t + TICK;
        if i % 10 != 0 {
            continue;
        }
        let skis = s.boots[0].forward() + s.boots[1].forward();
        let twist = angle(skis, s.upper.forward());
        r.twist = r.twist.max(twist.abs());
        if let Some(last) = last {
            r.swing += ((twist - last + 540.0).rem_euclid(360.0) - 180.0).abs();
        }
        last = Some(twist);
        if s.velocity.with_y(0.0).length() > 2.0 {
            r.skid = r.skid.max(angle(s.velocity, skis).abs());
        }
        let edge = sim.skier.control.sense.edge;
        let edge = (0.5 * (edge[0] + edge[1])).to_degrees();
        if edge.abs() > 3.0 && edge * edged <= 0.0 {
            wags += 1.0;
            edged = edge;
        }
        if steer != 0.0 && steer * asked <= 0.0 {
            wags -= 1.0;
            asked = steer;
        }
    }
    r.swing /= r.stood.max(1.0);
    r.wag = f64::max(wags, 0.0) * 10.0 / r.stood.max(1.0);
    r
}

fn main() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let cache = std::env::temp_dir().join(format!("firn-world-{DEFAULT_SEED}.bin"));
    let saved = std::fs::read(&cache)
        .ok()
        .and_then(|b| World::from_bytes(&b).ok());
    let mut world = saved.unwrap_or_else(|| {
        let world = World::generate(DEFAULT_SEED).expect("mountain");
        std::fs::write(&cache, world.to_bytes()).expect("save the mountain");
        world
    });
    let preset = &presets()[env("WEATHER").parse().unwrap_or(2)];
    world.apply_conditions(preset, &SnowTuning::default());
    let setup = preset.hours.last().map_or_else(Setup::default, |h| Setup {
        wind: DVec3::new(-h.wind_from.sin(), 0.0, h.wind_from.cos()) * h.wind.max(0.0),
        seed: preset.seed,
        ..Setup::default()
    });

    let only = env("ONLY");
    let drops: Vec<usize> = env("DROPS")
        .split(',')
        .filter_map(|d| d.parse::<usize>().ok()?.checked_sub(1))
        .collect();
    let jobs: Vec<(usize, &str, Stick)> = (0..world.drop_points().len())
        .filter(|d| drops.is_empty() || drops.contains(d))
        .flat_map(|d| PATTERNS.map(|(name, stick)| (d, name, stick)))
        .filter(|(_, name, _)| name.contains(&only))
        .collect();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let mut runs: Vec<(usize, Run)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((drop, _, stick)) = jobs.get(i) else {
                            return mine;
                        };
                        mine.push((i, run(&world, *drop, *stick, setup)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("run"))
            .collect()
    });
    runs.sort_by_key(|(i, _)| *i);

    let line = |name: &str, all: &[Run]| {
        let n = all.len() as f64;
        let mean = |f: fn(&Run) -> f64| all.iter().map(f).sum::<f64>() / n;
        println!(
            "{name:22} falls {:3}/{:<3} stood {:4.1} s  skid {:4.0}  chest off skis {:4.0}  chest swing {:4.0}/s  wags {:4.1}",
            all.iter().filter(|r| r.stood < SECONDS - 0.01).count(),
            all.len(),
            mean(|r| r.stood),
            mean(|r| r.skid),
            mean(|r| r.twist),
            mean(|r| r.swing),
            mean(|r| r.wag),
        );
    };
    let of = |keep: &dyn Fn(&(usize, &str, Stick)) -> bool| -> Vec<Run> {
        runs.iter()
            .filter(|(i, _)| keep(&jobs[*i]))
            .map(|(_, r)| *r)
            .collect()
    };
    if !env("ALL").is_empty() {
        for (i, r) in &runs {
            line(&format!("{} {}", jobs[*i].0 + 1, jobs[*i].1), &[*r]);
        }
    }
    for (name, _) in PATTERNS {
        let some = of(&|j| j.1 == name);
        if !some.is_empty() {
            line(name, &some);
        }
    }
    for (d, at) in world.drop_points().iter().enumerate() {
        let some = of(&|j| j.0 == d);
        if !some.is_empty() {
            line(&format!("{} {}", d + 1, at.name), &some);
        }
    }
    line("all", &of(&|_| true));
}
