//! Robots that ski a course with the stick and the triggers a player has. Used by
//! `examples/course.rs` and the tests.

use super::Course;
use super::clock::{Event, Race, State};
use crate::World;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{atan2, clamp, fmax, fmin, hypot, sin};
use firn_sim::sim::{Setup, Sim, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::Snapshot;
use glam::DVec3;

/// How a robot skis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Racer {
    pub ski: SkiPreset,
    /// Seconds it looks ahead, and how hard it steers for what it sees.
    pub lead: f64,
    pub gain: f64,
    /// How much wider than the line it aims, as a share of the line's swing.
    pub wide: f64,
    /// Holds go below this speed, and slow above `most`, m/s.
    pub go: f64,
    pub most: f64,
    /// Nobody holds a line exactly: metres it wanders to each side of its own, and
    /// where in that wandering it starts, radians.
    pub wander: (f64, f64),
    /// Skis straight past these gates: the first, and how many.
    pub skip: (usize, usize),
}

impl Default for Racer {
    fn default() -> Self {
        Self {
            ski: SkiPreset::AllMountain,
            lead: 0.9,
            gain: 4.0,
            wide: 1.2,
            go: 60.0,
            most: 60.0,
            wander: (0.0, 0.0),
            skip: (0, 0),
        }
    }
}

/// How a run went.
#[derive(Clone, Debug, Default)]
pub struct Told {
    pub race: Race,
    /// The time that counts, for a run that got to the finish.
    pub time: Option<f64>,
    /// Numbers of the gates missed, counted from 1.
    pub missed: Vec<usize>,
    /// Metres down the course where the skier fell.
    pub fell: Option<f64>,
    /// Least room between the feet and the pole to turn around, m, at each gate.
    pub room: Vec<f64>,
    /// Speed at each gate, m/s.
    pub speeds: Vec<f64>,
    /// Share of the time that the stick was all the way over.
    pub full: f64,
    /// Where the feet were every 0.05 s, as metres down and left.
    pub path: Vec<(f64, f64)>,
}

impl Racer {
    /// Where it wants to be `s` metres down.
    fn aim(&self, course: &Course, s: f64) -> f64 {
        let (from, count) = self.skip;
        if count > 0 {
            let edge = |i: usize| course.gates.get(i).map_or(course.finish, |g| g.at);
            let a = if from == 0 {
                course.start
            } else {
                edge(from - 1)
            };
            let b = edge(from + count);
            if (a..b).contains(&s) {
                let (ua, ub) = (course.line.at(a).0, course.line.at(b).0);
                return ua + (ub - ua) * (s - a) / (b - a);
            }
        }
        let (off, from) = self.wander;
        course.line.at(s).0 * self.wide + off * sin(s * 0.11 + from)
    }

    /// What it does with the stick and the triggers now. `near` is how far down the
    /// course it is, and is kept up to date.
    pub fn input(&self, course: &Course, s: &Snapshot, near: &mut f64) -> InputFrame {
        let v = DVec3::new(s.velocity.x, 0.0, s.velocity.z);
        let speed = v.length();
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let (down, _) = course.way.find((feet.x, feet.z), *near);
        *near = down;
        let ahead = down + fmax(self.lead * speed, 2.5);
        let (x, z) = course.way.at(ahead, self.aim(course, ahead));
        let off = atan2(x - feet.x, z - feet.z) - atan2(v.x, v.z);
        // Left on the map is a negative stick.
        let steer = clamp(-self.gain * off, -1.0, 1.0);
        let go = f64::from(speed < self.go);
        let slow = fmin(fmax(speed - self.most, 0.0), 1.0);
        InputFrame::from_axes(steer, 0.0, go, slow, Buttons::default())
    }

    /// Skis a course from the start to the finish, or until it falls.
    pub fn ski(&self, world: &World, course: &Course) -> Told {
        let mut near = 0.0;
        run(world, course, self.ski, |s| {
            self.input(course, s, &mut near)
        })
    }
}

/// Skis a course from the start to the finish, or until the skier falls, with what
/// `input` does with the stick and the triggers.
pub(super) fn run(
    world: &World,
    course: &Course,
    ski: SkiPreset,
    mut input: impl FnMut(&Snapshot) -> InputFrame,
) -> Told {
    let setup = Setup {
        ski,
        ..Setup::default()
    };
    let mut sim = Sim::with_tuning(world, course.spawn(), setup, SkierTuning::default());
    let mut told = Told {
        room: vec![f64::MAX; course.gates.len()],
        ..Told::default()
    };
    let mut race = Race::default();
    let (mut near, mut full) = (0.0, 0);
    for tick in 0..(150.0 / TICK) as usize {
        let input = input(sim.snapshot());
        sim.step(world, &input);
        full += usize::from(input.steer.unsigned_abs() > i16::MAX as u16 / 2);
        let s = sim.snapshot();
        let mut passed = Vec::new();
        race.look(course, s, &mut |event| match event {
            Event::Missed(i) => {
                told.missed.push(i + 1);
                passed.push(i);
            }
            Event::Passed(i) => passed.push(i),
            _ => {}
        });
        told.speeds
            .extend(passed.iter().map(|_| s.velocity.length()));
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let at = course.way.find((feet.x, feet.z), near);
        near = at.0;
        for (gate, room) in course.gates.iter().zip(&mut told.room) {
            let (x, z) = gate.poles[0];
            *room = room.min(hypot(feet.x - x, feet.z - z));
        }
        told.full = full as f64 / (tick + 1) as f64;
        if tick % 50 == 0 {
            told.path.push(at);
        }
        if sim.fall().is_some() {
            told.fell = Some(at.0);
            break;
        }
        if race.state == State::Done {
            told.time = Some(race.time(course));
            break;
        }
    }
    told.race = race;
    told
}
