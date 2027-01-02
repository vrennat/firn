//! Hands like a player's and the measuring of what the skis do with them.

use super::{Hills, Number, Try};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{G, atan2, clamp, fmax, wrap_angle};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::terrain::Terrain;
use glam::DVec3;
use std::collections::VecDeque;

pub const KMH: f64 = 3.6;

pub fn number(name: &'static str, unit: &'static str, notice: f64, value: f64) -> Number {
    Number {
        name,
        unit,
        notice,
        value,
    }
}

/// How far off the level direction `line` something goes, rad, + to the right.
pub fn off(way: DVec3, line: DVec3) -> f64 {
    // Left on the map is a positive turn about Y.
    -wrap_angle(atan2(way.x, way.z) - atan2(line.x, line.z))
}

/// A thumb on the left stick. It follows the eye late and needs a moment to cross over.
pub struct Thumb {
    late: f64,
    coming: VecDeque<f64>,
    at: f64,
}

/// Seconds from the middle to the edge of the stick.
const FLICK: f64 = 0.06;

impl Thumb {
    pub fn new(late: f64) -> Self {
        Self {
            late,
            coming: VecDeque::new(),
            at: 0.,
        }
    }

    /// Where the stick is, when the eye wants it there.
    pub fn follow(&mut self, want: f64) -> f64 {
        self.coming.push_back(want);
        if self.coming.len() as f64 * TICK > self.late {
            let want = self.coming.pop_front().unwrap_or(want);
            self.at += clamp(want - self.at, -TICK / FLICK, TICK / FLICK);
        }
        self.at
    }
}

/// The way down that the skier looks along: corners in metres east and south.
pub struct Way {
    points: Vec<(f64, f64)>,
    near: usize,
}

impl Way {
    /// Straight down the Test Hill.
    pub fn lane(x: f64) -> Self {
        let points = (0..700).map(|z| (x, f64::from(z))).collect();
        Self { points, near: 0 }
    }

    /// The line of a drop on the home mountain, from the start on.
    pub fn drop(hills: &Hills, drop: usize) -> Self {
        let m = hills.home.mountain();
        let points = std::iter::once(m.drops[drop].at).chain(m.route(drop));
        Self {
            points: points.collect(),
            near: 0,
        }
    }

    /// The level direction to a place on the line `ahead` metres farther down.
    pub fn look(&mut self, from: DVec3, ahead: f64) -> DVec3 {
        let far = |&(x, z): &(f64, f64)| (x - from.x) * (x - from.x) + (z - from.z) * (z - from.z);
        while let Some([a, b]) = self.points.get(self.near..self.near + 2)
            && far(b) <= far(a)
        {
            self.near += 1;
        }
        let i = (self.near + ahead as usize).min(self.points.len() - 1);
        let (x, z) = self.points[i];
        DVec3::new(x - from.x, 0., z - from.z).normalize_or(DVec3::Z)
    }

    /// `at` metres down the line and `aside` to its right.
    pub fn spawn(&self, at: usize, aside: f64, speed: f64) -> Spawn {
        let (a, b) = (self.points[at], self.points[at + 4]);
        let heading = DVec3::new(b.0 - a.0, 0., b.1 - a.1).normalize_or(DVec3::Z);
        Spawn {
            x: a.0 - heading.z * aside,
            z: a.1 + heading.x * aside,
            heading,
            speed,
        }
    }
}

/// Links turns: holds the stick over until the path points `across` radians away from
/// the way down, then the other way.
pub struct Links {
    pub stick: f64,
    pub across: f64,
    pub side: f64,
}

impl Links {
    pub fn want(&mut self, velocity: DVec3, line: DVec3) -> f64 {
        if off(velocity, line) * self.side > self.across {
            self.side = -self.side;
        }
        self.stick * self.side
    }
}

/// What a skier did, tick by tick.
#[derive(Default)]
pub struct Meter {
    pub time: f64,
    pub path: f64,
    pub top: f64,
    pub speed: f64,
    pub fell: bool,
    /// Seconds with both skis off the snow, and the longest of them in one go.
    pub air: f64,
    pub flight: f64,
    now: f64,
    /// Most load on both skis over body weight, evened out over 50 ms.
    pub load: f64,
    even: f64,
    /// Width and length of every bend, and the most sideways pull in it, g.
    bends: Vec<[f64; 3]>,
    bend: [f64; 3],
    side: f64,
    last: Option<f64>,
    pull: f64,
    /// Angle between the skis and the path, summed over the time on the snow.
    skid: [f64; 2],
}

impl Meter {
    /// `line` is the way down that the bends lie about.
    pub fn look(&mut self, sim: &Sim, line: DVec3) {
        let s = sim.snapshot();
        self.time += TICK;
        self.fell |= s.mode == SkierMode::Crashed;
        if self.fell {
            return;
        }
        let v = s.velocity;
        let flat = v.with_y(0.);
        self.speed = v.length();
        self.top = fmax(self.top, self.speed);
        self.path += self.speed * TICK;
        let load = s.skis[0].load + s.skis[1].load;
        if load < 20. {
            self.air += TICK;
            self.now += TICK;
            self.flight = fmax(self.flight, self.now);
        } else {
            self.now = 0.;
        }
        self.even += (load / (sim.skier.mass() * G) - self.even) * TICK / 0.05;
        self.load = fmax(self.load, self.even);

        let away = off(flat, line);
        let way = atan2(v.x, v.z);
        let turned = wrap_angle(way - self.last.replace(way).unwrap_or(way));
        self.pull += (self.speed * turned / TICK / G - self.pull) * TICK / 0.1;
        if away.signum() != self.side && self.bend[0] > 0.5 || self.side == 0. {
            // The first one starts from a straight run.
            if self.side != 0. {
                self.bends.push(self.bend);
            }
            self.side = away.signum();
            self.bend = [0.; 3];
        }
        let step = flat.length() * TICK;
        self.bend[0] += step * firn_sim::math::sin(away) * self.side;
        self.bend[1] += step * firn_sim::math::cos(away);
        self.bend[2] = fmax(self.bend[2], self.pull.abs());
        if load > 200. && self.speed > 2. {
            let slip = s.skis.map(|k| {
                let ahead = k.pose.forward().dot(v) / self.speed;
                firn_sim::math::acos(clamp(ahead.abs(), 0., 1.))
            });
            self.skid[0] += 0.5 * (slip[0] + slip[1]);
            self.skid[1] += 1.;
        }
    }

    /// Averages over the bends after the first: metres from side to side, metres down the
    /// hill for a turn to each side, and g.
    pub fn turns(&self) -> [f64; 3] {
        let all = self.bends.get(1..).unwrap_or_default();
        let n = fmax(all.len() as f64, 1.);
        let mean = |k: usize| all.iter().map(|b| b[k]).sum::<f64>() / n;
        [mean(0), 2. * mean(1), mean(2)]
    }

    /// Degrees that the skis lie across the path, on average.
    pub fn across(&self) -> f64 {
        (self.skid[0] / fmax(self.skid[1], 1.)).to_degrees()
    }
}

/// A new skier at the start of a ride.
pub fn skier(hills: &Hills, terrain: &dyn Terrain, spawn: Spawn) -> Sim {
    Sim::with_tuning(terrain, spawn, Setup::default(), hills.tune.clone())
}

pub fn sticks(steer: f64, go: f64, slow: f64) -> InputFrame {
    InputFrame::from_axes(steer, 0., go, slow, Buttons::default())
}

/// Links turns down a line for some seconds, or until a fall.
pub fn weave(
    sim: &mut Sim,
    terrain: &dyn Terrain,
    way: &mut Way,
    links: &mut Links,
    slow: f64,
    late: f64,
    seconds: f64,
) -> Meter {
    let mut thumb = Thumb::new(late);
    let mut meter = Meter::default();
    while meter.time < seconds && !meter.fell {
        let s = sim.snapshot();
        let line = way.look(s.com, 35.);
        let steer = thumb.follow(links.want(s.velocity, line));
        sim.step(terrain, &sticks(steer, 0., slow));
        meter.look(sim, line);
    }
    meter
}

/// Glides for a moment, then stops as hard as it goes: the trigger and the stick to one
/// side. Gives the metres and seconds from the press to a stand, and whether they fell.
pub fn stop(sim: &mut Sim, terrain: &dyn Terrain, how: &Try) -> [f64; 3] {
    let mut thumb = Thumb::new(how.late);
    let (mut path, mut time) = (0., 0.);
    while time < 20. {
        let steer = thumb.follow(how.side);
        let slow = f64::from(u8::from(time > how.late));
        sim.step(terrain, &sticks(steer, 0., slow));
        let s = sim.snapshot();
        time += TICK;
        path += s.velocity.length() * TICK;
        if s.mode == SkierMode::Crashed {
            return [path, time, 1.];
        }
        if s.velocity.length() < 1. {
            break;
        }
    }
    [path, time, 0.]
}

/// Whether the skier got back on the skis on this tick.
pub fn is_up(s: &Snapshot) -> bool {
    s.events.iter().any(|e| matches!(e, SimEvent::BackUp))
}
