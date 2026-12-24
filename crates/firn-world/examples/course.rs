//! Lets robots race on every course and tells how it went:
//! `cargo run --release -p firn-world --example course`.
//! `PLACE=file` reads another place, `COURSE=1` races on one course only,
//! `SKI=powder` changes the skis, `GATES=1` prints every gate and `THREADS=2` keeps
//! to two cores.

use std::sync::Arc;

use firn_sim::ski::SkiPreset;
use firn_sim::terrain::Terrain;
use firn_world::course::Course;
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

fn main() {
    let set = |name: &str| std::env::var(name).ok();
    let place = match set("PLACE") {
        Some(file) => {
            let text = std::fs::read_to_string(&file).expect("a place file");
            Arc::new(Mountain::parse("clatter", &text, &[]).expect("a place"))
        }
        None => mountain("clatter").expect("a race hill").clone(),
    };
    let world = World::build(&place).expect("a world");
    let ski = match set("SKI").as_deref() {
        Some("carver") => SkiPreset::Carver,
        Some("powder") => SkiPreset::Powder,
        _ => SkiPreset::AllMountain,
    };
    let only: Option<usize> = set("COURSE").and_then(|v| v.parse().ok());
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
        ten_runs(&world, course, ski);
        let mut robots = Vec::new();
        for go in [60.0, 0.0] {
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
                "  go {} lead {:.2} gain {:.0} wide {:.2}: {:6.2} s, missed {:?}, at {:?}",
                r.go > 0.0,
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
        if set("GATES").is_some() {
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
