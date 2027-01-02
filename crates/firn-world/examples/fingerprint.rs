//! Prints one number for each scripted ride, to show that a change left the skiing
//! as it was, or that two systems ski alike:
//! `cargo run --release -p firn-world --example fingerprint`.
//! Each ride is skied in one kind of weather. Add `all` for every ride in all of them.
use firn_sim::{snapshot::SkierMode, weather::presets};
use firn_world::World;
use firn_world::rehearsal::{Print, Ride, rides, world};
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let all = std::env::args().any(|a| a == "all");
    let weathers = presets();
    // Making a mountain takes one core longer than its rides, so make them side by side.
    let worlds = std::thread::scope(|scope| {
        let jobs: Vec<_> = (weathers.iter().map(|w| scope.spawn(|| world(w)))).collect();
        let worlds = jobs.into_iter().map(|j| j.join().unwrap());
        worlds.collect::<Vec<World>>()
    });
    let mut jobs = vec![];
    for (round, (world, weather)) in worlds.iter().zip(&weathers).enumerate() {
        for (i, ride) in rides(world, weather, round as u64).into_iter().enumerate() {
            if all || i % weathers.len() == round {
                jobs.push((world, weather.name.clone(), ride));
            }
        }
    }
    // The long ones first, so that no core waits for the last of them.
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(jobs[i].2.ticks));
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(16));
    let mut lines: Vec<(usize, String)> = std::thread::scope(|scope| {
        let work = || {
            let mut out = vec![];
            while let Some(&i) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                let (world, weather, ride) = &jobs[i];
                out.push((i, line(world, weather, ride)));
            }
            out
        };
        let jobs: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    lines.sort();
    for (_, line) in lines {
        println!("{line}");
    }
}

fn line(world: &World, weather: &str, ride: &Ride) -> String {
    let mut print = Print::default();
    let (mut fallen, mut aloft, mut slid) = (0, 0, 0);
    ride.ski(world, |s| {
        print.tick(s);
        fallen += usize::from(s.mode == SkierMode::Crashed);
        aloft += usize::from(s.mode == SkierMode::Airborne);
        slid += usize::from(s.grind.on);
    });
    format!(
        "{:016x} {weather} | {} | {:?} | fallen {fallen} aloft {aloft} rail {slid}",
        print.0, ride.name, ride.setup.ski
    )
}
