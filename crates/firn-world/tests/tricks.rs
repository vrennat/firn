//! Spins and flips: only for who asks for them, and theirs to land.
//! `cargo run --release -p firn-world --example tricks` prints a table for all jumps.

use firn_sim::skier::{Landed, Trick};
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::SnowTuning;
use firn_sim::weather::presets;
use firn_world::park::Track;
use firn_world::park::line::Sort;
use firn_world::park::stunt::{Stunt, Told, attempt};
use firn_world::park::trial::share;
use firn_world::{World, mountain};
use std::sync::OnceLock;

fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut world = World::build(mountain("park").expect("a park")).unwrap();
        world.apply_conditions(&presets()[0], &SnowTuning::default());
        world
    })
}

fn jumps() -> Vec<(&'static Track, usize)> {
    let tracks = world().park().expect("lanes").tracks();
    (tracks.iter())
        .flat_map(|t| (0..t.features().len()).map(move |i| (t, i)))
        .filter(|(t, i)| matches!(t.features()[*i].sort, Sort::Jump(_)))
        .collect()
}

fn named(name: &str) -> (&'static Track, usize) {
    let named = |(t, i): &(&Track, usize)| t.features()[*i].name == name;
    jumps().into_iter().find(named).expect("a jump")
}

fn stunt(spin: f64, flip: f64) -> Stunt {
    Stunt {
        spin,
        flip,
        pace: 1.0,
        pop: true,
        push: 0.05,
        ..Stunt::default()
    }
}

fn over(name: &str, stunt: &Stunt) -> Told {
    let (track, i) = named(name);
    attempt(world(), track, i, stunt, |_| {})
}

/// Players hold the stick over most of the time, and into turns over every little roll.
/// Only in a big flight, `big` in the tuning, a stick to a side or back means a trick.
#[test]
fn a_stick_held_over_a_small_lip_without_a_pop_is_only_a_jump() {
    let mut tries = Vec::new();
    for (track, i) in jumps() {
        for (spin, flip) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let stunt = Stunt {
                pop: false,
                push: -0.3,
                holds: true,
                ..stunt(spin, flip)
            };
            tries.push((track, i, stunt));
        }
    }
    let told = share(&tries, |(t, i, stunt)| {
        attempt(world(), t, *i, stunt, |_| {})
    });
    for ((t, i, stunt), told) in tries.iter().zip(told) {
        let name = &t.features()[*i].name;
        let forward = stunt.flip > 0.0;
        if told.air < 0.9 || forward {
            assert!(told.over.is_none(), "{name}: {stunt:?} {told:?}");
            assert!(told.turned == [0.0; 2], "{name}: {stunt:?} {told:?}");
        } else if told.air > 1.1 {
            assert!(told.turned != [0.0; 2], "{name}: {stunt:?} {told:?}");
            assert!(!told.fell, "{name}: {stunt:?} {told:?}");
        }
    }
}

/// Nobody lets go in time. The skier comes round to a landing all the same.
#[test]
fn a_stick_held_to_the_snow_still_lands_nearly_always() {
    let mut tries = Vec::new();
    for (track, i) in jumps() {
        for (spin, flip) in [(9.0, 0.0), (-9.0, 0.0), (0.0, 9.0), (0.0, -9.0)] {
            for push in [-0.2, 0.05, 0.2] {
                let holds = true;
                tries.push((
                    track,
                    i,
                    Stunt {
                        holds,
                        push,
                        ..stunt(spin, flip)
                    },
                ));
            }
        }
    }
    let told = share(&tries, |(t, i, stunt)| {
        attempt(world(), t, *i, stunt, |_| {})
    });
    let fell = told.iter().filter(|t| t.fell).count();
    println!("{fell} of {} fell", told.len());
    assert!(fell * 10 < told.len(), "{fell} of {} fell", told.len());
}

#[test]
fn a_pop_and_a_push_go_round_and_land() {
    for (name, spin, flip) in [
        ("Medium gap", 1.0, 0.0),
        ("Medium gap", -1.0, 0.0),
        ("Large table", 0.0, -1.0),
        ("Large table", 0.0, 1.0),
    ] {
        let told = over(name, &stunt(spin, flip));
        let trick = Trick {
            spins: (2.0 * spin) as i8,
            flips: flip as i8,
        };
        assert_eq!(told.over, Some((trick, Landed::Clean)), "{name}: {told:?}");
        assert!(!told.fell, "{name}: {told:?}");
    }
}

/// Turning leaves the path alone.
#[test]
fn a_trick_flies_where_a_jump_flies() {
    let (track, i) = named("Large table");
    let path = |stunt: &Stunt| {
        let mut path = Vec::new();
        let mut down = false;
        attempt(world(), track, i, stunt, |s| {
            let landed = (s.events.iter()).any(|e| matches!(e, SimEvent::Landing { .. }));
            down |= landed && path.len() > 500;
            if !down && s.mode == SkierMode::Airborne {
                path.push(s.com);
            }
        });
        path
    };
    let plain = path(&stunt(0.0, 0.0));
    for (spin, flip) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let trick = path(&stunt(spin, flip));
        let both = plain.len().min(trick.len());
        assert!(both > 1000, "{both}");
        let off = |k: usize| (plain[k] - trick[k]).length();
        let most = (0..both).map(off).fold(0.0, f64::max);
        println!("{spin} {flip}: {most:.3} m off");
        assert!(most < 0.02, "{spin} {flip}: {most:.3} m off the path");
    }
}

#[test]
fn tricks_have_the_names_skiers_use() {
    for (spins, flips, name) in [
        (1, 0, "180"),
        (2, 0, "360"),
        (-4, 0, "720"),
        (0, -1, "backflip"),
        (0, 1, "frontflip"),
        (0, -2, "double backflip"),
        (2, -1, "backflip 360"),
        (0, 0, ""),
    ] {
        assert_eq!(Trick { spins, flips }.name(), name);
    }
}
