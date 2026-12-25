//! Robots try spins and flips over every jump of the park:
//! `cargo run --release -p firn-world --example tricks`.
//! `TRIES=20` sets how often each, `ONLY=360` picks one trick, `TRACE=lane,part,spin,flip,let go` prints one flight.

use firn_sim::math::Pcg32;
use firn_sim::snow::SnowTuning;
use firn_sim::weather::presets;
use firn_world::park::line::Sort;
use firn_world::park::stunt::{Stunt, attempt, thumbs, window};
use firn_world::park::trial::share;
use firn_world::{World, mountain};

fn main() {
    let set = |name: &str| std::env::var(name).ok();
    let mut world = World::build(mountain("park").expect("a park")).expect("a world");
    world.apply_conditions(&presets()[0], &SnowTuning::default());
    let tracks = world.park().expect("lanes").tracks();
    if let Some(text) = set("TRACE") {
        let n: Vec<f64> = text.split(',').filter_map(|v| v.parse().ok()).collect();
        let stunt = Stunt {
            spin: n[2],
            flip: n[3],
            pace: 1.0,
            pop: true,
            push: set("PUSH").and_then(|v| v.parse().ok()).unwrap_or(0.05),
            until: n.get(4).copied().unwrap_or(9.0),
            ..Stunt::default()
        };
        let mut tick = 0;
        let told = attempt(
            &world,
            &tracks[n[0] as usize - 1],
            n[1] as usize - 1,
            &stunt,
            |s| {
                tick += 1;
                if tick % 20 == 0
                    && (s.trick.on
                        || !s.events.is_empty()
                        || s.mode != firn_sim::snapshot::SkierMode::Skiing
                        || std::env::var("ALL").is_ok())
                    || s.events
                        .iter()
                        .any(|e| matches!(e, firn_sim::snapshot::SimEvent::Trick { .. }))
                {
                    let d = f64::to_degrees;
                    let up = s.upper.up();
                    let legs = [0, 1].map(|i| (s.boots[i].p - s.pelvis.p).length());
                    println!(
                        "{:5.2} {:?} turned {:5.0} {:5.0} rate {:5.0} {:5.0} | chest up {:5.2} {:5.2} | skis {:5.2?} | legs {legs:.2?} | {:.1} m/s {:?}",
                        s.time,
                        s.mode,
                        d(s.trick.turned[0]),
                        d(s.trick.turned[1]),
                        d(s.trick.rate[0]),
                        d(s.trick.rate[1]),
                        up.y,
                        up.z,
                        s.boots[0].up().dot(up),
                        s.velocity.length(),
                        s.events
                    );
                }
            },
        );
        println!("{told:?}");
        return;
    }
    let jumps: Vec<_> = tracks
        .iter()
        .flat_map(|t| (0..t.features().len()).map(move |i| (t, i)))
        .filter(|(t, i)| matches!(t.features()[*i].sort, Sort::Jump(_)))
        .collect();
    let tries = set("TRIES").and_then(|v| v.parse().ok()).unwrap_or(5);
    let late = [-0.5, -0.3, -0.15, 0.0, 0.15, 0.3, 0.5];
    for (name, spin, flip) in [
        ("backflip", 0., -1.),
        ("frontflip", 0., 1.),
        ("360", 1., 0.),
        ("180", 0.5, 0.),
    ] {
        if set("ONLY").is_some_and(|only| only != name) {
            continue;
        }
        println!(
            "\n{name}: stands out of {tries}, let go too early or late by {late:?} s, or held"
        );
        let told = share(&jumps, |(track, i)| {
            let mut rng = Pcg32::new(7, *i as u64);
            let stunt = Stunt {
                spin,
                flip,
                pace: 1.0,
                pop: true,
                push: 0.0,
                ..Stunt::default()
            };
            let air = attempt(
                &world,
                track,
                *i,
                &Stunt {
                    spin: 0.,
                    flip: 0.,
                    ..stunt
                },
                |_| {},
            )
            .air;
            let best = window(&world, track, *i, &stunt);
            // Without a good moment, the end of a flip that is far too short.
            let until = best.map_or(0.8 * air, |b| b[0]);
            let row = late.map(Some).into_iter().chain([None]).map(|late| {
                let mut sums = [0; 2];
                for _ in 0..tries {
                    let mut thumb = thumbs(&mut rng, stunt);
                    thumb.until = until + late.unwrap_or(0.0);
                    thumb.holds = late.is_none();
                    let told = attempt(&world, track, *i, &thumb, |_| {});
                    sums[0] += usize::from(!told.fell);
                    let right = told.over.is_some_and(|(trick, _)| trick == stunt.trick());
                    sums[1] += usize::from(!told.fell && right);
                }
                sums
            });
            (air, best, row.collect::<Vec<_>>())
        });
        let mut rows: Vec<_> = jumps.iter().zip(told).collect();
        rows.sort_by(|a, b| a.1.0.total_cmp(&b.1.0));
        for ((track, i), (air, best, row)) in rows {
            let window = best.map_or("never".into(), |[at, long]| {
                format!("{at:.2} +-{:.2}", 0.5 * long)
            });
            print!(
                "{:18} air {air:.2} s, let go at {window:12} |",
                track.features()[*i].name
            );
            for [stood, right] in row {
                // Standing after some other trick shows in brackets.
                match stood - right {
                    0 => print!("  {right}    "),
                    n => print!("  {right}({n}) "),
                }
            }
            println!();
        }
    }
}
