//! The rail test bench: robot skiers go for every rail at many speeds, offsets
//! and angles, and tell whether they got on, how far they slid and how they
//! left. Used by `examples/rails.rs` and the tests.

use crate::World;
use firn_sim::grind::{Exit, Mode};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::terrain::Terrain;
use glam::{DQuat, DVec3};

/// What the robot does with the keys on the rail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trick {
    /// Hands off.
    #[default]
    Glide,
    /// Taps left, then right twice: across, back, and across the other way.
    Turns,
    /// Pops off half way along.
    Pop,
    /// Pops off to the left half way along.
    PopLeft,
    /// Holds right until off the side.
    Hold,
}

impl Trick {
    pub const ALL: [Self; 5] = [
        Self::Glide,
        Self::Turns,
        Self::Pop,
        Self::PopLeft,
        Self::Hold,
    ];
}

/// How a robot comes in.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub ski: SkiPreset,
    /// Speed over that of a skier who glides from the top.
    pub pace: f64,
    /// Metres left of the start of the rail that the robot would pass if nobody
    /// helped, and degrees left of its direction.
    pub aside: f64,
    pub aim: f64,
    pub trick: Trick,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            ski: SkiPreset::AllMountain,
            pace: 1.0,
            aside: 0.0,
            aim: 0.0,
            trick: Trick::Glide,
        }
    }
}

impl Entry {
    /// What a player does who has skied the lane once: near the middle, about
    /// straight, a bit slow or fast.
    pub fn normal() -> Vec<Self> {
        let mut all = Vec::new();
        for pace in [0.85, 1.0, 1.15] {
            for (aside, aim) in [
                (0.0, 0.0),
                (-0.15, -3.0),
                (0.15, 3.0),
                (-0.15, 3.0),
                (0.15, -3.0),
            ] {
                all.push(Self {
                    pace,
                    aside,
                    aim,
                    ..Self::default()
                });
            }
        }
        all
    }
    /// Forty centimetres to the side, or ten degrees off.
    pub fn rough() -> Vec<Self> {
        let mut all = Vec::new();
        for pace in [0.85, 1.0, 1.15] {
            for side in [-1.0, 1.0] {
                all.push(Self {
                    pace,
                    aside: 0.4 * side,
                    ..Self::default()
                });
                all.push(Self {
                    pace,
                    aim: 10.0 * side,
                    ..Self::default()
                });
            }
        }
        all
    }
    /// Far off the line, at a sharp angle, much too slow or much too fast.
    pub fn wild() -> Vec<Self> {
        let mut all = Vec::new();
        for (pace, aside, aim) in [
            (0.5, 0.0, 0.0),
            (1.5, 0.0, 0.0),
            (1.0, 1.2, 0.0),
            (1.0, -1.2, 0.0),
            (1.0, 1.8, 0.0),
            (1.0, -1.8, 0.0),
            (1.0, 0.0, 20.0),
            (1.0, 0.0, -20.0),
            (1.2, 0.0, 30.0),
            (1.2, 0.0, -30.0),
            (1.3, 0.8, -15.0),
            (1.3, -0.8, 15.0),
        ] {
            all.push(Self {
                pace,
                aside,
                aim,
                ..Self::default()
            });
        }
        all
    }
}

/// How one try went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Told {
    /// Got onto the rail, how far along it, and how far from its middle, m.
    pub on: Option<f64>,
    pub off_middle: f64,
    /// Metres slid along it.
    pub slid: f64,
    /// Speed onto it and off it, m/s.
    pub speed: [f64; 2],
    pub exit: Option<Exit>,
    /// Seconds in the air after it.
    pub air: f64,
    /// Fell, and how far past the start of the rail, m.
    pub fell: Option<f64>,
    /// Most the skis lay across the rail, degrees, + to the left.
    pub across: [f64; 2],
    /// Farthest the body leaned off the rail, 0 to 1, and hardest push of the
    /// rail on both skis, over body weight and evened out over 20 ms.
    pub sway: f64,
    pub load: f64,
    /// Rode away over the snow for a second.
    pub away: bool,
}

/// Metres from the spawn to the start of the rail.
pub const RUN_IN: f64 = 14.0;

/// Speed of a skier who glides to here from the top of a lane, m/s.
pub fn pace(world: &World, x: f64, z: f64) -> f64 {
    let track = (world.park().iter())
        .flat_map(|p| p.tracks())
        .find(|t| (x - t.plan.x).abs() <= t.plan.half);
    track.map_or(10.0, |t| t.pace(z))
}

/// The keys of a robot at a rail, `along` metres and `on` seconds on it.
pub fn keys(trick: Trick, along: f64, length: f64, on: f64) -> InputFrame {
    let half = 0.45 * length;
    let tap = |at: f64| (at..at + 0.12).contains(&on);
    // Down for the way before it, or a moment for those who come down past it, and up.
    let flick = if along > half && on > 0.1 { 1.0 } else { -1.0 };
    let (steer, extend) = match trick {
        Trick::Glide => (0.0, 0.0),
        Trick::Turns if tap(0.05) => (-1.0, 0.0),
        Trick::Turns if tap(0.55) || tap(0.75) => (1.0, 0.0),
        Trick::Turns => (0.0, 0.0),
        Trick::Pop => (0.0, flick),
        Trick::PopLeft => (if along > half - 0.4 { -1.0 } else { 0.0 }, flick),
        Trick::Hold => (1.0, 0.0),
    };
    InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default()).with_body(extend, 0.0)
}

/// Where a robot starts.
pub fn approach(world: &World, index: usize, entry: &Entry) -> Spawn {
    let start = world.rails()[index].at(0.0);
    let along = DVec3::new(start.along.x, 0.0, start.along.z).normalize();
    let way = DQuat::from_rotation_y(entry.aim.to_radians()) * along;
    let at = start.p + DVec3::Y.cross(along) * entry.aside - way * RUN_IN;
    Spawn {
        x: at.x,
        z: at.z,
        heading: way,
        speed: pace(world, at.x, at.z) * entry.pace,
    }
}

/// Goes for one rail. `look` sees every tick.
pub fn attempt(
    world: &World,
    index: usize,
    entry: &Entry,
    mut look: impl FnMut(&Sim, InputFrame),
) -> Told {
    let rail = &world.rails()[index];
    let start = rail.at(0.0);
    let along = DVec3::new(start.along.x, 0.0, start.along.z).normalize();
    let spawn = approach(world, index, entry);
    let setup = Setup {
        ski: entry.ski,
        ..Setup::default()
    };
    let mut sim = Sim::with_tuning(world, spawn, setup, SkierTuning::default());
    let weight = sim.skier.mass() * firn_sim::math::G;
    let mut told = Told::default();
    let (mut load, mut on, mut down, mut last) = (0.0, 0.0, 0.0, 0.0);
    for _ in 0..(14.0 / TICK) as usize {
        let g = &sim.skier.grind;
        let (s, here) = (g.s, g.rail == index && g.mode == Mode::On);
        let input = if here {
            on += TICK;
            keys(entry.trick, s, rail.length(), on)
        } else {
            InputFrame::default()
        };
        sim.step(world, &input);
        look(&sim, input);
        let snap = sim.snapshot();
        assert!(snap.com.is_finite(), "{}: {entry:?} broke", rail.plan.name);
        let past = (snap.com - start.p).dot(along);
        if snap.mode == SkierMode::Crashed {
            told.fell = Some(past);
            break;
        }
        for event in &snap.events {
            match event {
                SimEvent::RailOn { .. } if told.on.is_none() => {
                    told.on = Some(sim.skier.grind.s);
                    told.speed[0] = snap.grind.speed;
                    let foot = (sim.skier.feet[0].pose.p + sim.skier.feet[1].pose.p) * 0.5;
                    let f = rail.at(sim.skier.grind.s);
                    told.off_middle = (foot - f.p).dot(f.left);
                }
                SimEvent::RailOff { exit, .. } => told.exit = Some(*exit),
                _ => {}
            }
        }
        let snow = snap.skis[0].load + snap.skis[1].load > 60.0;
        if let Some(first) = told.on {
            let both = snap.grind.load[0] + snap.grind.load[1];
            load += (both / weight - load) * TICK / 0.02;
            told.load = told.load.max(load);
            if snap.grind.on {
                last = sim.skier.grind.s;
                told.slid = last - first;
                told.speed[1] = snap.grind.speed;
                told.sway = told.sway.max(snap.grind.sway.abs());
                let yaw = snap.grind.yaw.to_degrees();
                told.across = [told.across[0].min(yaw), told.across[1].max(yaw)];
            } else if snap.grind.stance > 0.0 && !snow && told.exit.is_some() {
                told.air += TICK;
            }
        }
        // A second on the snow after the rail, or beside it, is enough.
        let beyond = told.exit.is_some() || past > last + 1.0;
        if snow && beyond && past > 0.0 {
            down += TICK;
        }
        if down > 0.7 {
            told.away = true;
            break;
        }
    }
    told
}
