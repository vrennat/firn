//! Robots try spins and flips over every jump of the park:
//! `cargo run --release -p firn-world --example tricks`.
//! `TRIES=20` sets how often each, `SHIFT=-0.3` pushes the stick earlier, `TRACE=lane,part,spin,flip` prints one flight.

use firn_sim::math::Pcg32;
use firn_sim::skier::Landed;
use firn_sim::snow::SnowTuning;
use firn_sim::weather::presets;
use firn_world::park::line::Sort;
use firn_world::park::stunt::{Stunt, attempt, thumbs};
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
            holds: n.len() > 4,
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
                if tick % 20 == 0 && (s.trick.on || !s.events.is_empty() || s.mode != firn_sim::snapshot::SkierMode::Skiing || std::env::var("ALL").is_ok())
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
    let tries = set("TRIES").and_then(|v| v.parse().ok()).unwrap_or(12);
    let earlier: f64 = set("SHIFT").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let stunts: [(&str, f64, f64); 9] = [
        ("jump", 0., 0.),
        ("360", 1., 0.),
        ("720", -2., 0.),
        ("backflip", 0., -1.),
        ("frontflip", 0., 1.),
        ("double back", 0., -2.),
        ("180", 0.5, 0.),
        ("held spin", 9., 0.),
        ("held flip", 0., -9.),
    ];
    let jobs: Vec<_> = tracks
        .iter()
        .flat_map(|t| (0..t.features().len()).map(move |i| (t, i)))
        .filter(|(t, i)| matches!(t.features()[*i].sort, Sort::Jump(_)))
        .flat_map(|(t, i)| stunts.iter().map(move |s| (t, i, s)))
        .collect();
    let told = share(&jobs, |(track, i, (_, spin, flip))| {
        let mut rng = Pcg32::new(7, *i as u64);
        (0..tries)
            .map(|_| {
                let stunt = Stunt {
                    spin: *spin,
                    flip: *flip,
                    holds: spin.abs() + flip.abs() > 5.0,
                    ..Stunt::default()
                };
                let mut stunt = thumbs(&mut rng, stunt);
                stunt.push += earlier;
                attempt(&world, track, *i, &stunt, |_| {})
            })
            .collect::<Vec<_>>()
    });
    println!("clean/sketchy/bail/other fall/no trick, share that did the turns asked for");
    for (jobs, told) in jobs.chunks(stunts.len()).zip(told.chunks(stunts.len())) {
        let air = told[0].iter().map(|t| t.air).sum::<f64>() / tries as f64;
        print!("{:20} air {air:.2}", jobs[0].0.features()[jobs[0].1].name);
        for ((_, _, (name, spin, flip)), told) in jobs.iter().zip(told) {
            let how = |l: Landed| {
                told.iter()
                    .filter(|t| t.over.is_some_and(|o| o.1 == l))
                    .count()
            };
            let none = |fell| {
                let none = told.iter().filter(|t| t.over.is_none() && t.fell == fell);
                none.count()
            };
            let right = told.iter().filter(|t| {
                t.over.is_some_and(|(k, l)| {
                    0.5 * f64::from(k.spins) == *spin
                        && f64::from(k.flips) == *flip
                        && l != Landed::Bail
                })
            });
            let later = told
                .iter()
                .filter(|t| t.fell && t.over.is_some_and(|o| o.1 != Landed::Bail));
            print!(
                " | {name} {}/{}/{}/{}/{} {:.0}%{}",
                how(Landed::Clean),
                how(Landed::Sketchy),
                how(Landed::Bail),
                none(true),
                none(false),
                100.0 * right.count() as f64 / tries as f64,
                match later.count() {
                    0 => String::new(),
                    n => format!(" fell after {n}"),
                }
            );
        }
        println!();
    }
}
