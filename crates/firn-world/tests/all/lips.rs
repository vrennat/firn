//! Spins and flips over the lip of the superpipe: only for who flicks up, turned by the real
//! bodies, and theirs to land. `cargo run --release -p firn-world --example lips`
//! prints the table.

use std::sync::OnceLock;

use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::{Grab, Landed, Trick};
use firn_sim::snapshot::SimEvent;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::walls::Habits;
use firn_sim::walls::stunt::{Stunt, Stunter, Told};
use firn_sim::weather::presets;
use firn_world::World;
use glam::DVec3;

const ROBOTS: u64 = 12;

/// The place in the weather and on the skis that the player rides there.
fn halfmoon() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut w = World::build(firn_world::mountain("halfmoon").unwrap()).unwrap();
        w.apply_conditions(&presets()[2], &SnowTuning::default());
        w
    })
}

/// A robot that is just over the lip of one of the first walls.
fn at_drop(seed: u64, stunt: Stunt) -> (Stunter, Sim) {
    let w = halfmoon();
    let drop = &w.drop_points()[0];
    let spawn = Spawn {
        x: drop.position.x,
        z: drop.position.z,
        heading: drop.facing.with_y(0.0),
        speed: 2.0 + 0.1 * seed as f64,
    };
    let setup = Setup {
        ski: SkiPreset::Powder,
        ..Setup::default()
    };
    let sim = Sim::new(w, spawn, setup);
    let habits = Habits {
        seed,
        ..Habits::default()
    };
    let wall = 2 + seed as usize % 3;
    (Stunter::new(Stunt { wall, ..stunt }, habits), sim)
}

fn over_the_lip(seed: u64, stunt: Stunt) -> (Stunter, Sim) {
    let w = halfmoon();
    let (mut robot, mut sim) = at_drop(seed, stunt);
    assert!(
        robot.ride_to_lip(w, &mut sim, |_, _| {}),
        "robot {seed} never got to the lip"
    );
    (robot, sim)
}

/// All robots try it, letting go at each of these times.
fn tries(stunt: Stunt, times: &[f64]) -> Vec<Vec<Told>> {
    let each: Vec<Vec<Told>> = std::thread::scope(|s| {
        let all: Vec<_> = (0..ROBOTS)
            .map(|seed| {
                s.spawn(move || {
                    let (robot, sim) = over_the_lip(seed, stunt);
                    let let_go = |t: &f64| {
                        // Thumbs are up to a tenth of a second early or late.
                        let uneven = 0.1 * (seed as f64 / (ROBOTS - 1) as f64 * 2.0 - 1.0);
                        let robot = robot.letting_go(t + uneven);
                        robot.finish(halfmoon(), sim.clone(), |sim, _| {
                            let s = sim.snapshot();
                            assert!(
                                s.com.is_finite() && s.velocity.is_finite(),
                                "non-finite landing, seed {seed}, release {t}, tick {}",
                                s.tick
                            );
                        })
                    };
                    times.iter().map(let_go).collect()
                })
            })
            .collect();
        all.into_iter().map(|r| r.join().unwrap()).collect()
    });
    let told = |i: usize| each.iter().map(|all| all[i]).collect::<Vec<Told>>();
    let all: Vec<_> = (0..times.len()).map(told).collect();
    for (t, all) in times.iter().zip(&all) {
        println!("let go at {t} s:");
        for t in all {
            println!("  {t:?}");
        }
    }
    all
}

/// A player can pop as they climb, then roll the stick straight from up
/// to right. Neither a late press nor a second visit to centre is needed.
#[test]
fn early_flick_rolled_straight_into_a_grab() {
    let w = halfmoon();
    let (mut skier, mut sim) = at_drop(
        3,
        Stunt {
            until: 0.75,
            ..Stunt::default()
        },
    );
    let mut start = None;
    let mut air = None;
    for tick in 0..30_000 {
        let mut input = skier.press(sim.snapshot(), w);
        if input.body() < -0.9 {
            start.get_or_insert(tick);
        }
        if let Some(since) = start.map(|t| tick - t) {
            input = match since {
                0..=90 => input.with_body(-1., 0.),
                91..=165 => input.with_body(1., 0.),
                166..=1150 => input.with_body(0., 1.),
                _ => input.with_body(0., 0.),
            };
            if sim.skier.ride.flight().is_some() {
                air.get_or_insert(since - 91);
            }
        }
        sim.step(w, &input);
        for event in &sim.snapshot().events {
            if let SimEvent::Trick { trick, landed } = event {
                assert!(air.is_some_and(|ms| (250..600).contains(&ms)), "{air:?}");
                assert_eq!(trick.spins.abs(), 3, "{event:?}");
                assert_eq!(trick.grab, Some(Grab::Tail));
                assert_ne!(*landed, Landed::Bail);
                return;
            }
        }
    }
    panic!("no trick after a pop {air:?} ms before takeoff");
}

/// How many stand after this trick, in half rounds either way and in flips.
fn stood(all: &[Told], spins: i8, flips: i8) -> usize {
    let right = |t: &&Told| {
        let done = |trick: Trick| (trick.spins.abs(), trick.flips) == (spins, flips);
        t.fell.is_none() && t.trick.is_some_and(|(trick, _)| done(trick))
    };
    all.iter().filter(right).count()
}

/// A whole round more than a plain air. Let go half a second too early or too late it
/// is mostly a fall. Of 60 robots 22 stood at 1.25 s, 16 at 1.4 s and 2 at 1.7 s.
#[test]
fn letting_go_in_time_lands_a_540() {
    let all = tries(Stunt::default(), &[0.25, 0.75, 1.4, 1.7]);
    let n = ROBOTS as usize;
    let [early, right, late, later] = [0, 1, 2, 3].map(|i| stood(&all[i], 3, 0));
    assert!(right * 10 >= n * 8, "{right} of {n} landed a 540");
    assert!(early * 2 < n, "{early} of {n} half a second early");
    assert!(late * 2 < n, "{late} of {n} too late");
    assert!(later * 4 < n, "{later} of {n} much too late");
}

/// The same with the stick back. A flip keeps its whole throw however soon the stick is
/// let go, so early it comes round slowly: it often stands, but hardly ever clean.
/// Of 47 robots 46 stood at 0.65 s, and 10 at 1.5 s.
#[test]
fn letting_go_in_time_lands_a_backflip() {
    let stunt = Stunt {
        spin: 0.0,
        flip: -1.0,
        ..Stunt::default()
    };
    let all = tries(stunt, &[0.15, 0.65, 1.5]);
    let n = ROBOTS as usize;
    let [right, late] = [1, 2].map(|i| stood(&all[i], 0, -1));
    let clean = |t: &&Told| t.trick.is_some_and(|(_, landed)| landed == Landed::Clean);
    let early = all[0].iter().filter(clean).count();
    assert!(right * 10 >= n * 7, "{right} of {n} landed it");
    assert!(early * 3 < n, "{early} of {n} clean, half a second early");
    assert!(late * 2 < n, "{late} of {n} long after that");
}

/// Players hold the stick over on every wall. Without a flick up that is only riding,
/// and with one it is as long as the stick comes back at once.
#[test]
fn only_a_flick_and_a_held_stick_start_a_spin() {
    // To the sides and back without a flick, a flick alone, and one while going for
    // speed.
    for (pop, spin, flip, until) in [
        (false, 1.0, 0.0, 9.0),
        (false, -1.0, 0.0, 9.0),
        (false, 0.0, -1.0, 9.0),
        (true, 1.0, 0.0, -0.05),
        (true, 0.0, 1.0, 9.0),
    ] {
        let stunt = Stunt {
            pop,
            spin,
            flip,
            push: -0.1,
            ..Stunt::default()
        };
        let all = tries(stunt, &[until]);
        for t in &all[0] {
            assert_eq!(t.turned, [0.0; 2], "{stunt:?} until {until}: {t:?}");
            assert_eq!(t.trick, None, "{stunt:?} until {until}: {t:?}");
        }
        let fell = all[0].iter().filter(|t| t.fell.is_some()).count();
        assert!(fell <= 1, "{stunt:?} until {until}: {fell} fell");
    }
}

/// After the throw nothing gives the spin more, or takes it away: the skier only pulls
/// in the arms or lets them out. And nothing pushes along the pipe.
#[test]
fn a_spin_lives_on_its_own_momentum() {
    let w = halfmoon();
    for until in [0.75, 9.0] {
        let (robot, sim) = over_the_lip(3, Stunt::default());
        let robot = robot.letting_go(until);
        let (mut momentum, mut rates) = (Vec::new(), Vec::new());
        let mut along: Option<[f64; 2]> = None;
        robot.finish(w, sim, |sim, _| {
            let s = sim.snapshot();
            let (Some([since, left]), true) = (sim.skier.ride.flight(), s.trick.on) else {
                return;
            };
            if since < 0.6 || left < 0.45 {
                return;
            }
            let axis = sim.skier.ride.up.unwrap();
            momentum.push(sim.skier.yaw_momentum(axis));
            rates.push(s.trick.rate[0]);
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let down = w
                .spot(feet)
                .unwrap()
                .down
                .with_y(0.0)
                .normalize_or(DVec3::Z);
            let now = s.velocity.dot(down);
            let from = along.map_or(now, |a| a[0]);
            along = Some([from, now]);
        });
        let most = momentum.iter().fold(f64::MIN, |a, b| a.max(b.abs()));
        let least = momentum.iter().fold(f64::MAX, |a, b| a.min(b.abs()));
        assert!(momentum.len() > 800, "{} ticks", momentum.len());
        assert!(
            least > 0.9 * most,
            "momentum from {least:.1} to {most:.1} kg m²/s, let go at {until}"
        );
        let (first, last) = (rates[0].abs(), rates[rates.len() - 1].abs());
        if until < 1.0 {
            assert!(last < 0.8 * first, "from {first:.1} to {last:.1} rad/s");
        } else {
            assert!(last > 0.9 * first, "from {first:.1} to {last:.1} rad/s");
        }
        let [from, to] = along.unwrap();
        assert!(to < from + 0.1, "{from:.2} m/s along, {to:.2} later");
    }
}

/// What a plain air turns anyway is no trick. A round more is a 540, and the long way
/// round against it a 180.
#[test]
fn both_ways_round_have_their_names() {
    let natural = &tries(Stunt::default(), &[0.75])[0];
    let against = Stunt {
        spin: -1.0,
        ..Stunt::default()
    };
    let against = &tries(against, &[0.75])[0];
    let n = ROBOTS as usize;
    let [round, long_way] = [stood(natural, 3, 0), stood(against, 1, 0)];
    assert!(round * 10 >= n * 8, "{round} of {n} landed a 540");
    assert!(long_way * 10 >= n * 7, "{long_way} of {n} landed a 180");
    for (a, b) in natural.iter().zip(against) {
        if let (Some((a, _)), Some((b, _))) = (a.trick, b.trick) {
            assert!(a.spins.signum() == -b.spins.signum(), "{a:?} and {b:?}");
        }
    }
}
