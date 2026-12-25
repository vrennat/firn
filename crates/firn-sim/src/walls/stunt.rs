//! A robot that tries a trick over the lip, with thumbs as late and as uneven as a
//! player's, and an account of how it went.

use glam::DVec3;

use crate::input::{Buttons, InputFrame};
use crate::math::{Pcg32, atan2};
use crate::sim::{Sim, TICK};
use crate::skier::{Landed, Trick};
use crate::snapshot::{SimEvent, SkierMode, Snapshot};
use crate::terrain::Terrain;

use super::{Habits, Player};

/// What the robot is after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stunt {
    /// The wall on which it tries, counted from 1.
    pub wall: usize,
    /// The left stick over the lip: ahead of the turn that a plain air makes anyway is
    /// positive, and against it negative. And ahead, or back.
    pub spin: f64,
    pub flip: f64,
    /// Crouches on the way up and flicks up at the lip.
    pub pop: bool,
    /// Pushes the stick this long after the lip, s, and lets go that long after it.
    pub push: f64,
    pub until: f64,
}

impl Default for Stunt {
    fn default() -> Self {
        Self {
            wall: 2,
            spin: 1.0,
            flip: 0.0,
            pop: true,
            push: 0.05,
            until: 9.0,
        }
    }
}

impl Stunt {
    /// The same by a player's thumb: it pushes about a tenth of a second after the lip,
    /// or a little before it, and lets go a little early or late.
    pub fn by_thumb(self, rng: &mut Pcg32) -> Self {
        Self {
            push: 0.05 + 0.07 * rng.normal(),
            until: self.until + 0.07 * rng.normal(),
            ..self
        }
    }
}

/// How it went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    /// Seconds in the air, and metres over the lip.
    pub air: f64,
    pub over: f64,
    pub trick: Option<(Trick, Landed)>,
    /// Turned to the right and forward at the end of the flight, rad.
    pub turned: [f64; 2],
    /// How far the skis pointed off the way they went when they came down, rad.
    pub astray: f64,
    /// When it fell, seconds after the landing.
    pub fell: Option<f64>,
    /// Never got over the lip of that wall.
    pub short: bool,
    /// Speed just before the landing and a second after it, m/s.
    pub speed: [f64; 2],
}

/// Its keys: those of a [`Player`], and the trick on one wall.
#[derive(Clone, Debug)]
pub struct Stunter {
    stunt: Stunt,
    player: Player,
    /// Walls so far, and whether it is on the way up one.
    walls: usize,
    up: bool,
    /// Seconds since the lip of that wall, and whether it is down again.
    lip: Option<f64>,
    down: bool,
    /// Which way a plain air turns there, 1 to the right.
    natural: f64,
}

impl Stunter {
    pub fn new(stunt: Stunt, habits: Habits) -> Self {
        Self {
            stunt,
            player: Player::new(habits),
            walls: 0,
            up: false,
            lip: None,
            down: false,
            natural: 0.0,
        }
    }

    pub fn press(&mut self, s: &Snapshot, terrain: &dyn Terrain) -> InputFrame {
        let plain = self.player.press(s, terrain);
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let Some(spot) = terrain.spot(feet) else {
            return plain;
        };
        let climb = s.velocity.dot(spot.up);
        let touching = s.skis.iter().any(|k| k.load > 20.0);
        let up = climb > 2.0 && spot.height > 0.25 * spot.top && touching;
        if up && !self.up {
            self.walls += 1;
            self.natural = spot.normal.cross(spot.down).y.signum();
        }
        self.up = if touching {
            climb > 0.0 && (up || self.up)
        } else {
            self.up
        };
        if self.walls != self.stunt.wall || self.down {
            return plain;
        }
        if spot.to_lip <= 0.0 {
            self.lip.get_or_insert(0.0);
        }
        let Some(since) = &mut self.lip else {
            let body = match spot.to_lip / climb.max(0.5) {
                _ if !self.stunt.pop => 0.0,
                t if t < 0.06 => 1.0,
                t if (0.1..0.45).contains(&t) => -1.0,
                _ => 0.0,
            };
            let to_lip = spot.to_lip / climb.max(0.5);
            let early = self.up && -to_lip > self.stunt.push;
            let [x, y] = if early {
                self.stick()
            } else {
                [plain.steer(), 0.0]
            };
            return InputFrame::from_axes(x, y, plain.go(), 0.0, Buttons::default())
                .with_body(body, 0.0);
        };
        *since += TICK;
        let since = *since;
        if since > 0.4 && touching {
            self.down = true;
            return plain;
        }
        // Up for a tenth of a second.
        let body = f64::from(u8::from(self.stunt.pop && since < 0.04));
        let [x, y] = if since > self.stunt.until {
            [0.0; 2]
        } else if since > self.stunt.push {
            self.stick()
        } else {
            [plain.steer(), 0.0]
        };
        InputFrame::from_axes(x, y, plain.go(), 0.0, Buttons::default()).with_body(body, 0.0)
    }

    fn stick(&self) -> [f64; 2] {
        [self.stunt.spin * self.natural, self.stunt.flip]
    }
}

/// Rides down to that wall, does the trick and goes on for three seconds.
pub fn attempt(
    terrain: &dyn Terrain,
    mut sim: Sim,
    stunt: Stunt,
    habits: Habits,
    mut each: impl FnMut(&Sim, &InputFrame),
) -> Told {
    let mut robot = Stunter::new(stunt, habits);
    if !robot.ride_to_lip(terrain, &mut sim, &mut each) {
        return Told {
            short: true,
            ..Told::default()
        };
    }
    robot.finish(terrain, sim, each)
}

impl Stunter {
    /// Until it is over the lip of its wall. False if it never gets there.
    pub fn ride_to_lip(
        &mut self,
        terrain: &dyn Terrain,
        sim: &mut Sim,
        mut each: impl FnMut(&Sim, &InputFrame),
    ) -> bool {
        for _ in 0..(40.0 / TICK) as usize {
            let input = self.press(sim.snapshot(), terrain);
            sim.step(terrain, &input);
            each(sim, &input);
            if self.lip.is_some() {
                return true;
            }
            if sim.snapshot().mode == SkierMode::Crashed {
                return false;
            }
        }
        false
    }

    /// The same robot, but it lets go at another moment.
    pub fn letting_go(&self, until: f64) -> Self {
        let mut other = self.clone();
        other.stunt.until = until;
        other
    }

    /// The trick, the landing and three seconds more.
    pub fn finish(
        mut self,
        terrain: &dyn Terrain,
        mut sim: Sim,
        mut each: impl FnMut(&Sim, &InputFrame),
    ) -> Told {
        let mut told = Told::default();
        let mut down = 0.0;
        while down < 3.0 && told.air < 8.0 {
            let input = self.press(sim.snapshot(), terrain);
            sim.step(terrain, &input);
            each(&sim, &input);
            let s = sim.snapshot();
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let spot = terrain.spot(feet);
            for e in &s.events {
                if let SimEvent::Trick { trick, landed } = *e {
                    told.trick = Some((trick, landed));
                }
            }
            if !self.down {
                told.air += TICK;
                told.speed[0] = s.velocity.length();
                told.over = spot.map_or(told.over, |p| told.over.max(p.over));
                if s.trick.on {
                    told.turned = s.trick.turned;
                }
            } else {
                if down == 0.0
                    && let Some(p) = spot
                {
                    let flat = |v: DVec3| v.reject_from(p.normal);
                    let skis = flat(s.skis[0].pose.forward() + s.skis[1].pose.forward());
                    let way = flat(s.velocity);
                    told.astray = atan2(skis.cross(way).dot(p.normal), skis.dot(way));
                }
                down += TICK;
                if down < 1.0 {
                    told.speed[1] = s.velocity.length();
                }
            }
            if s.mode == SkierMode::Crashed {
                told.fell = Some(down);
                break;
            }
        }
        told
    }
}
