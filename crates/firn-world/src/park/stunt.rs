//! Robots that try tricks over the jumps of a park, with thumbs as late and as
//! uneven as a player's. Used by `examples/tricks.rs` and the tests.

use super::Track;
use crate::World;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::Pcg32;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::skier::{Grab, Landed, Trick};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};

/// What the robot is after.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stunt {
    /// Turns to the right, and forward. The thumb only knows which way.
    pub spin: f64,
    pub flip: f64,
    /// Speed over that of a skier who glides from the top.
    pub pace: f64,
    /// Crouches before the lip and flicks up there.
    pub pop: bool,
    /// Pushes the stick this long after the lip, s, or before it.
    pub push: f64,
    /// Lets go this long after the lip, s.
    pub until: f64,
    /// Never lets go.
    pub holds: bool,
    /// Holds the right stick over for this from a little after the lip until so long
    /// after it, s.
    pub grab: Option<(Grab, f64)>,
    /// Lets go of a flip so long after the game says to, s, and not at `until`.
    pub told: Option<f64>,
    /// One more tap: to the right and forward, when after the lip and for how long, s.
    pub tap: Option<([f64; 2], [f64; 2])>,
}

impl Stunt {
    pub fn trick(&self) -> Trick {
        Trick {
            spins: (2.0 * self.spin) as i8,
            flips: self.flip as i8,
            grab: self.grab.map(|(grab, _)| grab),
        }
    }
}

/// How it went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Told {
    pub air: f64,
    pub over: Option<(Trick, Landed)>,
    /// Turned to the right and forward at the end of the flight, rad.
    pub turned: [f64; 2],
    pub fell: bool,
    /// Speed just before the landing and a second after it, m/s.
    pub speed: [f64; 2],
}

/// A player's thumb: pushes about a tenth of a second after the lip and lets go a
/// little early or late.
pub fn thumbs(rng: &mut Pcg32, stunt: Stunt) -> Stunt {
    Stunt {
        push: 0.08 + 0.07 * rng.normal(),
        until: stunt.until + 0.07 * rng.normal(),
        pace: 1.0 + 0.04 * rng.normal(),
        pop: true,
        ..stunt
    }
}

/// The thumbs of a skier who comes up to a jump and does a [`Stunt`].
#[derive(Clone, Copy, Debug)]
pub struct Robot {
    stunt: Stunt,
    /// The lip, m down the hill, and speed there, m/s.
    at: f64,
    speed: f64,
    /// When the skier went over it.
    lip: Option<f64>,
    down: bool,
    told: Option<f64>,
}

impl Robot {
    pub fn new(track: &Track, index: usize, stunt: Stunt) -> Self {
        let feature = &track.features()[index];
        Self {
            stunt,
            at: feature.at,
            speed: feature.speed,
            lip: None,
            down: false,
            told: None,
        }
    }

    /// Where it starts from.
    pub fn spawn(&self, track: &Track, index: usize) -> Spawn {
        let z = self.at - 1.6 * self.speed;
        Spawn {
            x: track.way(z),
            z,
            heading: track.run_in(index).heading,
            speed: track.pace(z) * self.stunt.pace,
        }
    }

    pub fn drive(&mut self, s: &Snapshot) -> InputFrame {
        let foot = 0.5 * (s.boots[0].p.z + s.boots[1].p.z);
        let to_lip = (self.at - foot) / self.speed;
        if to_lip < 0.0 {
            self.lip.get_or_insert(s.time);
        }
        let since = self.lip.map_or(-to_lip, |lip| s.time - lip);
        self.down |= since > 0.3 && s.mode != SkierMode::Airborne;
        if s.trick.due {
            self.told.get_or_insert(s.time);
        }
        let until = match self.stunt.told {
            Some(late) => (self.told.zip(self.lip)).map_or(99.0, |(told, lip)| told - lip + late),
            None => self.stunt.until,
        };
        let mut stick = [0.0; 2];
        for (i, turns) in [self.stunt.spin, self.stunt.flip].into_iter().enumerate() {
            let done = !self.stunt.holds && since > until;
            if turns != 0.0 && since > self.stunt.push && !done && !self.down {
                stick[i] = turns.signum();
            }
        }
        if let Some((way, [at, long])) = self.stunt.tap
            && (at..at + long).contains(&since)
            && !self.down
        {
            stick = way;
        }
        let body = match to_lip {
            _ if !self.stunt.pop => 0.0,
            0.1..0.5 => -1.0,
            // Through the middle in a few hundredths, and up for a tenth.
            -0.04..0.06 => 1.0,
            _ => 0.0,
        };
        let (side, body) = match self.stunt.grab {
            Some((_, until)) if since < 0.25 || since > until || self.down => (0.0, body),
            Some((Grab::Safety, _)) => (0.0, -1.0),
            Some((Grab::TruckDriver, _)) => (0.0, 1.0),
            Some((Grab::Mute, _)) => (-1.0, 0.0),
            Some((Grab::Tail, _)) => (1.0, 0.0),
            None => (0.0, body),
        };
        InputFrame::from_axes(stick[0], stick[1], 0.0, 0.0, Buttons::default())
            .with_body(body, side)
    }
}

/// When to let go for a trick to come round over a jump: the middle of the longest
/// stretch of times at which a robot that pushes at `stunt.push` stands, and how long
/// that stretch is, s.
pub fn window(world: &World, track: &Track, index: usize, stunt: &Stunt) -> Option<[f64; 2]> {
    let step = 0.1;
    let stands = |k: usize| {
        let until = f64::from(k as u32) * step;
        let told = attempt(world, track, index, &Stunt { until, ..*stunt }, |_| {});
        !told.fell && told.over.is_some_and(|(trick, _)| trick == stunt.trick())
    };
    let (mut best, mut now) = ((0, 0), 0);
    for k in 1..25 {
        now = if stands(k) { now + 1 } else { 0 };
        if now > best.1 {
            best = (k, now);
        }
    }
    let (last, long) = best;
    let middle = last as f64 - 0.5 * (long as f64 - 1.0);
    (long > 0).then_some([middle * step, long as f64 * step])
}

/// Skis up to one jump, does the trick and skis on for a second and a half.
/// `each` sees every tick.
pub fn attempt(
    world: &World,
    track: &Track,
    index: usize,
    stunt: &Stunt,
    mut each: impl FnMut(&Snapshot),
) -> Told {
    let mut robot = Robot::new(track, index, *stunt);
    let mut sim = Sim::new(world, robot.spawn(track, index), Setup::default());
    let mut told = Told::default();
    let mut down = 0.0;
    for _ in 0..(12.0 / TICK) as usize {
        let s = sim.snapshot();
        let input = robot.drive(s);
        if s.trick.on {
            told.turned = s.trick.turned;
        }
        let speed = s.velocity.length();
        sim.step(world, &input);
        let s = sim.snapshot();
        each(s);
        for e in &s.events {
            if let SimEvent::Trick { trick, landed } = *e {
                told.over = Some((trick, landed));
            }
        }
        if s.mode == SkierMode::Crashed {
            told.fell = true;
            if told.air == 0.0 {
                told.air = robot.lip.map_or(0.0, |lip| s.time - lip);
            }
            break;
        }
        if robot.down {
            if told.air == 0.0 {
                told.air = s.time - robot.lip.unwrap_or(s.time);
                told.speed[0] = speed;
            }
            down += TICK;
            if down < 1.0 {
                told.speed[1] = s.velocity.length();
            }
            if down > 1.5 {
                break;
            }
        }
    }
    told
}
