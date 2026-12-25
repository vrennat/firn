//! The jump test bench with limits: robots ride every part of the park.
//! `cargo run --release -p firn-world --example park` prints the same in full.

use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::weather::presets;
use firn_world::park::line::{Feature, Sort};
use firn_world::park::paint::CELL;
use firn_world::park::trial::{Entry, attempt, lap, share};
use firn_world::park::{Park, Track};
use firn_world::{World, mountain, mountains};
use std::sync::OnceLock;

fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut world = World::build(mountain("park").expect("a park")).unwrap();
        world.apply_conditions(&presets()[0], &SnowTuning::default());
        world
    })
}

fn park() -> &'static Park {
    world().park().expect("lanes")
}

fn parts() -> impl Iterator<Item = (&'static Track, usize, &'static Feature)> {
    let parts = |t: &'static Track| t.features().iter().enumerate();
    (park().tracks().iter()).flat_map(move |t| parts(t).map(move |(i, f)| (t, i, f)))
}

/// Failures of all tries at once, so that one run shows them all.
fn none(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The hardest half of what the bench tries, to save minutes.
fn entries() -> impl Iterator<Item = Entry> {
    let slight = |e: &Entry| e.pace != 1.0 && (e.pace - 1.0).abs() < 0.1;
    let left = |e: &Entry| e.aside < 0.0 || e.aim > 0.0 || e.tap < 0.0;
    let tame = |e: &Entry| e.pop && e.pace == 1.0;
    (Entry::all().into_iter()).filter(move |e| !slight(e) && !left(e) && !tame(e))
}

#[test]
fn every_part_is_clean_slow_fast_and_crooked() {
    let tries: Vec<_> = parts()
        .flat_map(|(t, i, f)| entries().map(move |e| (t, i, f, e)))
        .collect();
    assert_eq!(tries.len(), parts().count() * 7);
    let told = share(&tries, |(t, i, _, e)| attempt(world(), t, *i, e));
    let mut wrong = Vec::new();
    for ((_, _, f, entry), told) in tries.iter().zip(told) {
        let planned = entry.pace == 1.0 && entry.aside == 0.0 && entry.aim == 0.0;
        let good = match &f.sort {
            _ if told.fell.is_some() => false,
            // Too slow for the top of a quarterpipe is no fault.
            Sort::Wall { .. } => told.fall < 2.4,
            _ if !told.through => false,
            // As soft as promised at the speed it is made for, near the best
            // place to land.
            Sort::Jump(jump) if planned && entry.tap == 0.0 && !entry.pop => {
                let off = (told.far - jump.distance).abs();
                told.fall < jump.soft + 0.5 && off < 1.5 + 0.2 * jump.distance
            }
            // A pop with the stick over for the next berm is a spin, and goes higher.
            Sort::Turns { .. } if entry.pop => told.fall < 3.2,
            _ => told.fall < 2.4,
        };
        if !good {
            wrong.push(format!("{} {entry:?}: {told:?}", f.name));
        }
    }
    none(wrong);
}

#[test]
fn every_lane_is_skied_from_its_start_without_pushing() {
    let laps: Vec<_> = (park().tracks().iter())
        .flat_map(|t| [(t, false), (t, true)])
        .collect();
    let told = share(&laps, |(t, tuck)| {
        lap(world(), t, SkiPreset::AllMountain, *tuck)
    });
    let mut wrong = Vec::new();
    for ((track, tuck), (told, time)) in laps.iter().zip(told) {
        // Who tucks all the way gets to the last jump of a long lane half as
        // fast again as it is made for, and flies past its landing.
        let too_fast = told.last().is_some_and(|t| t.pace > 1.35);
        let clean = told.len() == track.features().len() && told.iter().all(|t| t.through);
        if !clean && !(*tuck && too_fast) || time > 60.0 {
            let last = told.last();
            wrong.push(format!(
                "{} tuck {tuck}: {time:.0} s {last:?}",
                track.plan.name
            ));
        }
        // The plan knows how fast a gliding skier gets to each lip.
        for (f, t) in track.features().iter().zip(&told) {
            let jump = matches!(f.sort, Sort::Jump(_));
            if jump && !tuck && !(0.85..1.12).contains(&t.pace) {
                wrong.push(format!("{} reached at {:.2} of its speed", f.name, t.pace));
            }
        }
    }
    none(wrong);
}

#[test]
fn restart_goes_back_to_the_part_just_tried() {
    for (track, i, f) in parts() {
        let back = world()
            .again(track.way(f.at + 6.0), f.at + 6.0, (0.0, 0.0))
            .unwrap();
        let on = track.features().iter().position(|g| g.start > back.z);
        assert!(on.is_some_and(|on| on <= i), "{} to {back:?}", f.name);
        assert!(f.start - back.z < 130.0, "{} is far back", f.name);
        assert!((back.speed - track.pace(back.z)).abs() < 1e-9);
    }
    for track in park().tracks() {
        let last = track.features().last().unwrap();
        let back = world()
            .again(track.plan.x, last.end + 40.0, (0.0, 0.0))
            .unwrap();
        assert_eq!(back.z, track.start().z, "{} is over", track.plan.name);
    }
    let firn = World::build(&mountains()[0]).unwrap();
    assert!(firn.again(1600.0, 1600.0, (1600.0, 900.0)).is_none());
}

#[test]
fn lips_are_marked_with_flags_and_dye() {
    let paint = park().paint();
    // How far inside the dye of lips and of cliffs a point is, 0 to 255.
    let dye = |x: f64, z: f64| {
        let cell = |p: f64| (p / CELL).round() as usize;
        paint.cells[cell(z) * paint.side + cell(x)]
    };
    let markers = world().markers();
    let mut lips = 0;
    for (track, _, f) in parts() {
        let cliff = match &f.sort {
            Sort::Jump(jump) => jump.cliff,
            Sort::Hit { .. } | Sort::Wall { .. } => false,
            _ => continue,
        };
        lips += 1;
        let x = track.middle(f.at) + f.side;
        let kind = usize::from(cliff);
        assert!(dye(x, f.at - 0.5)[kind] > 128, "no dye on {}", f.name);
        assert_eq!(dye(x, f.at - 0.5)[1 - kind], 0, "wrong dye on {}", f.name);
        assert!(dye(x, f.at + 0.5)[kind] < 128, "dye past {}", f.name);
        let near =
            (markers.iter()).filter(|m| (m.z - f.at).abs() < 0.1 && (m.x - x).abs() < f.half + 0.5);
        assert!(near.clone().all(|m| m.cliff == cliff));
        assert_eq!(near.count(), 2, "flags of {}", f.name);
    }
    assert!(lips > 25);
}

#[test]
fn no_wall_stands_between_two_lanes() {
    for (i, (bank, z)) in park().banks().into_iter().enumerate() {
        assert!(bank < 64.0, "{bank:.0} degrees after lane {} at {z}", i + 1);
    }
}

#[test]
fn the_surface_is_smooth_between_the_posts() {
    let e = 1e-5;
    for k in 0..4000 {
        let x = 5.0 + f64::from(k) * 0.171_3;
        let z = 5.0 + f64::from(k * 37 % 4000) * 0.172_9;
        let s = world().surface(x, z);
        for (dx, dz, slope) in [(e, 0.0, s.dhdx), (0.0, e, s.dhdz)] {
            let rise = world().height(x + dx, z + dz) - world().height(x - dx, z - dz);
            assert!((rise / (2.0 * e) - slope).abs() < 1e-3, "{x}, {z}");
        }
    }
}
