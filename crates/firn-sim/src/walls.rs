//! A robot that rides from wall to wall the way a player with two keys does, and
//! an account of what came of it.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use glam::DVec3;

use crate::input::{Buttons, InputFrame};
use crate::math::{G, atan2, fabs, fmax, fmin, sqrt};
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
    mut watch: impl FnMut(&Sim, &InputFrame),
) -> Ride {
    let mut sim = Sim::with_tuning(terrain, spawn, setup, tune);
    let mut rider = Rider::new(keys);
    let mut out = Ride::default();
    let mut hit: Option<Hit> = None;
    let mut air = 0.0;
    let mut slow = 0.0;
    for _ in 0..(seconds / TICK) as usize {
        let input = rider.press(sim.snapshot(), terrain);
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
                break;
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
            if !out.hits.is_empty() && hit.is_none() {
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
        c.lean.to_degrees(),
        c.edge.to_degrees(),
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
