//! Skis the real mountain with fixed stick patterns from every drop point and
//! scores what a player would see: `cargo run --release --example mountain`.
//! `PLACE` picks a mountain or park, `SET` changes gains, `WEATHER` picks a
//! preset, `WIND` scales its wind,
//! `DROPS=6` or `ONLY=hold` limits the runs, `ALL=1` prints each run, and
//! `TRACE=1` follows them. The start after the last one is the test hill.
//! `KEYS=file` skis recorded input instead: a run a line, in the form of the
//! run log's `input` column. `SECONDS` sets how long a run lasts, 15 if not set, and `SKI`
//! the skis, by name. `GO=1` holds the right trigger all the way, `POPS=1` pops once a
//! second.

#[path = "../../firn-sim/examples/knobs/mod.rs"]
mod knobs;
mod place;

use std::sync::atomic::{AtomicUsize, Ordering};

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::SkierMode;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::{Lane, TestHill};
use firn_sim::weather::presets;
use firn_world::World;
use glam::DVec3;

/// How long each run lasts.
fn seconds() -> f64 {
    let set = std::env::var("SECONDS").ok();
    set.and_then(|s| s.parse().ok()).unwrap_or(15.0)
}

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

/// The input of every tick of a run.
type Input = Vec<InputFrame>;

fn patterns() -> Vec<(String, Input)> {
    let ticks = (seconds() / TICK) as usize;
    let set = |name| std::env::var(name).is_ok();
    let (go, pops) = (f64::from(set("GO")), set("POPS"));
    let Ok(file) = std::env::var("KEYS") else {
        let frame = |stick: Stick, t: f64| {
            let steer = if t < 1.0 { 0.0 } else { stick(t) };
            // Crouched for the first half of every second and flicked up: a pop a second.
            let body = match t.fract() {
                _ if !pops => 0.0,
                0.0..0.5 => -1.0,
                0.5..0.6 => 1.0,
                _ => 0.0,
            };
            InputFrame::from_axes(steer, 0.0, go, 0.0, Buttons::default()).with_body(body, 0.0)
        };
        let all = PATTERNS.iter().map(|(name, stick)| {
            let input = (0..ticks).map(|i| frame(*stick, i as f64 * TICK));
            ((*name).to_string(), input.collect())
        });
        return all.collect();
    };
    let part = |part: &str| -> Option<(usize, InputFrame)> {
        let (n, axes) = part.split_once('*')?;
        let axes: Vec<i64> = axes.split('/').filter_map(|x| x.parse().ok()).collect();
        let frame = InputFrame {
            buttons: Buttons::default(),
            ..InputFrame::from_log(&axes)?
        };
        Some((n.parse().ok()?, frame))
    };
    let text = std::fs::read_to_string(&file).expect("recorded input");
    let runs = text.lines().enumerate().map(|(i, line)| {
        let mut input = Input::new();
        for (n, frame) in line.split(';').map(|p| part(p).expect("recorded input")) {
            input.extend(std::iter::repeat_n(frame, n));
        }
        input.resize(ticks, InputFrame::default());
        (format!("keys {i}"), input)
    });
    runs.collect()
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
    /// Seconds in the air, and speed at the fall, m/s.
    air: f64,
    speed: f64,
    /// How hard the load on the skis jumps about, over body weight, and how
    /// evenly it beats: 0 at random, 1 like a clock.
    hop: f64,
    beat: f64,
    /// How the skis shake, on firm and in soft snow: squares of yaw, pitch and
    /// edge angle about their own fifth of a second, degrees, and how many.
    shake: [[f64; 4]; 2],
    /// Means while skiing: speed, m/s, ski depth in the snow, m, the slope
    /// underfoot, degrees, and how far the path turned, degrees per second.
    pace: f64,
    sink: f64,
    slope: f64,
    turn: f64,
}

/// Adds up `Run::shake` from one ski's yaw, pitch and edge, 100 a second.
fn shake(sum: &mut [[f64; 4]; 2], ski: &[([f64; 3], bool)]) {
    const HALF: usize = 10;
    for (i, near) in ski.windows(2 * HALF + 1).enumerate() {
        let (now, soft) = ski[i + HALF];
        let row = &mut sum[usize::from(soft)];
        for j in 0..3 {
            let mean = near.iter().map(|n| n.0[j]).sum::<f64>() / near.len() as f64;
            row[j] += (now[j] - mean).powi(2);
        }
        row[3] += 1.0;
    }
}

/// `hop` and `beat` from the load over body weight, 100 a second.
fn rhythm(load: &[f64]) -> (f64, f64) {
    let slow = 15;
    let quick: Vec<f64> = (slow..load.len().saturating_sub(slow))
        .map(|i| {
            let around = &load[i - slow..=i + slow];
            load[i] - around.iter().sum::<f64>() / around.len() as f64
        })
        .collect();
    let power = quick.iter().map(|x| x * x).sum::<f64>() / quick.len().max(1) as f64;
    // The same again after 0.06 to 0.5 s, over two seconds at a time.
    let mut beats = Vec::new();
    for part in quick.as_chunks::<200>().0 {
        let own = part.iter().map(|x| x * x).sum::<f64>().max(1e-9);
        let again = |lag: usize| {
            let n = 200 - lag;
            (0..n).map(|i| part[i] * part[i + lag]).sum::<f64>() / own * 200.0 / n as f64
        };
        // Past the first dip, so that a slow wave does not count as itself.
        let dip = (2..50).find(|l| again(*l) < 0.0).unwrap_or(50);
        beats.push((dip..50).map(again).fold(0.0, f64::max));
    }
    let mean = beats.iter().sum::<f64>() / beats.len().max(1) as f64;
    (power.sqrt(), mean)
}

fn angle(a: DVec3, b: DVec3) -> f64 {
    let (a, b) = (a.with_y(0.0), b.with_y(0.0));
    a.cross(b).y.atan2(a.dot(b)).to_degrees()
}

/// One line on what the skier is doing and what the controller wants.
fn show(world: &dyn Terrain, sim: &Sim, t: f64, flex: f64) {
    let k = &sim.skier;
    let c = &k.control;
    let f = c.sense;
    let com = k.com();
    let n = world.surface(com.x, com.z).normal();
    let deg = f64::to_degrees;
    // Sideways push from the snow over the load, + right.
    let ski = |i: usize| &k.skis[i].report;
    let push = (ski(0).force + ski(1).force).dot(f.right) / (ski(0).load + ski(1).load).max(200.0);
    let down = DVec3::new(n.x, 0.0, n.z);
    println!(
        "t {t:5.2} v {:4.1} slope {:4.1} across {:4.0} | lean {:5.1}>{:5.1} edge {:5.1}>{:5.1} skid {:5.1} yaw {:5.2} chest {:4.0} | push {:5.2} | x {:5.2} z {:4.2} pitch {:4.0} | load {:5.0} {:5.0} sink {:.2} {:.2} grip {:.2} holds {:.2} slip {:4.1} {:?} {:.0} | flex {:.1} catch {:5.0} push {:5.0} stop {:4.1} effort {:.2} hip {:.2}{}",
        k.velocity().length(),
        deg(n.y.acos()),
        angle(down, f.heading),
        deg(f.lean),
        deg(c.lean),
        deg(0.5 * (f.edge[0] + f.edge[1])),
        deg(c.edge),
        deg(f.skid),
        f.yaw_rate,
        angle(f.heading, k.upper.pose.forward()),
        push,
        f.offset.y,
        f.offset.z,
        deg(k.upper.pose.up().dot(f.heading).asin()),
        k.skis[0].report.load,
        k.skis[1].report.load,
        k.skis[0].report.depth_mid,
        k.skis[1].report.depth_mid,
        f.grip,
        (ski(0).side_limit + ski(1).side_limit) / (ski(0).load + ski(1).load).max(200.0),
        ski(0).slip_speed,
        world.appearance(com.x, com.z).dominant(),
        world.appearance(com.x, com.z).density,
        flex,
        k.outside.hand.catch.dot(f.right),
        k.outside.hand.push.dot(f.right),
        k.outside.hand.guide.length(),
        c.effort,
        k.pelvis.pose.p.y - world.height(k.pelvis.pose.p.x, k.pelvis.pose.p.z),
        if sim.fall().is_some() { " FALL" } else { "" },
    );
}

fn run(world: &World, drop: usize, input: &[InputFrame], setup: Setup) -> Run {
    let Some(at) = world.drop_points().get(drop) else {
        // Where the game starts on it.
        let spawn = Spawn {
            x: Lane::Groomed.centre(),
            z: 35.0,
            heading: DVec3::Z,
            speed: 3.0,
        };
        return ski(&TestHill::default(), spawn, input, setup);
    };
    let spawn = Spawn {
        x: at.position.x,
        z: at.position.z,
        heading: at.facing.with_y(0.0).normalize_or(DVec3::Z),
        speed: 2.5,
    };
    ski(world, spawn, input, setup)
}

fn ski(world: &dyn Terrain, spawn: Spawn, input: &[InputFrame], setup: Setup) -> Run {
    let mut sim = Sim::with_tuning(world, spawn, setup, knobs::tuned());
    let trace = std::env::var("TRACE").is_ok();
    let why = std::env::var("WHY").is_ok();
    // The last 1.2 s: steer, both triggers, lean, wanted lean, load, grounded.
    let mut before = std::collections::VecDeque::new();
    let mut r = Run::default();
    let (mut edged, mut asked, mut wags, mut last) = (0.0, 0.0, 0.0, None::<f64>);
    let (mut load, mut loads) = (1.0, Vec::new());
    let (mut seen, mut path) = (0.0, None::<DVec3>);
    let mut skis: [Vec<([f64; 3], bool)>; 2] = Default::default();
    for (i, frame) in input.iter().enumerate() {
        let t = i as f64 * TICK;
        let steer = frame.steer();
        let at = sim.skier.com();
        if !world.bounds().contains(at.x, at.z) {
            // Skiing off the edge of the map is not a fall.
            r.stood = input.len() as f64 * TICK;
            break;
        }
        sim.step(world, frame);
        let s = sim.snapshot();
        let k = &sim.skier;
        let now = k.skis.iter().map(|s| s.report.load).sum::<f64>() / (k.mass() * 9.81);
        load += (now - load) * 0.1;
        if i % 10 == 0 && t > 1.0 {
            loads.push(load);
        }
        if trace && i % 100 == 0 || sim.fall().is_some() && trace {
            show(world, &sim, t, frame.slow());
        }
        if why && i % 10 == 0 {
            let f = &k.control.sense;
            let deg = f64::to_degrees;
            before.push_back([
                steer,
                frame.go(),
                frame.slow(),
                deg(f.lean),
                deg(k.control.lean),
                now,
                deg(f.skid),
                f.deep,
                f.soft,
                k.velocity().length(),
            ]);
            if before.len() > 120 {
                before.pop_front();
            }
        }
        // Being in the air is not a fall.
        if sim.fall().is_some() {
            if why {
                let n = before.len() as f64;
                let mean = |j: usize| before.iter().map(|b| b[j]).sum::<f64>() / n;
                let last = before[before.len() - 1];
                let light = before.iter().filter(|b| b[5] < 0.1).count();
                let heavy = before.iter().map(|b| b[5]).fold(0.0, f64::max);
                let off = sim.fall().is_some_and(|f| f.attached() != [true; 2]);
                let at = k.com();
                let mut near = f64::MAX;
                world.obstacles(at.x, at.z, 9.0, &mut |o| {
                    let gap = (at.x - o.position.x).hypot(at.z - o.position.z) - o.radius;
                    near = near.min(gap);
                });
                let near = if near < 9.0 {
                    format!(" next to something {near:.1} m")
                } else {
                    String::new()
                };
                println!(
                    "why t {t:5.1} v {:4.1} steer {:5.2} right {:4.2} left {:4.2} lean {:4.0}>{:4.0} skid {:4.0} deep {:.2} soft {:.2} air {:4.2} s hit {heavy:4.1} g ski off {off} at {:.0}, {:.0}{near}",
                    last[9],
                    mean(0),
                    mean(1),
                    mean(2),
                    last[3],
                    last[4],
                    last[6],
                    last[7],
                    last[8],
                    light as f64 / 100.0,
                    at.x,
                    at.z,
                );
            }
            r.speed = s.velocity.length();
            break;
        }
        r.stood = t + TICK;
        if s.mode != SkierMode::Skiing {
            r.air += TICK;
            last = None;
            continue;
        }
        if i % 10 != 0 {
            continue;
        }
        if s.velocity.length() > 4.0 {
            for (i, seen) in skis.iter_mut().enumerate() {
                let f = s.boots[i].forward();
                let mut yaw = f.x.atan2(f.z).to_degrees();
                if let Some(([before, ..], _)) = seen.last() {
                    yaw = before + (yaw - before + 540.0).rem_euclid(360.0) - 180.0;
                }
                let pitch = f.y.asin().to_degrees();
                let edge = sim.skier.control.sense.edge[i].to_degrees();
                let soft = sim.skier.skis[i].report.depth_mid > 0.05;
                seen.push(([yaw, pitch, edge], soft));
            }
        }
        seen += 1.0;
        r.pace += s.velocity.length();
        r.sink += 0.5 * (s.skis[0].sinkage + s.skis[1].sinkage);
        let ground = world.surface(s.com.x, s.com.z).normal();
        r.slope += ground.y.clamp(-1.0, 1.0).acos().to_degrees();
        if let Some(path) = path {
            r.turn += angle(path, s.velocity).abs();
        }
        path = Some(s.velocity);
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
    let seen = f64::max(seen, 1.0);
    for mean in [&mut r.pace, &mut r.sink, &mut r.slope] {
        *mean /= seen;
    }
    r.turn /= seen * 10.0 * TICK;
    (r.hop, r.beat) = rhythm(&loads);
    skis.iter().for_each(|ski| shake(&mut r.shake, ski));
    r.wag = f64::max(wags, 0.0) * 10.0 / r.stood.max(1.0);
    r
}

fn main() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let mut world = World::build(place::place()).expect("mountain");
    let preset = &presets()[env("WEATHER").parse().unwrap_or(2)];
    world.apply_conditions(preset, &SnowTuning::default());
    let setup = preset.hours.last().map_or_else(Setup::default, |h| Setup {
        wind: DVec3::new(-h.wind_from.sin(), 0.0, h.wind_from.cos()) * h.wind.max(0.0),
        seed: preset.seed,
        ..Setup::default()
    });
    let ski = env("SKI").to_lowercase();
    let ski = SkiPreset::ALL
        .into_iter()
        .find(|p| p.name().to_lowercase() == ski);
    let setup = Setup {
        ski: ski.unwrap_or_default(),
        wind: setup.wind * env("WIND").parse().unwrap_or(1.0),
        ..setup
    };

    let only = env("ONLY");
    let drops: Vec<usize> = env("DROPS")
        .split(',')
        .filter_map(|d| d.parse::<usize>().ok()?.checked_sub(1))
        .collect();
    let patterns = patterns();
    let jobs: Vec<(usize, &str, &[InputFrame])> = (0..=world.drop_points().len())
        .filter(|d| drops.is_empty() || drops.contains(d))
        .flat_map(|d| {
            patterns
                .iter()
                .map(move |(name, input)| (d, name.as_str(), &input[..]))
        })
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
                        let Some((drop, _, input)) = jobs.get(i) else {
                            return mine;
                        };
                        mine.push((i, run(&world, *drop, input, setup)));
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
        let shake = |soft: usize| {
            let sum = |j: usize| all.iter().map(|r| r.shake[soft][j]).sum::<f64>();
            let rms = |j: usize| (sum(j) / sum(3).max(1.0)).sqrt();
            format!("{:4.2} {:4.2} {:4.2}", rms(0), rms(1), rms(2))
        };
        println!(
            "{name:22} falls {:3}/{:<3} stood {:4.1} s  skid {:4.0}  chest off skis {:4.0}  chest swing {:4.0}/s  wags {:4.1}  air {:4.1} s  at {:2.0} m/s  hop {:4.2}  beat {:4.2}  shake firm {}  soft {}  pace {:4.1}  sink {:4.2}  slope {:2.0}  turn {:3.0}/s",
            all.iter().filter(|r| r.stood < seconds() - 0.01).count(),
            all.len(),
            mean(|r| r.stood),
            mean(|r| r.skid),
            mean(|r| r.twist),
            mean(|r| r.swing),
            mean(|r| r.wag),
            mean(|r| r.air),
            mean(|r| r.speed),
            mean(|r| r.hop),
            mean(|r| r.beat),
            shake(0),
            shake(1),
            mean(|r| r.pace),
            mean(|r| r.sink),
            mean(|r| r.slope),
            mean(|r| r.turn),
        );
    };
    let of = |keep: &dyn Fn(&(usize, &str, &[InputFrame])) -> bool| -> Vec<Run> {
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
    for (name, _) in &patterns {
        let some = of(&|j| j.1 == name);
        if !some.is_empty() {
            line(name, &some);
        }
    }
    let names = world.drop_points().iter().map(|at| at.name.as_str());
    for (d, name) in names.chain(["Test hill"]).enumerate() {
        let some = of(&|j| j.0 == d);
        if !some.is_empty() {
            line(&format!("{} {name}", d + 1), &some);
        }
    }
    line("all", &of(&|_| true));
}
