//! Spins and flips: only for who asks for them, and theirs to land.
//! `cargo run --release -p firn-world --example tricks` prints a table for all jumps.

use firn_sim::skier::{Landed, Trick};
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
/// Only in a big flight, `big` in the tuning, a stick held back means a trick. Over to a
/// side it means one if it stays there after the lip and a whole round fits in.
#[test]
fn without_a_pop_only_a_stick_that_stays_over_is_a_trick() {
    let mut tries = Vec::new();
    for (track, i) in jumps() {
        for (spin, flip, holds) in [
            (1.0, 0.0, true),
            (-1.0, 0.0, true),
            (1.0, 0.0, false),
            (-1.0, 0.0, false),
            (0.0, 1.0, true),
            (0.0, -1.0, true),
        ] {
            let stunt = Stunt {
                pop: false,
                push: -0.3,
                until: 0.05,
                holds,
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
        let turns = stunt.flip < 0.0 || stunt.spin != 0.0 && stunt.holds;
        let enough = if stunt.flip < 0.0 {
            [0.9, 1.1]
        } else {
            [1.0, 1.3]
        };
        if !turns || told.air < enough[0] {
            assert!(told.over.is_none(), "{name}: {stunt:?} {told:?}");
            assert!(told.turned == [0.0; 2], "{name}: {stunt:?} {told:?}");
        } else if told.air > enough[1] {
            assert!(told.turned != [0.0; 2], "{name}: {stunt:?} {told:?}");
        }
    }
}

/// Let go at the right moment it stands. Half a second off, or held to the snow, a
/// flip is a fall, and on a small jump there is no right moment.
#[test]
fn letting_go_in_time_lands_a_flip_and_nothing_else_does() {
    for (name, flip, until, stands) in [
        ("Large table", -1.0, 0.8, true),
        ("Large table", -1.0, 0.2, false),
        ("Large table", -1.0, 1.3, false),
        ("Large table", -1.0, 9.0, false),
        ("Large table", 1.0, 1.2, true),
        ("Large table", 1.0, 0.2, false),
        ("Large table", 1.0, 9.0, false),
        ("Small table", -1.0, 0.4, false),
        ("Small table", -1.0, 9.0, false),
        ("Small table", 1.0, 9.0, false),
    ] {
        let told = over(
            name,
            &Stunt {
                until,
                ..stunt(0.0, flip)
            },
        );
        assert_eq!(told.fell, !stands, "{name} {flip} {until}: {told:?}");
        if stands {
            let (trick, landed) = told.over.expect("a trick");
            assert_eq!(trick.flips, flip as i8, "{name} {flip} {until}: {told:?}");
            assert_ne!(landed, Landed::Bail, "{name} {flip} {until}");
        }
    }
}

#[test]
fn a_pop_and_a_push_spin_round_and_land() {
    for spin in [1.0, -1.0] {
        let told = over(
            "Medium gap",
            &Stunt {
                until: 0.8,
                ..stunt(spin, 0.0)
            },
        );
        let spins = (2.0 * spin) as i8;
        assert_eq!(told.over.map(|o| o.0), Some(Trick { spins, flips: 0 }));
        assert!(!told.fell, "{told:?}");
    }
}

/// Whatever the thumb does and however near the snow is, a flip goes on the way it
/// goes. Below a radian it is only a lean.
#[test]
fn no_flip_is_taken_back() {
    let mut tries = Vec::new();
    for (track, i) in jumps() {
        for flip in [1.0, -1.0] {
            for until in [0.2, 0.5, 0.9, 9.0] {
                tries.push((
                    track,
                    i,
                    Stunt {
                        until,
                        ..stunt(0.0, flip)
                    },
                ));
            }
        }
    }
    let back = share(&tries, |(t, i, stunt)| {
        let (mut far, mut back) = (0.0_f64, 0.0_f64);
        attempt(world(), t, *i, stunt, |s| {
            if s.trick.on {
                let now = s.trick.turned[1] * stunt.flip;
                far = far.max(now);
                if far > 1.0 {
                    back = back.max(far - now);
                }
            } else {
                far = 0.0;
            }
        });
        back
    });
    for ((t, i, stunt), back) in tries.iter().zip(back) {
        let name = &t.features()[*i].name;
        assert!(back < 0.05, "{name}: {stunt:?} went back by {back:.2} rad");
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
