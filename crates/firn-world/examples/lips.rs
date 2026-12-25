//! Robots try spins over the lip of the superpipe:
//! `cargo run --release -p firn-world --example lips`.
//! `SPIN`, `FLIP` and `POP` choose the trick, `SWEEP=from,to,step` the times at which
//! they let go, and `TRIES` how many robots with uneven thumbs try each. They go to
//! walls 2 to 8, or all to `WALL`. `ALL=1` prints every try, and `TRACE` every so many
//! ticks of one, `TRY`, that lets go at `UNTIL`. `WEATHER` and `SKI` are those of
//! `laps`, and `SET` changes the tuning.
use std::sync::atomic::{AtomicUsize, Ordering};

use firn_sim::math::Pcg32;
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::Landed;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::walls::Habits;
use firn_sim::walls::stunt::{Stunt, Stunter, Told, attempt};
use firn_sim::weather::presets;
use firn_world::World;
use glam::DVec3;

#[allow(dead_code)]
#[path = "../../firn-sim/examples/knobs/mod.rs"]
mod knobs;

fn number(name: &str, usual: f64) -> f64 {
    std::env::var(name).map_or(usual, |v| v.parse().expect("a number"))
}

/// One short line: height over the floor, how steep it is there, load on the skis in
/// weights, how far the skis point off the way they go, and the body off the wall.
fn tell(sim: &Sim, stick: f64, world: &World) {
    let s = sim.snapshot();
    let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
    let Some(p) = world.spot(feet) else {
        println!("{:6.2} off the pipe, {:?} {:?}", s.time, s.mode, s.events);
        return;
    };
    let flat = |v: DVec3| v.reject_from(p.normal);
    let skis = flat(s.skis[0].pose.forward() + s.skis[1].pose.forward());
    let way = flat(s.velocity).normalize_or(p.down);
    let skew = skis.cross(way).dot(p.normal).atan2(skis.dot(way));
    let body = (s.upper.p - feet).normalize_or(DVec3::Y);
    let off = body.dot(p.normal).clamp(-1.0, 1.0).acos();
    let load = (s.skis[0].load + s.skis[1].load) / (sim.skier.mass() * 9.81);
    let round = -sim.skier.pelvis.spin.dot(p.normal);
    let [turned, over] = s.trick.turned;
    let d = f64::to_degrees;
    println!(
        "{:6.2} {:4.1} up, steep {:3.0}, {:4.1} m/s, load {load:4.1} | skew {:4.0} turning {:4.0} | body off {:3.0}, ahead {:4.0} | trick {:4.0} {:4.0} at {:4.0} stick {stick:4.1} left {:5.2} {:?} {}",
        s.time,
        p.height,
        d(p.normal.y.acos()),
        s.velocity.length(),
        d(skew),
        d(round),
        d(off),
        d(body.dot(skis.normalize_or(way)).asin()),
        d(turned),
        d(over),
        d(s.trick.rate[0]),
        sim.skier.ride.flight().map_or(0.0, |f| f[1]),
        s.mode,
        if s.events.is_empty() {
            String::new()
        } else {
            format!("{:?}", s.events)
        }
    );
}

fn main() {
    let place = firn_world::mountain("halfmoon").expect("a place");
    let mut world = World::build(place).unwrap();
    let weather = number("WEATHER", 2.0) as usize;
    world.apply_conditions(&presets()[weather], &SnowTuning::default());
    let drop = world.drop_points()[number("DROP", 1.0) as usize - 1].clone();
    let setup = Setup {
        ski: match std::env::var("SKI").as_deref() {
            Ok("carver") => SkiPreset::Carver,
            Ok("all") => SkiPreset::AllMountain,
            _ => SkiPreset::Powder,
        },
        ..Setup::default()
    };
    let sim = |speed: f64| {
        let spawn = Spawn {
            x: drop.position.x,
            z: drop.position.z,
            heading: drop.facing.with_y(0.0).normalize_or(DVec3::Z),
            speed,
        };
        Sim::with_tuning(&world, spawn, setup, knobs::tuned())
    };
    let usual = Stunt::default();
    let stunt = Stunt {
        wall: number("WALL", usual.wall as f64) as usize,
        spin: number("SPIN", usual.spin),
        flip: number("FLIP", usual.flip),
        pop: number("POP", 1.0) > 0.0,
        push: number("PUSH", usual.push),
        until: number("UNTIL", usual.until),
    };
    // Each try begins a little differently and comes to a wall on some other way.
    let fixed = std::env::var("WALL").is_ok();
    let case = |k: usize, stunt: Stunt| {
        let mut rng = Pcg32::new(k as u64, 91);
        let mut stunt = stunt.by_thumb(&mut rng);
        if !fixed {
            stunt.wall = 2 + k % 7;
        }
        let habits = Habits {
            seed: k as u64,
            ..Habits::default()
        };
        (stunt, sim(2.5 + rng.range(-1.0, 1.0)), habits)
    };
    let every = number("TRACE", 0.0) as u64;
    if every > 0 {
        let from = number("FROM", 0.0);
        let (stunt, start, habits) = case(number("TRY", 0.0) as usize, stunt);
        let told = attempt(&world, start, stunt, habits, |sim, i| {
            let s = sim.snapshot();
            let event = s.events.iter().any(|e| format!("{e:?}").contains("Trick"));
            if s.tick % every == 0 && s.time >= from || event {
                tell(sim, i.steer(), &world);
            }
        });
        println!("{told:?}");
        return;
    }
    let sweep = std::env::var("SWEEP").unwrap_or("0.3,2.7,0.2".into());
    let n: Vec<f64> = sweep.split(',').filter_map(|v| v.parse().ok()).collect();
    let mut times = Vec::new();
    while n[0] + times.len() as f64 * n[2] < n[1] + 1e-6 {
        times.push(n[0] + times.len() as f64 * n[2]);
    }
    let tries = number("TRIES", 14.0) as usize;
    // Each robot rides down once and lets go at every one of these times from there.
    let next = AtomicUsize::new(0);
    let mut told: Vec<(usize, Vec<Told>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..number("THREADS", 2.0) as usize)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= tries {
                            return mine;
                        }
                        let (stunt, mut start, habits) = case(
                            k,
                            Stunt {
                                until: 0.0,
                                ..stunt
                            },
                        );
                        let mut robot = Stunter::new(stunt, habits);
                        if !robot.ride_to_lip(&world, &mut start, |_, _| {}) {
                            continue;
                        }
                        let all = times.iter().map(|t| {
                            let robot = robot.letting_go(t + stunt.until);
                            robot.finish(&world, start.clone(), |_, _| {})
                        });
                        mine.push((k, all.collect()));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    told.sort_by_key(|t| t.0);
    for (i, at) in times.iter().enumerate() {
        let all: Vec<&Told> = told.iter().map(|(_, all)| &all[i]).collect();
        let n = all.len();
        let stood = all.iter().filter(|t| t.fell.is_none()).count();
        let mean = |of: &dyn Fn(&Told) -> f64| all.iter().map(|t| of(t)).sum::<f64>() / n as f64;
        print!(
            "let go {at:4.2} s: stands {stood:3} of {n}, {:.1} m over, {:.2} s |",
            mean(&|t| t.over),
            mean(&|t| t.air)
        );
        // Each trick with how often it was clean, sketchy and a fall.
        let mut names: Vec<(String, [usize; 3])> = Vec::new();
        for t in &all {
            let name = t.trick.map_or("plain".into(), |(trick, _)| trick.name());
            let place = names.iter().position(|n| n.0 == name).unwrap_or_else(|| {
                names.push((name, [0; 3]));
                names.len() - 1
            });
            let clean = t.trick.is_none_or(|(_, l)| l == Landed::Clean);
            let how = if t.fell.is_some() {
                2
            } else {
                usize::from(!clean)
            };
            names[place].1[how] += 1;
        }
        names.sort();
        if std::env::var("ALL").is_ok() {
            println!();
            for ((k, _), t) in told.iter().zip(&all) {
                println!(
                    "    {k:2}: {:3.1} m over, {:4.2} s, turned {:4.0} {:4.0}, down {:4.0} off, {:.0?} m/s, {:?} {}",
                    t.over,
                    t.air,
                    t.turned[0].to_degrees(),
                    t.turned[1].to_degrees(),
                    t.astray.to_degrees(),
                    t.speed,
                    t.trick,
                    t.fell
                        .map_or("stands".into(), |f| format!("falls after {f:.2} s"))
                );
            }
        }
        for (name, [clean, sketchy, fell]) in names {
            print!("  {name} {clean}/{sketchy}/{fell}");
        }
        if n == 1 {
            let t = all[0];
            print!(
                " | turned {:4.0} {:4.0}, fell {:?}, {:.0?} m/s",
                t.turned[0].to_degrees(),
                t.turned[1].to_degrees(),
                t.fell,
                t.speed
            );
        }
        println!();
    }
}
