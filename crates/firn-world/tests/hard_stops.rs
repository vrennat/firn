//! Hard stops at 55 to 70 mph on bumpy, icy ground, as the player made them.

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::SimEvent;
use firn_sim::snow::SnowTuning;
use firn_sim::weather::presets;
use firn_world::{World, mountains};
use glam::DVec3;

/// A line each: x, z, heading east and south, speed, and the stick and left
/// trigger over the milliseconds around the press.
const STOPS: &str = include_str!("hard_stops.txt");

/// The snow twists skis thrown across at speed with up to 300 N·m. They used
/// to come off within half a second of the press.
#[test]
fn a_hard_stop_at_speed_keeps_the_skis_on() {
    let mut world = World::build(&mountains()[0]).expect("Mount Firn");
    let icy = presets().into_iter().find(|p| p.name == "Boilerplate");
    world.apply_conditions(&icy.expect("Boilerplate"), &SnowTuning::default());
    let world = &world;
    let stop = |line: &str, side: f64, ski: SkiPreset| {
        let parts: Vec<&str> = line.split(' ').collect();
        let [x, z, east, south, speed] = [0, 1, 2, 3, 4].map(|i| parts[i].parse().unwrap());
        let spawn = Spawn {
            x,
            z,
            heading: DVec3::new(east, 0.0, south),
            speed,
        };
        let setup = Setup {
            ski,
            ..Setup::default()
        };
        let mut sim = Sim::new(world, spawn, setup);
        for part in parts[5].split(';') {
            let (ticks, axes) = part.split_once('*').unwrap();
            let (stick, left) = axes.split_once('/').unwrap();
            let [stick, left] = [stick, left].map(|v| v.parse::<f64>().unwrap());
            let steer = side * stick / f64::from(i16::MAX);
            let left = left / f64::from(u16::MAX);
            let input = InputFrame::from_axes(steer, 0.0, 0.0, left, Buttons::default());
            for _ in 0..ticks.parse::<usize>().unwrap() {
                sim.step(world, &input);
                let events = &sim.snapshot().events;
                if (events.iter()).any(|e| matches!(e, SimEvent::BindingRelease { .. })) {
                    return true;
                }
                if sim.fall().is_some() {
                    return false;
                }
            }
        }
        false
    };
    let (runs, lost) = std::thread::scope(|scope| {
        let runs: Vec<_> = STOPS
            .lines()
            .flat_map(|line| [(line, 1.0), (line, -1.0)])
            .flat_map(|(line, side)| {
                [SkiPreset::Powder, SkiPreset::AllMountain].map(|ski| (line, side, ski))
            })
            .map(|(line, side, ski)| scope.spawn(move || stop(line, side, ski)))
            .collect();
        let count = runs.len();
        let lost = runs
            .into_iter()
            .filter_map(|run| run.join().unwrap().then_some(()));
        (count, lost.count())
    });
    println!("{lost} of {runs} hard stops lost a ski");
    assert_eq!(lost, 0, "of {runs} hard stops");
}
