//! Skis every part of the terrain park at a range of speeds and with small
//! steering mistakes, and tells how it went:
//! `cargo run --release -p firn-world --example park`.
//! `LANE=2` skis one lane, `ALL=1` prints every try, `PLAN=1` only the shapes,
//! `PARK=file` reads another park, and `SKI=powder` changes the skis.

use std::sync::Arc;

use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::weather::presets;
use firn_world::leaps::Way;
use firn_world::park::Track;
use firn_world::park::line::{Feature, Sort};
use firn_world::park::trial::{Entry, Lap, Told, attempt, lap, share};
use firn_world::{Mountain, World, mountain};

fn main() {
    let set = |name: &str| std::env::var(name).ok();
    let number = |name: &str| set(name).and_then(|v| v.parse::<usize>().ok());
    let place = match set("PARK") {
        Some(file) => {
            let text = std::fs::read_to_string(&file).expect("a park file");
            Arc::new(Mountain::parse("park", &text, &[]).expect("a park"))
        }
        None => mountain("park").expect("a park").clone(),
    };
    let started = std::time::Instant::now();
    let mut world = World::build(&place).expect("a world");
    let weather = number("WEATHER").unwrap_or(0);
    world.apply_conditions(&presets()[weather], &SnowTuning::default());
    eprintln!("built in {:.2} s", started.elapsed().as_secs_f64());
    let park = world.park().expect("lanes");
    let only = number("LANE");
    let ski = match set("SKI").as_deref() {
        Some("carver") => SkiPreset::Carver,
        Some("powder") => SkiPreset::Powder,
        _ => SkiPreset::AllMountain,
    };
    let lanes = || {
        let all = park.tracks().iter().enumerate();
        all.filter(|(i, _)| only.is_none_or(|l| l == i + 1))
    };
    for (i, track) in lanes() {
        let last = track.features().last().map_or(0.0, |f| f.end);
        println!(
            "{} {}: {last:.0} m long, {:.0} m wide, {:.0} m to the edge",
            i + 1,
            track.plan.name,
            2.0 * track.plan.half,
            place.size as f64 - last
        );
        let height = |t: i32| world.height(track.plan.x, f64::from(t) * 50.) - place.heights.1;
        let heights: Vec<f64> = (0..=place.size as i32 / 50).map(height).collect();
        println!("    x {:.0}, heights {heights:.0?}", track.plan.x);
        for f in track.features() {
            println!("    {}", plan(f, track.fast(f.at)));
        }
    }
    for (i, (bank, z)) in park.banks().iter().enumerate() {
        println!(
            "bank between {} and {}: {bank:.1} degrees at {z:.0} m",
            i + 1,
            i + 2
        );
    }
    if set("PLAN").is_some() {
        return;
    }
    let jobs: Vec<(&Track, usize, Entry)> = lanes()
        .flat_map(|(_, t)| (0..t.features().len()).map(move |f| (t, f)))
        .flat_map(|(t, f)| {
            let tries = Entry::all().into_iter();
            tries.map(move |e| (t, f, Entry { ski, ..e }))
        })
        .collect();
    let told = share(&jobs, |(track, f, entry)| attempt(&world, track, *f, entry));
    println!("\n{HEAD}");
    let mut falls = 0;
    for (jobs, told) in jobs
        .chunks(Entry::all().len())
        .zip(told.chunks(Entry::all().len()))
    {
        let (track, f, _) = jobs[0];
        let feature = &track.features()[f];
        println!("{}", row(feature, told));
        falls += told.iter().filter(|t| t.fell.is_some()).count();
        if set("ALL").is_some() {
            for ((_, _, e), t) in jobs.iter().zip(told) {
                println!(
                    "      pace {:.2} aside {:4.1} aim {:4.1} tap {:2.0} {} | {}",
                    e.pace,
                    e.aside,
                    e.aim,
                    e.tap,
                    if e.pop { "pop" } else { "   " },
                    one(t)
                );
            }
        }
    }
    println!("falls {falls} of {}\n", jobs.len());
    let laps: Vec<(&Track, bool)> = lanes().flat_map(|(_, t)| [(t, false), (t, true)]).collect();
    let told = share(&laps, |(track, tuck)| {
        let way = Way {
            tuck: *tuck,
            pop: false,
        };
        lap(&world, track, ski, way, false)
    });
    for ((track, tuck), Lap { told, time, .. }) in laps.iter().zip(told) {
        let end = match told.last() {
            Some(t) if t.through => "clean".into(),
            Some(t) => t
                .fell
                .map_or("stuck".into(), |at| format!("FELL {at:.0} m past")),
            None => "stuck".to_string(),
        };
        let pace: Vec<String> = told.iter().map(|t| format!("{:.2}", t.pace)).collect();
        println!(
            "{:20} {} {time:4.0} s {end:5} lands like {:.2} m at worst, pace {}",
            track.plan.name,
            if *tuck { "tuck " } else { "glide" },
            told.iter().map(|t| t.fall).fold(0.0, f64::max),
            pace.join(" ")
        );
        if set("ALL").is_some() {
            for (f, t) in track.features().iter().zip(&told) {
                println!("      {:18} {}", f.name, one(t));
            }
        }
    }
}

fn plan(f: &Feature, fast: f64) -> String {
    let head = format!(
        "{:18} at {:3.0} m, {:4.1} m/s, {fast:4.1} in a tuck",
        f.name, f.at, f.speed
    );
    let rest = match &f.sort {
        Sort::Jump(j) => format!(
            "lip {:3.0} deg {:.1} m high, air {:.2} s, {:4.1} m out and {:4.1} down, lands {:.0} to {:.0} m",
            j.angle.to_degrees(),
            j.rise,
            j.air,
            j.distance,
            j.drop,
            j.landing[0],
            j.landing[1]
        ),
        Sort::Rollers | Sort::Garden => String::new(),
        Sort::Hit { height, air } => format!("{height:.1} m high, air {air:.2} s"),
        Sort::Turns { radius } => format!("radius {radius:.0} m"),
        Sort::Pipe { height, half } => format!("{height:.1} m walls, {:.0} m wide", 2.0 * half),
        Sort::Wall { height } => format!("{height:.1} m high"),
    };
    format!("{head}  {rest}")
}

const HEAD: &str = "                    at the plan's speed                              | all speeds and mistakes";

fn one(t: &Told) -> String {
    let end = match t.fell {
        Some(at) => format!(
            "FELL at {at:.0} m, {}",
            if t.ski_off { "ski off" } else { "body down" }
        ),
        None if t.through => "ok".into(),
        None => "stuck".into(),
    };
    format!(
        "{:4.1} m/s ({:.2}) air {:.2} s high {:3.1} m far {:4.1} m, lands like {:.2} m, load {:4.1}, wide {:4.1} up {:4.1}  {end}",
        t.speed, t.pace, t.air, t.high, t.far, t.fall, t.load, t.wide, t.up
    )
}

fn row(f: &Feature, told: &[Told]) -> String {
    let sweet = match &f.sort {
        Sort::Jump(j) => format!("({:+5.1} m)", told[2].far - j.distance),
        _ => "          ".into(),
    };
    let fell = told.iter().filter(|t| t.fell.is_some()).count();
    let stuck = told
        .iter()
        .filter(|t| t.fell.is_none() && !t.through)
        .count();
    let worst = told.iter().map(|t| t.fall).fold(0.0, f64::max);
    let load = told.iter().map(|t| t.load).fold(0.0, f64::max);
    format!(
        "{:18} {} {sweet} | worst {worst:.2} m, load {load:4.1}, falls {fell}/{} stuck {stuck}",
        f.name,
        one(&told[2]),
        told.len()
    )
}
