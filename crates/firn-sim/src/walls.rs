//! A robot that rides from wall to wall the way a player with two keys does, and
//! an account of what came of it.

pub mod stunt;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use glam::DVec3;

use crate::input::{Buttons, InputFrame};

use crate::math::{G, Pcg32, atan2, fabs, fmax, fmin, sqrt};
use crate::sim::{Setup, Sim, Spawn, TICK};
use crate::skier::SkierTuning;
use crate::snapshot::{SimEvent, SkierMode, Snapshot};
use crate::terrain::Terrain;
use crate::transition::Form;

/// How the robot presses its keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    /// The stick while riding up a wall and coming back down it, always toward
    /// the lower end of the pipe.
    pub turn: f64,
    /// Height on the wall where the key changes, and seconds after touching the
    /// wall again until it is let go. A long time holds it across the floor.
    pub from: f64,
    pub hold: f64,
    /// Keeps the legs long from this far under the lip, m. Nothing if zero.
    pub pop: f64,
    /// Stick on the first way across the floor, to a wall.
    pub first: f64,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            turn: 1.0,
            from: 0.8,
            hold: 9.0,
            pop: 0.0,
            first: 0.0,
        }
    }
}

/// Presses keys the way a player does: all the way over, a little late, and not
/// always at the right moment. Made after the player's run of 2026-12-24.
#[derive(Clone, Debug)]
pub struct Player {
    pub habits: Habits,
    rng: Pcg32,
    /// The stick now, and the next one with the seconds until it is pressed.
    stick: f64,
    next: Option<(f64, f64)>,
    /// The wall it is on or came from: +1 to the left, going down.
    side: f64,
    climbing: bool,
    crossing: Crossing,
    /// Seconds since the stick last changed.
    since: f64,
    time: f64,
    done: bool,
}

/// How the player gets from one wall to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Crossing {
    /// Holds on, all the way to the other wall.
    Held,
    /// Already presses for the coming wall in the middle of the floor.
    Early,
    /// Lets the stick go on the floor.
    Loose,
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Habits {
    pub seed: u64,
    /// Seconds from seeing something to pressing the key.
    pub late: [f64; 2],
    /// Share of the crossings on which they press for the coming wall too early,
    /// and on which they let the stick go.
    pub early: f64,
    pub loose: f64,
    /// Share of the time that go is held, a second at a time.
    pub go: f64,
    /// Seconds without a wall after which they try the other way.
    pub patience: f64,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            seed: 1,
            late: [0.2, 0.3],
            early: 0.35,
            loose: 0.15,
            go: 0.33,
            patience: 1.3,
        }
    }
}

impl Player {
    pub fn new(habits: Habits) -> Self {
        Self {
            habits,
            rng: Pcg32::new(habits.seed, 77),
            stick: 0.0,
            next: None,
            side: 0.0,
            climbing: false,
            crossing: Crossing::Over,
            since: 0.0,
            time: 0.0,
            done: false,
        }
    }

    fn plan(&mut self, stick: f64) {
        let [soon, late] = self.habits.late;
        self.next = Some((self.rng.range(soon, late), stick));
    }

    /// The input for this tick.
    pub fn press(&mut self, s: &Snapshot, terrain: &dyn Terrain) -> InputFrame {
        self.time += TICK;
        self.since += TICK;
        let second = self.time as u64;
        let go = Pcg32::new(self.habits.seed ^ (second << 8), 5).range(0.0, 1.0) < self.habits.go;
        let go = f64::from(u8::from(go));
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let spot = terrain.spot(feet).filter(|p| p.top > 2.0);
        self.done |= spot.is_some_and(|p| p.left < 0.0);
        let Some(spot) = spot.filter(|_| !self.done) else {
            // Before the pipe, or let it run out behind it.
            let go = if self.done { 0.0 } else { go };
            return InputFrame::from_axes(0.0, 0.0, go, 0.0, Buttons::default());
        };
        let flying = s.skis.iter().all(|k| k.load < 20.0);
        let climb = s.velocity.dot(spot.up);
        let here = if spot.normal.cross(spot.down).y > 0.0 {
            1.0
        } else {
            -1.0
        };
        let low = spot.height < 0.12 * spot.top;
        if self.side == 0.0 && self.stick == 0.0 && self.next.is_none() {
            let first = if self.rng.range(0.0, 1.0) < 0.5 {
                1.0
            } else {
                -1.0
            };
            self.plan(first);
        }
        if !low && climb > 0.5 && !flying && !(self.climbing && self.side == here) {
            // Up a wall: turn back down the pipe.
            (self.side, self.climbing) = (here, true);
            self.plan(here);
        } else if self.climbing && low && !flying {
            self.climbing = false;
            self.since = 0.0;
            let dice = self.rng.range(0.0, 1.0);
            self.crossing = if dice < self.habits.early {
                Crossing::Early
            } else if dice < self.habits.early + self.habits.loose {
                Crossing::Loose
            } else {
                Crossing::Held
            };
            if self.crossing == Crossing::Loose {
                self.plan(0.0);
            }
        }
        if !self.climbing && self.crossing == Crossing::Early && here != self.side {
            // Past the middle: the other wall is nearer now.
            self.crossing = Crossing::Over;
            self.plan(here);
        }
        if !self.climbing && self.next.is_none() && self.since > self.habits.patience {
            let other = if self.stick == 0.0 { 1.0 } else { -self.stick };
            self.plan(other);
        }
        if let Some((wait, stick)) = &mut self.next {
            *wait -= TICK;
            if *wait <= 0.0 {
                (self.stick, self.since) = (*stick, 0.0);
                self.next = None;
            }
        }
        InputFrame::from_axes(self.stick, 0.0, go, 0.0, Buttons::default())
    }
}

/// One time up a wall.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    /// Seconds since the start, and metres down the shape.
    pub time: f64,
    pub at: f64,
    /// To the skier's left, going down.
    pub left: bool,
    /// Speed at the foot of the wall going up, at the lip or the highest point,
    /// and back at the foot, m/s.
    pub speed: [f64; 3],
    /// Highest the feet got over the lip, m. Negative if they stayed under it.
    pub over: f64,
    /// Seconds with both skis off the snow.
    pub air: f64,
    /// Where the skis came down: metres under the lip along the wall, how fast
    /// they went into the snow, m/s, and how far they pointed off the way they
    /// were going, rad.
    pub landing: f64,
    pub impact: f64,
    pub astray: f64,
    /// How far from square to the wall the body was at worst, rad.
    pub crooked: f64,
}

/// What came of one ride.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ride {
    pub hits: Vec<Hit>,
    /// Why and where it ended, if in a fall.
    pub fall: Option<(f64, String)>,
    /// Metres down the shape, and seconds.
    pub reached: f64,
    pub time: f64,
    pub speed: f64,
    /// When it came to the end of the pipe.
    pub done: Option<f64>,
}

impl Ride {
    /// The hits that were a flight and not a brush with the lip.
    pub fn airs(&self) -> impl Iterator<Item = &Hit> {
        self.hits.iter().filter(|h| h.over > 0.3 && h.air > 0.35)
    }
}

/// The robot and what it remembers from one tick to the next.
#[derive(Clone, Debug, Default)]
pub struct Rider {
    pub keys: Keys,
    /// The wall it is on: +1 to the left, going down.
    side: f64,
    climbing: bool,
    since: f64,
}

impl Rider {
    pub fn new(keys: Keys) -> Self {
        Self {
            keys,
            ..Self::default()
        }
    }

    /// The keys for this tick.
    pub fn press(&mut self, s: &Snapshot, terrain: &dyn Terrain) -> InputFrame {
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let Some(spot) = terrain.spot(feet) else {
            return InputFrame::default();
        };
        let flying = s.skis.iter().all(|k| k.load < 20.0);
        let climb = s.velocity.dot(spot.up);
        // Up the wall, or along it high up.
        let along = climb > -0.3 && spot.height > 0.25 * spot.top;
        if spot.height > self.keys.from && (climb > 0.5 || along) && !flying {
            let left = spot.normal.cross(spot.down).y;
            let side = if left > 0.0 { 1.0 } else { -1.0 };
            if side != self.side || !self.climbing {
                (self.side, self.climbing, self.since) = (side, true, 0.0);
            }
        }
        // The first turn starts where the walls are up.
        let high = terrain
            .shapes()
            .map_or(0.0, |all| all.list[spot.shape].plan.wall.height);
        let first = self.side == 0.0 && spot.top > 0.5 * high;
        let mut turn = if first { self.keys.first } else { 0.0 };
        let mut pop = 0.0;
        if self.climbing {
            if climb < 0.0 && !flying && spot.to_lip > 0.0 {
                self.since += TICK;
            }
            if self.since > self.keys.hold {
                self.climbing = false;
            }
            // Going up the wall on the left, the pipe goes on to the right.
            turn = self.keys.turn * self.side;
            // Down for the last metres before it, and up.
            if climb > 0.0 && self.keys.pop > 0.0 && spot.to_lip < self.keys.pop + 3.0 {
                pop = if spot.to_lip < self.keys.pop {
                    1.0
                } else {
                    -1.0
                };
            }
        }
        InputFrame::from_axes(turn, 0.0, 0.0, 0.0, Buttons::default()).with_body(pop, 0.0)
    }
}

/// Rides until the end of the shape, a fall or `seconds` are over. `watch` is
/// called after every tick.
pub fn ride(
    terrain: &dyn Terrain,
    spawn: Spawn,
    setup: Setup,
    tune: SkierTuning,
    keys: Keys,
    seconds: f64,
    watch: impl FnMut(&Sim, &InputFrame),
) -> Ride {
    let mut rider = Rider::new(keys);
    let press = |s: &Snapshot, t: &dyn Terrain| rider.press(s, t);
    let sim = Sim::with_tuning(terrain, spawn, setup, tune);
    ride_with(terrain, sim, press, seconds, false, watch)
}

/// The same with any keys. With `to_rest` it goes on after the end of the shape
/// until the skier stands.
pub fn ride_with(
    terrain: &dyn Terrain,
    mut sim: Sim,
    mut press: impl FnMut(&Snapshot, &dyn Terrain) -> InputFrame,
    seconds: f64,
    to_rest: bool,
    mut watch: impl FnMut(&Sim, &InputFrame),
) -> Ride {
    let mut out = Ride::default();
    let mut hit: Option<Hit> = None;
    let mut air = 0.0;
    let mut slow = 0.0;
    for _ in 0..(seconds / TICK) as usize {
        let input = press(sim.snapshot(), terrain);
        sim.step(terrain, &input);
        watch(&sim, &input);
        let s = sim.snapshot();
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let speed = s.velocity.length();
        out.time = s.time;
        out.speed = speed;
        slow = if speed < 0.7 { slow + TICK } else { 0.0 };
        let shapes = terrain.shapes();
        let spot = terrain.spot(feet);
        if let (Some(spot), Some(shapes)) = (&spot, shapes) {
            let shape = &shapes.list[spot.shape];
            out.reached = shape.local(feet.x, feet.z).0;
            // Where the walls sink away at the end, the ride is over.
            if let Form::Pipe {
                length, twin: None, ..
            } = shape.plan.form
                && out.reached > length - shape.plan.ends.1
            {
                out.done.get_or_insert(s.time);
                if !to_rest {
                    break;
                }
            }
        }
        if s.mode == SkierMode::Crashed {
            out.fall = Some((s.time, why(&sim, terrain)));
            break;
        }
        if slow > 2.0 {
            break;
        }
        let Some(spot) = spot else {
            // Off the shape it rode, or on the way to the next one.
            if !to_rest && !out.hits.is_empty() && hit.is_none() {
                break;
            }
            continue;
        };
        let climb = s.velocity.dot(spot.up);
        if hit.is_none() && spot.height > 0.25 * spot.top && spot.top > 1.0 && climb > 0.5 {
            hit = Some(Hit {
                time: s.time,
                at: out.reached,
                left: spot.normal.cross(spot.down).y > 0.0,
                speed: [speed, speed, 0.0],
                over: f64::NEG_INFINITY,
                ..Hit::default()
            });
        }
        let Some(h) = &mut hit else { continue };
        let touching = s.skis.iter().any(|k| k.load > 20.0);
        // Straight up from the lip once past it.
        let over = if spot.to_lip > 0.0 && spot.off < 0.6 {
            -spot.to_lip
        } else {
            fmax(feet.y - (spot.at.y + spot.top - spot.height), -spot.to_lip)
        };
        if over > h.over {
            h.over = over;
            h.speed[1] = speed;
        }
        let body = (s.upper.p - feet).normalize_or(DVec3::Y);
        if touching {
            if air > 0.15 {
                h.air = fmax(h.air, air);
                h.landing = spot.to_lip;
                h.impact = fmax(-s.velocity.dot(spot.normal), 0.0);
                let skis = s.skis[0].pose.forward() + s.skis[1].pose.forward();
                let flat = |v: DVec3| v.reject_from(spot.normal).normalize_or(spot.down);
                let (a, b) = (flat(skis), flat(s.velocity));
                h.astray = atan2(a.cross(b).dot(spot.normal), a.dot(b));
            }
            air = 0.0;
            // Leaning into a turn is not crooked. Falling along the skis is.
            let ahead = body.dot(s.skis[0].pose.forward());
            h.crooked = fmax(h.crooked, fabs(crate::math::asin(ahead.clamp(-1.0, 1.0))));
        } else {
            air += TICK;
        }
        if climb < 0.0 && spot.height < 0.25 * spot.top && touching {
            h.speed[2] = speed;
            out.hits.push(*h);
            hit = None;
        }
    }
    out
}

impl fmt::Display for Hit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{:5.1} s {:5.1} m {} foot {:4.1} top {:4.1} foot {:4.1} | over {:5.2} air {:4.2} | lands {:5.2} under, {:4.1} m/s in, {:4.0} deg off | crooked {:3.0}",
            self.time,
            self.at,
            if self.left { "L" } else { "R" },
            self.speed[0],
            self.speed[1],
            self.speed[2],
            self.over,
            self.air,
            self.landing,
            self.impact,
            self.astray.to_degrees(),
            self.crooked.to_degrees()
        )
    }
}

/// One line about this moment: where the skier is on the wall, how fast they go up
/// it and down the shape, their legs, where the body and the skis point (out of
/// the wall, up it, down the shape) and what the controller wants.
pub fn line(sim: &Sim, input: &InputFrame, terrain: &dyn Terrain) -> Option<String> {
    let s = sim.snapshot();
    let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
    let p = terrain.spot(feet)?;
    let c = &sim.skier.control;
    let f = &c.sense;
    let body = (s.upper.p - feet).normalize_or(DVec3::Y);
    let h = s.skis[0].pose.forward();
    let legs = &sim.skier.legs;
    Some(alloc::format!(
        "{:6.3} x{:6.1} z{:6.1} h{:5.2} lip{:6.2} off{:5.2} v{:5.1} up{:5.1} dn{:5.1} |{:5.0}{:5.0} legs{:5.2}{:5.2} |{:5.2}{:5.2}{:5.2} | ski{:5.2}{:5.2}{:5.2} | lean{:4.0}{:4.0} edge{:4.0} skid{:4.0} | {:4.1} {:3.1} fly {:4.2}",
        s.time,
        feet.x,
        feet.z,
        p.height,
        p.to_lip,
        p.off,
        s.velocity.length(),
        s.velocity.dot(p.up),
        s.velocity.dot(p.down),
        s.skis[0].load,
        s.skis[1].load,
        legs[0].length,
        legs[1].length,
        body.dot(p.normal),
        body.dot(p.up),
        body.dot(p.down),
        h.dot(p.up),
        h.dot(p.down),
        h.dot(p.normal),
        f.lean.to_degrees(),
        c.lean().to_degrees(),
        c.edge().to_degrees(),
        f.skid.to_degrees(),
        input.steer(),
        input.body(),
        sim.skier.ride.flight().map_or(-1.0, |f| f[1])
    ))
}

/// A few words on what went wrong.
fn why(sim: &Sim, terrain: &dyn Terrain) -> String {
    let s = &sim.skier;
    let at = s.feet[0].pose.p;
    let place = terrain.spot(at).map_or_else(
        || String::from("off the shape"),
        |p| {
            alloc::format!(
                "{:.1} m up, {:.1} to the lip, {:.2} off",
                p.height,
                p.to_lip,
                p.off
            )
        },
    );
    let c = &s.control.sense;
    let off = |e: &SimEvent| matches!(e, SimEvent::BindingRelease { .. });
    let place = if sim.snapshot().events.iter().any(off) {
        alloc::format!("a ski came off, {place}")
    } else {
        place
    };
    alloc::format!(
        "{place}; lean {:.0}, skid {:.0}, offset {:.2} {:.2} {:.2}",
        c.lean.to_degrees(),
        c.skid.to_degrees(),
        c.offset.x,
        c.offset.y,
        c.offset.z
    )
}

/// Height a speed is worth, m.
pub fn worth(speed: f64) -> f64 {
    speed * speed / (2.0 * G)
}

/// Average and spread.
pub fn spread(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let n = fmax(values.clone().count() as f64, 1.0);
    let mean = values.clone().sum::<f64>() / n;
    let off = values.map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
    (mean, sqrt(fmin(off, f64::MAX)))
}
