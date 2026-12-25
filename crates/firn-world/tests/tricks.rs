//! Spins and flips: only for who asks for them, and theirs to land.
//! `cargo run --release -p firn-world --example tricks` prints a table for all jumps.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::skier::{Landed, Trick};
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;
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

/// Players hold the stick over most of the time, and push it in the air without a
/// thought. Neither is a trick.
#[test]
fn a_jump_without_a_pop_or_with_the_stick_held_is_only_a_jump() {
    let mut tries = Vec::new();
    for (track, i) in jumps() {
        for (spin, flip) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            // Pushed afresh in the air, but no pop. Or a pop, with the stick over
            // since long before it.
            for (pop, push) in [(false, 0.05), (true, -0.8)] {
                let holds = true;
                let stunt = Stunt {
                    pop,
                    push,
                    holds,
                    ..stunt(spin, flip)
                };
                tries.push((track, i, stunt));
            }
        }
    }
    let told = share(&tries, |(t, i, stunt)| {
        attempt(world(), t, *i, stunt, |_| {})
    });
    for ((t, i, stunt), told) in tries.iter().zip(told) {
        let name = &t.features()[*i].name;
        assert!(told.over.is_none(), "{name}: {stunt:?} {told:?}");
        assert!(told.turned == [0.0; 2], "{name}: {stunt:?} {told:?}");
    }
}

#[test]
fn a_hop_is_too_short_for_a_trick() {
    let hill = Plane::preset(5., SnowPreset::FirmGroomed);
    let spawn = Spawn {
        heading: DVec3::Z,
        speed: 5.,
        ..Spawn::default()
    };
    let mut sim = Sim::new(&hill, spawn, Setup::default());
    let mut flew = 0;
    for tick in 0..3000 {
        let stick = if tick > 1400 { 1.0 } else { 0.0 };
        let body = match tick {
            900..1400 => -1.0,
            1400..1500 => 1.0,
            _ => 0.0,
        };
        let input =
            InputFrame::from_axes(stick, 0., 0., 0., Buttons::default()).with_body(body, 0.);
        sim.step(&hill, &input);
        flew += usize::from(sim.snapshot().mode == SkierMode::Airborne);
        assert!(!sim.snapshot().trick.on, "at {tick}");
    }
    assert!(flew > 50, "it has to be a hop: {flew}");
    assert!(sim.fall().is_none());
}

#[test]
fn a_pop_and_a_push_go_round_and_land() {
    for (name, spin, flip) in [
        ("Medium gap", 1.0, 0.0),
        ("Medium gap", -1.0, 0.0),
        ("Large table", 0.0, -1.0),
        ("Large table", 0.0, 1.0),
        ("Extra large table", 2.0, 0.0),
        ("Extra large table", -2.0, 0.0),
    ] {
        let told = over(name, &stunt(spin, flip));
        let trick = Trick {
            spins: spin as i8,
            flips: flip as i8,
        };
        assert_eq!(told.over, Some((trick, Landed::Clean)), "{name}: {told:?}");
        assert!(!told.fell, "{name}: {told:?}");
    }
}

#[test]
fn holding_on_is_a_fall() {
    for (name, spin, flip) in [("Medium gap", 1.0, 0.0), ("Large table", 0.0, -1.0)] {
        let holds = true;
        let told = over(
            name,
            &Stunt {
                holds,
                ..stunt(spin, flip)
            },
        );
        assert!(told.fell, "{name}: {told:?}");
        assert!(
            matches!(told.over, Some((_, Landed::Bail))),
            "{name}: {told:?}"
        );
    }
}

/// Letting go too late swings past the front. The skier turns back and stands, but it
/// is not clean.
#[test]
fn a_little_too_late_is_sketchy_and_stands() {
    let mut wrong = Vec::new();
    for (name, spin, flip) in [
        ("Medium gap", 1.0, 0.0),
        ("Medium table", 1.0, 0.0),
        ("Large table", -1.0, 0.0),
        ("Large table", 0.0, -1.0),
        ("Large table", 0.0, 1.0),
    ] {
        for late in [0.1, 0.13, 0.16, 0.2] {
            let told = over(
                name,
                &Stunt {
                    late,
                    ..stunt(spin, flip)
                },
            );
            // A flip turns slower, so a tenth of a second is still good there.
            let good = flip != 0.0 && late == 0.1;
            let sketchy = matches!(told.over, Some((_, how)) if how == Landed::Sketchy
                || good && how == Landed::Clean);
            if !sketchy || told.fell {
                wrong.push(format!("{name} {spin} {flip} {late}: {told:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The hidden hand turns the skier and leaves the path alone.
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
        assert!(most < 0.35, "{spin} {flip}: {most:.3} m off the path");
    }
}

#[test]
fn tricks_have_the_names_skiers_use() {
    for (spins, flips, name) in [
        (1, 0, "360"),
        (-2, 0, "720"),
        (0, -1, "backflip"),
        (0, 1, "frontflip"),
        (0, -2, "double backflip"),
        (1, -1, "backflip 360"),
        (0, 0, ""),
    ] {
        assert_eq!(Trick { spins, flips }.name(), name);
    }
}
