//! Lets robots race on every course and tells how it went:
//! `cargo run --release -p firn-world --example course`.
//! First a player with full stick who reacts late, then robots with a steady hand.
//! `PLACE=alderhorn` or `PLACE=file` reads another place, `COURSE=1` races on one course only,
//! `WEATHER=2` takes the snow of another weather and `SKI=powder` other skis.
//! `RUNS=20` sets how often the player skis it, `ROOM=1.4` how much room they leave
//! beside a pole, and `ROBOTS=0` leaves the robots out. `GATES=1` prints every gate
//! and `THREADS=2` keeps to two cores.

use std::sync::Arc;

use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_world::course::Course;
use firn_world::course::player::Player;
use firn_world::course::racer::{Racer, Told};
use firn_world::park::trial::share;
use firn_world::{Mountain, World, mountain};

/// Ten runs of one good skier who pushes all the way. The line wanders by up to
/// 0.35 m, each time in other places.
fn ten_runs(world: &World, course: &Course, ski: SkiPreset) {
    let robots: Vec<_> = (0..10)
        .map(|i| Racer {
            ski,
            lead: 1.0,
            wide: 1.1,
            wander: (0.35, 0.63 * f64::from(i)),
            ..Racer::default()
        })
        .collect();
    let told = share(&robots, |r| r.ski(world, course));
    let times: Vec<f64> = told.iter().filter_map(|t| t.time).collect();
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let off = times.iter().map(|t| (t - mean).powi(2)).sum::<f64>();
    let missed: Vec<_> = told.iter().map(|t| &t.missed).collect();
    println!(
        "  ten runs: {times:.2?}, mean {mean:.2} s, standard deviation {:.2} s, missed {missed:?}",
        (off / (times.len() - 1) as f64).sqrt()
    );
}

fn set<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// Many runs of a person with a pad.
fn players(world: &World, course: &Course, ski: SkiPreset, runs: u64) {
    let all: Vec<_> = (0..runs)
        .map(|run| Player {
            ski,
            run,
            room: set("ROOM").unwrap_or(Player::default().room),
            ..Player::default()
        })
        .collect();
    let told = share(&all, |p| p.ski(world, course));
    let mut times: Vec<f64> = told.iter().filter_map(|t| t.time).collect();
    times.sort_by(f64::total_cmp);
    let clean = (told.iter()).filter(|t| t.time.is_some() && t.missed.is_empty());
    let n = times.len().max(1) as f64;
    let mean = times.iter().sum::<f64>() / n;
    let off = times.iter().map(|t| (t - mean).powi(2)).sum::<f64>();
    let share_of = |f: &dyn Fn(&Told) -> f64| told.iter().map(f).sum::<f64>() / runs as f64;
    println!(
        "  a player with full stick, {:?} s late, go {:.0}%: {} of {runs} finish, {} clean, {:.1} missed a run",
        Player::default().react,
        Player::default().go * 100.0,
        times.len(),
        clean.count(),
        share_of(&|t| t.missed.len() as f64),
    );
    println!(
        "    {:.1} to {:.1} s, middle {:.1}, mean {mean:.1}, standard deviation {:.1}; stick full {:.0}%",
        times.first().unwrap_or(&f64::NAN),
        times.last().unwrap_or(&f64::NAN),
        times.get(times.len() / 2).unwrap_or(&f64::NAN),
        (off / (n - 1.0)).sqrt(),
        share_of(&|t| t.full) * 100.0,
    );
    let mut missed = vec![0; course.gates.len()];
    (told.iter().flat_map(|t| &t.missed)).for_each(|&n| missed[n - 1] += 1);
    let fell: Vec<_> = told
        .iter()
        .filter_map(|t| t.fell)
        .map(|s| s as i32)
        .collect();
    println!("    missed at each gate {missed:?}, fell at {fell:?} m");
    let speeds: Vec<_> = (0..course.gates.len())
        .map(|i| {
            let all: Vec<f64> = told
                .iter()
                .filter_map(|t| t.speeds.get(i))
                .copied()
                .collect();
            (all.iter().sum::<f64>() / all.len().max(1) as f64 * 3.6) as i32
        })
        .collect();
    println!("    km/h at each gate {speeds:?}");
}

fn main() {
    let place = match set::<String>("PLACE") {
        Some(file) => {
            if let Some(place) = mountain(&file) {
                place.clone()
            } else {
                let text = std::fs::read_to_string(&file).expect("a place file");
                Arc::new(Mountain::parse("clatter", &text, &[]).expect("a place"))
            }
        }
        None => mountain("clatter").expect("a race hill").clone(),
    };
    let mut world = World::build(&place).expect("a world");
    if let Some(n) = set::<usize>("WEATHER") {
        let weather = &firn_sim::weather::presets()[n];
        println!("Weather: {}", weather.name);
        world.apply_conditions(weather, &SnowTuning::default());
    }
    let ski = match set::<String>("SKI").as_deref() {
        Some("carver") => SkiPreset::Carver,
        Some("powder") => SkiPreset::Powder,
        _ => SkiPreset::AllMountain,
    };
    let only: Option<usize> = set("COURSE");
    for (i, course) in place.courses.iter().enumerate() {
        if only.is_some_and(|n| n != i + 1) {
            continue;
        }
        let height = |s: f64| {
            let (x, z) = course.way.at(s, 0.0);
            world.height(x, z)
        };
        let fall = height(course.start) - height(course.finish);
        println!(
            "{}: {} gates, {:.0} m, {fall:.0} m of height",
            course.name,
            course.gates.len(),
            course.finish - course.start
        );
        let runs = set("RUNS").unwrap_or(50);
        players(&world, course, ski, runs);
        if set::<u8>("ROBOTS") == Some(0) {
            continue;
        }
        ten_runs(&world, course, ski);
        let mut robots = Vec::new();
        for go in [60.0, 16.0, 14.0, 0.0] {
            for lead in [0.8, 1.0, 1.2, 1.4] {
                for gain in [2.0, 4.0, 8.0] {
                    for wide in [1.0, 1.4, 1.8] {
                        robots.push(Racer {
                            ski,
                            lead,
                            gain,
                            wide,
                            go,
                            ..Racer::default()
                        });
                    }
                }
            }
        }
        let told = share(&robots, |r| r.ski(&world, course));
        let mut rows: Vec<(&Racer, &Told)> = robots.iter().zip(&told).collect();
        rows.sort_by(|a, b| {
            let time = |t: &Told| t.time.unwrap_or(999.0);
            let misses = |t: &Told| t.missed.len();
            (misses(a.1).cmp(&misses(b.1))).then(time(a.1).total_cmp(&time(b.1)))
        });
        let clean = |t: &&(&Racer, &Told)| t.1.missed.is_empty() && t.1.time.is_some();
        println!(
            "  {} of {} robots clean, {} fell",
            rows.iter().filter(clean).count(),
            rows.len(),
            rows.iter().filter(|t| t.1.fell.is_some()).count()
        );
        for (r, t) in rows.iter().take(8) {
            println!(
                "  go below {:.0} m/s, lead {:.2} gain {:.0} wide {:.2}: {:6.2} s, missed {:?}, at {:?}",
                r.go,
                r.lead,
                r.gain,
                r.wide,
                t.time.unwrap_or(f64::NAN),
                t.missed,
                t.race
                    .splits
                    .iter()
                    .map(|s| (s * 100.0).round() / 100.0)
                    .collect::<Vec<_>>(),
            );
        }
        let mut missed = vec![0; course.gates.len()];
        told.iter()
            .flat_map(|t| &t.missed)
            .for_each(|&n| missed[n - 1] += 1);
        println!("  robots that missed each gate: {missed:?}");
        if set::<u8>("GATES").is_some() {
            let best = rows[0].1;
            for (i, g) in course.gates.iter().enumerate() {
                println!(
                    "  {:2} at {:4.0}, {:5.1} left: {:4.1} m/s, {:4.1} m from the pole",
                    i + 1,
                    g.at,
                    g.side[0],
                    best.speeds.get(i).copied().unwrap_or(f64::NAN),
                    best.room[i]
                );
            }
        }
    }
}
