//! Laps of a pipe with robots that press keys the way the player does, late and not
//! always at the right moment: `cargo run --release -p firn-world --example laps`.
//! `RIDES` sets how many robots, `WEATHER` and `SKI` the conditions, `ALL=1` prints every ride and `SHOW=seed` every hit of one.
//! `TRACE` prints every so many ticks of it, after `FROM` seconds.
//! `SET` changes the tuning.
use std::sync::atomic::{AtomicU64, Ordering};

use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Sim};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::Snapshot;
use firn_sim::terrain::Terrain;
use firn_sim::walls::{Habits, Player, Ride, line, ride_with};
use firn_sim::weather::presets;
use firn_world::rehearsal;

#[allow(dead_code)]
#[path = "../../firn-sim/examples/knobs/mod.rs"]
mod knobs;
mod place;

/// How fast they come into the pipe, m/s.
const SPEED: f64 = 8.3;

fn number(name: &str, usual: f64) -> f64 {
    std::env::var(name).map_or(usual, |v| v.parse().expect("a number"))
}

/// `GO`, `EARLY` and `LOOSE` change how the robots play.
fn habits(seed: u64) -> Habits {
    let usual = Habits::default();
    Habits {
        seed,
        go: number("GO", usual.go),
        early: number("EARLY", usual.early),
        loose: number("LOOSE", usual.loose),
        ..usual
    }
}

struct Tally(Vec<f64>);

impl Tally {
    fn mean(&self) -> f64 {
        self.0.iter().sum::<f64>() / self.0.len().max(1) as f64
    }
    fn say(&self, name: &str) {
        let mut v = self.0.clone();
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v.get(((v.len().max(1) - 1) as f64 * q).round() as usize);
        let [low, mid, high] = [0.1, 0.5, 0.9].map(|q| at(q).copied().unwrap_or(f64::NAN));
        println!(
            "{name:38} mean {:5.2}  low {low:5.2}  middle {mid:5.2}  high {high:5.2}  of {}",
            self.mean(),
            v.len()
        );
    }
}

fn main() {
    let world = rehearsal::world(&presets()[number("WEATHER", 2.0) as usize]);
    let ski = match std::env::var("SKI").as_deref() {
        Ok("carver") => SkiPreset::Carver,
        Ok("all") => SkiPreset::AllMountain,
        _ => SkiPreset::Powder,
    };
    let setup = Setup {
        ski,
        ..Setup::default()
    };
    let lap = |mut press: Box<dyn FnMut(&Snapshot, &dyn Terrain) -> InputFrame>, speed: f64| {
        let sim = Sim::with_tuning(
            &world,
            place::spillway(&world, speed),
            setup,
            knobs::tuned(),
        );
        let (every, from) = (number("TRACE", 0.0) as u64, number("FROM", 0.0));
        ride_with(&world, sim, &mut press, 90.0, true, |sim, i| {
            let s = sim.snapshot();
            if every > 0 && s.tick % every == 0 && s.time >= from {
                match line(sim, i, &world) {
                    Some(line) => println!("{line}"),
                    None => println!(
                        "{:6.2} {:.1} m/s at {:.1?} {:?} {}",
                        s.time,
                        s.velocity.length(),
                        s.com.to_array(),
                        s.mode,
                        s.skis[0].load as i32
                    ),
                }
            }
        })
    };
    if let Ok(seed) = std::env::var("SHOW") {
        let seed = seed.parse().unwrap();
        let mut player = Player::new(habits(seed));
        tell(&lap(Box::new(move |s, t| player.press(s, t)), SPEED));
        return;
    }
    let rides = number("RIDES", 40.0) as u64;
    let next = AtomicU64::new(0);
    let mut all: Vec<(u64, Ride)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..number("THREADS", 2.0) as usize)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let seed = next.fetch_add(1, Ordering::Relaxed);
                        if seed >= rides {
                            return mine;
                        }
                        let mut player = Player::new(habits(seed));
                        let press = move |s: &Snapshot, t: &dyn Terrain| player.press(s, t);
                        mine.push((seed, lap(Box::new(press), SPEED)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    all.sort_by_key(|r| r.0);
    let mut fell = 0;
    let (mut airs, mut over, mut long, mut first, mut foot) =
        (vec![], vec![], vec![], vec![], vec![]);
    let (mut gaps, mut rest) = (vec![], vec![]);
    for (seed, r) in &all {
        let flights: Vec<_> = r.airs().collect();
        fell += u32::from(r.fall.is_some());
        airs.push(flights.len() as f64);
        over.extend(flights.iter().map(|h| h.over));
        foot.extend(flights.iter().map(|h| h.speed[0]));
        if let (Some(a), Some(b)) = (flights.first(), flights.last()) {
            long.push(b.time - a.time);
            first.push(a.time);
            if r.fall.is_none() {
                rest.push(r.time - b.time);
            }
        }
        let times = flights.iter().map(|h| h.time);
        gaps.extend(times.clone().zip(times.skip(1)).map(|(a, b)| b - a));
        if number("ALL", 0.0) > 0.0 || r.fall.is_some() {
            println!(
                "{seed:3}: {} airs of {} hits, {:.0} m, {:.1} s{}",
                flights.len(),
                r.hits.len(),
                r.reached,
                r.time,
                r.fall.as_ref().map_or(String::new(), |(t, why)| format!(
                    ", BAIL at {t:.1} s: {why}"
                ))
            );
        }
    }
    println!("{} of {rides} without a bail", rides - u64::from(fell));
    Tally(airs).say("airs in a run");
    Tally(over).say("height over the lip, m");
    Tally(foot).say("speed at the foot before an air, m/s");
    Tally(first).say("first air after, s");
    Tally(gaps).say("from one air to the next, s");
    Tally(long).say("first to last air, s");
    Tally(rest).say("last air until standing, s");
}

fn tell(r: &Ride) {
    for h in &r.hits {
        println!("{h}");
    }
    println!(
        "{} airs of {} hits, end of the pipe {:.1?}, over after {:.1} s at {:.1} m/s, {:?}",
        r.airs().count(),
        r.hits.len(),
        r.done,
        r.time,
        r.speed,
        r.fall
    );
}
