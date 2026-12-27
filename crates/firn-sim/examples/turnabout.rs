//! How often the key for switch ends in a fall on uneven snow: speeds, snows and slopes,
//! straight, across the hill and out of a turn, and the way back. Next to it stands the
//! same ride without the key.
//!
//!     cargo run --release -p firn-sim --example turnabout [each]
//!
//! `BUMPS` is how high the ground rolls, as a share of the usual 0.12 m.
use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snow::{ContactProfile, SnowPreset, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, SurfacePoint, Terrain};
use firn_sim::test_hill::Plane;
use std::sync::atomic::{AtomicUsize, Ordering};

#[allow(dead_code)]
mod knobs;

const SPEEDS: [f64; 5] = [5.0, 10.0, 15.0, 20.0, 25.0];
const SLOPES: [f64; 3] = [14.0, 21.0, 28.0];
const SKIS: [SkiPreset; 2] = [SkiPreset::Compact, SkiPreset::Carver];
/// Starts far enough apart to meet other bumps, m.
const PLACES: [f64; 3] = [0.0, 291.0, 573.0];
const SNOWS: [(&str, SnowPreset); 4] = [
    ("piste", SnowPreset::FirmGroomed),
    ("wind-packed", SnowPreset::WindPacked),
    ("settled powder", SnowPreset::SettledPowder),
    ("cold powder", SnowPreset::ColdPowder),
];

/// What the thumb does before the key and from then on, and how far across the hill the
/// skis point at the start, degrees.
#[derive(Clone, Copy, PartialEq)]
struct Way {
    name: &'static str,
    before: f64,
    after: f64,
    across: f64,
}

const fn way(name: &'static str, before: f64, after: f64, across: f64) -> Way {
    Way {
        name,
        before,
        after,
        across,
    }
}

const WAYS: [Way; 7] = [
    way("straight", 0.0, 0.0, 0.0),
    way("straight, steering", 0.0, 0.6, 0.0),
    way("across the hill", 0.0, 0.0, 60.0),
    way("half turn, let go", 0.5, 0.0, 0.0),
    way("turn, let go", 1.0, 0.0, 0.0),
    way("turn, held on", 1.0, 1.0, 0.0),
    way("turn, other way", 1.0, -1.0, 0.0),
];

/// A slope that rolls: waves of 7 to 23 m that run in different directions.
struct Rolling {
    plane: Plane,
    high: f64,
}

impl Terrain for Rolling {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut p = self.plane.surface(x, z);
        for (long, turn, share) in [
            (23.0, 0.2, 1.0),
            (13.0, 1.1, 0.5),
            (9.5, -0.6, 0.3),
            (7.0, 0.1, 0.2),
        ] {
            let k = std::f64::consts::TAU / long;
            let (kx, kz) = (k * f64::sin(turn), k * f64::cos(turn));
            let (sin, cos) = (kx * x + kz * z).sin_cos();
            let high = self.high * share;
            p.height += high * sin;
            p.dhdx += high * kx * cos;
            p.dhdz += high * kz * cos;
        }
        p
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.plane.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.plane.appearance(x, z)
    }
    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.plane.bounds()
    }
}

#[derive(Default)]
struct Count {
    tries: usize,
    falls: usize,
    stayed: usize,
    /// Without the key.
    plain: usize,
}

/// Rides on for `ticks`, and says when the skier fell, s. The key is held for the first
/// 60 ms.
fn go(sim: &mut Sim, hill: &Rolling, stick: f64, key: bool, ticks: usize) -> Option<f64> {
    for i in 0..ticks {
        let keys = if key && i < 60 {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        sim.step(hill, &InputFrame::from_axes(stick, 0.0, 0.0, 0.0, keys));
        if sim.fall().is_some() {
            return Some(i as f64 / 1000.0);
        }
    }
    None
}

/// Seconds after the key at which the skier fell, whether the skis came round, and
/// whether the same skier falls without it. Nothing, if they fall before.
fn try_it(
    hill: &Rolling,
    setup: &Setup,
    tune: &SkierTuning,
    (speed, x, way, back): (f64, f64, Way, bool),
) -> Option<(Option<f64>, bool, bool)> {
    let across = way.across.to_radians();
    let spawn = Spawn {
        x,
        z: x,
        speed,
        heading: DVec3::new(across.sin(), 0.0, across.cos()),
    };
    let ride = |key: bool| {
        let mut sim = Sim::with_tuning(hill, spawn, *setup, tune.clone());
        go(&mut sim, hill, 0.0, false, 300);
        if back && go(&mut sim, hill, 0.0, true, 1500).is_some() {
            return None;
        }
        if back != sim.skier.tricks.in_switch()
            || go(&mut sim, hill, way.before, false, 900).is_some()
        {
            return None;
        }
        let was = sim.skier.tricks.in_switch();
        let fell = go(&mut sim, hill, way.after, key, 400)
            .or_else(|| go(&mut sim, hill, 0.0, false, 1800).map(|t| t + 0.4));
        Some((fell, sim.skier.tricks.in_switch() != was))
    };
    let (fell, round) = ride(true)?;
    Some((fell, round, ride(false)?.0.is_some()))
}

fn main() {
    let each = std::env::args().any(|a| a == "each");
    let tune = knobs::tuned();
    let bumps = std::env::var("BUMPS").ok().and_then(|v| v.parse().ok());
    let high = 0.12 * bumps.unwrap_or(1.0);
    let rows: Vec<_> = [false, true]
        .into_iter()
        .flat_map(|back| {
            SNOWS
                .into_iter()
                .flat_map(move |snow| WAYS.map(|way| (back, snow, way)))
        })
        .collect();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = vec![];
        while let Some(row) = rows.get(next.fetch_add(1, Ordering::Relaxed)) {
            done.push((*row, line(*row, &tune, high, each)));
        }
        done
    };
    let threads = std::env::var("THREADS").ok().and_then(|v| v.parse().ok());
    let mut lines: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads.unwrap_or(6))
            .map(|_| scope.spawn(work))
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    lines.sort_by_key(|(row, _)| rows.iter().position(|r| r == row));
    println!("with the key: falls / tries, skis not round, and falls without it");
    println!("{:41} at {SPEEDS:?} m/s", "");
    let mut sums: [Count; 2] = Default::default();
    for ((back, ..), (line, count)) in lines {
        println!("{} {line}", if back { "back" } else { "into" });
        let sum = &mut sums[usize::from(back)];
        sum.tries += count.tries;
        sum.falls += count.falls;
        sum.stayed += count.stayed;
        sum.plain += count.plain;
    }
    for (name, c) in ["into", "back"].into_iter().zip(sums) {
        let Count {
            tries,
            falls,
            stayed,
            plain,
        } = c;
        println!("{name}: {falls} falls of {tries}, {stayed} not round, {plain} without the key");
    }
}

fn line(
    (back, (snow, preset), way): (bool, (&str, SnowPreset), Way),
    tune: &SkierTuning,
    high: f64,
    each: bool,
) -> (String, Count) {
    let mut row = format!("{snow:15} {:19}", way.name);
    let mut falls = String::new();
    let mut sum = Count::default();
    for speed in SPEEDS {
        let mut count = Count::default();
        for slope in SLOPES {
            let plane = Plane::preset(slope, preset);
            let hill = Rolling { plane, high };
            for ski in SKIS {
                let setup = Setup {
                    ski,
                    ..Default::default()
                };
                for x in PLACES {
                    let ride = (speed, x, way, back);
                    let Some((fell, round, plain)) = try_it(&hill, &setup, tune, ride) else {
                        continue;
                    };
                    count.tries += 1;
                    count.falls += usize::from(fell.is_some());
                    count.stayed += usize::from(!round && fell.is_none());
                    count.plain += usize::from(plain);
                    if let (true, Some(t)) = (each, fell) {
                        falls += &format!(
                            "\n    {speed} m/s, {slope} degrees, {ski:?}, at {x}: fell after {t:.2} s"
                        );
                    }
                }
            }
        }
        row += &format!(
            " | {:2}/{:2} {:2} {:2}",
            count.falls, count.tries, count.stayed, count.plain
        );
        sum.tries += count.tries;
        sum.falls += count.falls;
        sum.stayed += count.stayed;
        sum.plain += count.plain;
    }
    (row + &falls, sum)
}
