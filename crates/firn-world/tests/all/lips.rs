//! Spins and flips over the lip of the superpipe: only for who flicks up, turned by the real
//! bodies, and theirs to land. `cargo run --release -p firn-world --example lips`
//! prints the table.

use std::sync::LazyLock;

use firn_sim::sim::{Setup, Sim};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::{Grab, Landed};
use firn_sim::snapshot::SimEvent;
use firn_sim::walls::Habits;
use firn_sim::walls::stunt::{Stunt, Stunter};
use firn_sim::weather::presets;
use firn_world::{World, rehearsal};

/// The mountain in the weather and on the skis that the player rides there.
fn packed() -> &'static World {
    static WORLD: LazyLock<World> = LazyLock::new(|| rehearsal::world(&presets()[2]));
    &WORLD
}

/// A robot that is just over the lip of one of the first walls.
fn at_drop(seed: u64, stunt: Stunt) -> (Stunter, Sim) {
    let w = packed();
    let spawn = super::spillway(8.0 + 0.1 * seed as f64);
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

/// A player can pop as they climb, then roll the stick straight from up
/// to right. Neither a late press nor a second visit to centre is needed.
#[test]
fn early_flick_rolled_straight_into_a_grab() {
    let w = packed();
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
                0..=60 => input.with_body(-1., 0.),
                61..=135 => input.with_body(1., 0.),
                136..=1120 => input.with_body(0., 1.),
                _ => input.with_body(0., 0.),
            };
            if sim.skier.ride.flight().is_some() {
                air.get_or_insert(since - 61);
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
