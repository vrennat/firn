//! The rail test bench: robot skiers go for every rail at many speeds, offsets
//! and angles, and tell whether they got on, how far they slid and how they
//! left. Used by `examples/rails.rs` and the tests.

use crate::World;
use firn_sim::grind::{Exit, Grind, Mode};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{G, atan2};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::terrain::Terrain;
use glam::{DQuat, DVec3};

/// What the robot does with the sticks. All but [`Trick::PopIn`] and [`Trick::Steer`] wait
/// for the rail.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Trick {
    /// Hands off.
    #[default]
    Glide,
    /// Taps to its side so many times.
    Taps(u8),
    /// Two taps to its side and two back.
    There,
    /// Holds the stick to its side for so many seconds.
    Hold(f64),
    /// Pops off the lip with the stick held, until so long after the skis are down.
    PopIn(f64),
    /// Crouches and flicks up on the rail.
    Pop(Flick),
    /// Steers onto the rail.
    Steer(Steer),
}

/// A stick that is over to its side before the skis are on the rail, or right after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steer {
    /// From so long before the start of the rail until so long after the skis are down, s.
    /// A first one of less than nothing is so long after they are down.
    pub over: [f64; 2],
    /// How far, 0 to 1.
    pub far: f64,
}

/// The two thumbs of a pop on a rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flick {
    /// The left stick goes over to its side so long after the flick and is let go so long
    /// after it, s, less than nothing before it.
    pub over: [f64; 2],
    /// Seconds of crouching before it.
    pub load: f64,
    /// In the last metre and not half way along.
    pub late: bool,
}

/// Longer than any rail.
pub const EVER: f64 = 99.0;

impl Flick {
    /// Half way along after a long crouch, with the stick over from here to there.
    pub fn over(from: f64, to: f64) -> Self {
        Self {
            over: [from, to],
            load: EVER,
            late: false,
        }
    }
}

impl Trick {
    pub fn all() -> [Self; 10] {
        let pop = |from, to| Self::Pop(Flick::over(from, to));
        [
            Self::Glide,
            Self::Taps(1),
            pop(0.0, 0.0),
            pop(-0.08, 0.1),
            Self::Hold(EVER),
            pop(-0.5, 0.3),
            Self::Taps(2),
            Self::PopIn(0.1),
            Self::Hold(0.6),
            Self::Pop(Flick {
                late: true,
                ..Flick::over(-0.5, 0.2)
            }),
        ]
    }
}

/// How a robot comes in.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub ski: SkiPreset,
    /// Speed over that of a skier who glides up to it, 10 m/s.
    pub pace: f64,
    /// Metres left of the start of the rail that the robot would pass if nobody
    /// helped, and degrees left of its direction.
    pub aside: f64,
    pub aim: f64,
    /// Comes in tails first.
    pub switch: bool,
    pub trick: Trick,
    /// Side of the trick as on the stick, -1 left and 1 right.
    pub side: f64,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            ski: SkiPreset::AllMountain,
            pace: 1.0,
            aside: 0.0,
            aim: 0.0,
            switch: false,
            trick: Trick::Glide,
            side: 1.0,
        }
    }
}

impl Entry {
    /// The try that the environment names: `PACE`, `ASIDE`, `AIM`, `SWITCH`, `SIDE`, `SKI`
    /// and `TRICK`, a number in [`Trick::all`]. `HOLD=0.4` holds the stick that long,
    /// `OVER=-0.1,0.2` pops with the stick over from 0.1 s before the flick to 0.2 s after
    /// it, after `LOAD` seconds of crouching and with `LATE=1` in the last metre.
    /// `STEER=0.2,0.1` has it over from 0.2 s before the rail until 0.1 s on it, `STEER=-0.03,0.4`
    /// from 0.03 s on it, `FAR=0.55` that far.
    pub fn from_env() -> Option<Self> {
        let text = |name: &str| std::env::var(name).ok();
        let number = |name: &str| text(name).and_then(|v| v.parse::<f64>().ok());
        let base = Self::default();
        let two = |name: &str| {
            let v = text(name)?;
            let (from, to) = v.split_once(',')?;
            Some([from.parse().ok()?, to.parse().ok()?])
        };
        let trick = match (number("HOLD"), two("STEER"), two("OVER")) {
            (Some(long), ..) => Trick::Hold(long),
            (_, Some(over), _) => Trick::Steer(Steer {
                over,
                far: number("FAR").unwrap_or(1.0),
            }),
            (.., Some(over)) => Trick::Pop(Flick {
                over,
                load: number("LOAD").unwrap_or(EVER),
                late: number("LATE").is_some(),
            }),
            _ => *Trick::all().get(number("TRICK").unwrap_or(0.0) as usize)?,
        };
        Some(Self {
            ski: *SkiPreset::ALL.get(number("SKI").unwrap_or(1.0) as usize)?,
            pace: number("PACE").unwrap_or(base.pace),
            aside: number("ASIDE").unwrap_or(base.aside),
            aim: number("AIM").unwrap_or(base.aim),
            switch: number("SWITCH").is_some_and(|v| v > 0.0),
            trick,
            side: number("SIDE").unwrap_or(base.side),
        })
    }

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
    /// Came down on it again after a pop there.
    pub again: bool,
    /// Seconds in the air after it, degrees turned there, + to the left, and how far to the
    /// left of its middle the skier comes down, m.
    pub air: f64,
    pub out: f64,
    pub beside: f64,
    /// Fell, and how far past the start of the rail, m.
    pub fell: Option<f64>,
    /// Most the skis lay across the rail, degrees, + to the left.
    pub across: [f64; 2],
    /// How far they turned on it, degrees, + to the left, and how far they were from
    /// straight along it when they left it.
    pub turned: f64,
    pub skew: f64,
    /// Most the shoulders were turned against the hips, degrees.
    pub wrung: f64,
    /// Rides away tails first.
    pub backward: bool,
    /// Farthest the body leaned off the rail, 0 to 1, and hardest push of the
    /// rail on both skis, over body weight and evened out over 20 ms.
    pub sway: f64,
    pub load: f64,
    /// Rode away over the snow for a second.
    pub away: bool,
}

/// Metres from the spawn to the start of the rail, and more of it for those who first
/// have to turn round.
pub const RUN_IN: f64 = 14.0;
const TURN_IN: f64 = 14.0;

/// Speed of a skier who glides up to a rail, m/s.
const PACE: f64 = 10.0;

/// The thumbs of a robot on its way over one rail.
#[derive(Clone, Copy, Debug)]
pub struct Robot {
    entry: Entry,
    /// Which rail, and how long it is.
    rail: usize,
    length: f64,
    /// Seconds since the start, on the rail and since the flick.
    time: f64,
    on: f64,
    flicked: Option<f64>,
}

impl Robot {
    pub fn new(entry: Entry, world: &World, rail: usize) -> Self {
        Self {
            entry,
            rail,
            length: world.rails()[rail].length(),
            time: 0.0,
            on: 0.0,
            flicked: None,
        }
    }

    /// The sticks for the next tick.
    pub fn step(&mut self, grind: &Grind) -> InputFrame {
        let there = grind.rail == self.rail && grind.mode == Mode::On;
        if there {
            self.on += TICK;
        }
        let mut buttons = Buttons::default();
        if self.entry.switch && (0.1..0.2).contains(&self.time) {
            buttons = Buttons::SWITCH;
        }
        let (side, on, along) = (self.entry.side, self.on, grind.s);
        let tap = |k: u8| (0..k).any(|k| (0.05..0.15).contains(&(on - 0.32 * f64::from(k))));
        let over = |yes: bool| if yes { side } else { 0.0 };
        let (steer, body) = match self.entry.trick {
            Trick::PopIn(_) if grind.mode == Mode::Aim && along > -7.0 => {
                let up = along > -2.0;
                (over(up), if up { 1.0 } else { -1.0 })
            }
            Trick::Pop(flick) => self.pop(flick, grind, there),
            Trick::Steer(Steer {
                over: [from, to],
                far,
            }) => {
                let near = grind.mode == Mode::Aim && -along < from * grind.speed;
                let yes = if self.on > 0.0 {
                    (-from..to).contains(&on)
                } else {
                    near
                };
                (over(yes) * far, 0.0)
            }
            _ if !there => (0.0, 0.0),
            Trick::Glide => (0.0, 0.0),
            Trick::PopIn(long) | Trick::Hold(long) => (over(on < long), 0.0),
            Trick::Taps(k) => (over(tap(k)), 0.0),
            Trick::There if tap(2) => (side, 0.0),
            Trick::There => (-over(tap(4)), 0.0),
        };
        self.time += TICK;
        InputFrame::from_axes(steer, 0.0, 0.0, 0.0, buttons).with_body(body, 0.0)
    }

    fn pop(&mut self, flick: Flick, grind: &Grind, there: bool) -> (f64, f64) {
        if let Some(since) = &mut self.flicked {
            *since += TICK;
        }
        if self.flicked.is_none() && !there {
            return (0.0, 0.0);
        }
        let at = if flick.late {
            self.length - 0.6
        } else {
            0.45 * self.length
        };
        let since = self.flicked.unwrap_or_else(|| {
            let ahead = (at - grind.s) / grind.speed.max(1.0);
            -ahead.max(0.1 - self.on)
        });
        if since >= 0.0 {
            self.flicked.get_or_insert(since);
        }
        let [from, to] = flick.over;
        let steer = if (from..to).contains(&since) {
            self.entry.side
        } else {
            0.0
        };
        let body = match since {
            _ if since < -flick.load => 0.0,
            _ if since < 0.0 => -1.0,
            _ if since < 0.1 => 1.0,
            _ => 0.0,
        };
        (steer, body)
    }
}

/// Where a robot starts.
pub fn approach(world: &World, index: usize, entry: &Entry) -> Spawn {
    let start = world.rails()[index].at(0.0);
    let along = DVec3::new(start.along.x, 0.0, start.along.z).normalize();
    let way = DQuat::from_rotation_y(entry.aim.to_radians()) * along;
    let at = start.p + DVec3::Y.cross(along) * entry.aside
        - way * (RUN_IN + if entry.switch { TURN_IN } else { 0.0 });
    Spawn {
        x: at.x,
        z: at.z,
        heading: way,
        speed: PACE * entry.pace,
    }
}

/// Goes for one rail. `look` sees every tick.
pub fn attempt(
    world: &World,
    index: usize,
    entry: &Entry,
    look: impl FnMut(&Sim, InputFrame),
) -> Told {
    attempt_with(world, index, entry, &SkierTuning::default(), look)
}

/// The same for a skier with other numbers.
pub fn attempt_with(
    world: &World,
    index: usize,
    entry: &Entry,
    tune: &SkierTuning,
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
    let mut sim = Sim::with_tuning(world, spawn, setup, tune.clone());
    let weight = sim.skier.mass() * G;
    let mut told = Told::default();
    let mut robot = Robot::new(*entry, world, index);
    let (mut load, mut down, mut last) = (0.0, 0.0, 0.0);
    let mut way = None;
    for _ in 0..(16.0 / TICK) as usize {
        let input = robot.step(&sim.skier.grind);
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
                SimEvent::RailOn { .. } => {
                    told.again |= told.exit.is_none() && robot.flicked.is_some_and(|t| t > 0.1);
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
            // Where the skis really are, whatever the rail believes.
            let f = rail.at(sim.skier.grind.s);
            let ski = snap.skis[0].pose.forward() + snap.skis[1].pose.forward();
            let yaw = atan2(ski.dot(f.left), ski.dot(f.along)).to_degrees();
            let from = way.replace(yaw).unwrap_or(yaw);
            if down == 0.0 && !(snow && told.exit.is_some()) {
                told.out += (yaw - from + 540.0).rem_euclid(360.0) - 180.0;
            }
            if snap.grind.on {
                last = sim.skier.grind.s;
                told.slid = last - first;
                told.speed[1] = snap.grind.speed;
                told.sway = told.sway.max(snap.grind.sway.abs());
                told.turned += std::mem::take(&mut told.out);
                told.skew = yaw.abs().min(180.0 - yaw.abs());
                let waist = snap.pelvis.q.conjugate() * snap.upper.q;
                let wrung = 2.0 * atan2(waist.y.abs(), waist.w.abs()).to_degrees();
                told.wrung = told.wrung.max(wrung);
                told.across = [told.across[0].min(yaw), told.across[1].max(yaw)];
            } else if down == 0.0 && !snow && told.exit.is_some() {
                told.air += TICK;
                let feet = (sim.skier.feet[0].pose.p + sim.skier.feet[1].pose.p) * 0.5;
                let near = rail.at(rail.nearest(feet, Some(last)));
                told.beside = (feet - near.p).dot(near.left);
            }
        }
        // A second on the snow after the rail, or beside it, is enough.
        let beyond = told.exit.is_some() || past > last + 1.0;
        if snow && beyond && past > 0.0 {
            down += TICK;
        }
        if down > 0.7 {
            told.away = true;
            let ski = snap.skis[0].pose.forward() + snap.skis[1].pose.forward();
            told.backward = ski.dot(snap.velocity) < 0.0;
            break;
        }
    }
    told
}
