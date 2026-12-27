//! The jump test bench: robot skiers ride every part of the park and tell how
//! it went. Used by `examples/park.rs` and the tests.

use super::Track;
use super::line::{Feature, Sort};
use crate::World;
use crate::leaps::Way;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{G, atan2, clamp};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::terrain::Terrain;
use glam::DVec3;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How a robot comes in.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub ski: SkiPreset,
    /// Speed over that of a skier who glides from the top.
    pub pace: f64,
    /// Metres left of the middle, and degrees left of straight.
    pub aside: f64,
    pub aim: f64,
    /// A full press of a steering key for a tenth of a second, half a second
    /// before the lip: -1, 0 or 1.
    pub tap: f64,
    /// Stands up fast at the lip to fly higher.
    pub pop: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            ski: SkiPreset::AllMountain,
            pace: 1.0,
            aside: 0.0,
            aim: 0.0,
            tap: 0.0,
            pop: false,
        }
    }
}

impl Entry {
    /// Too slow and too fast, and every small steering mistake.
    pub fn all() -> Vec<Self> {
        let mut all: Vec<Self> = [0.85, 0.925, 1.0, 1.075, 1.15]
            .map(|pace| Self {
                pace,
                ..Self::default()
            })
            .into();
        for side in [-1.0, 1.0] {
            let own = Self::default();
            all.push(Self {
                aside: 1.5 * side,
                ..own
            });
            all.push(Self {
                aim: 3.0 * side,
                ..own
            });
            all.push(Self { tap: side, ..own });
        }
        all.extend([1.0, 1.15].map(|pace| Self {
            pace,
            pop: true,
            ..Self::default()
        }));
        all
    }
}

/// How one try at a part went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Told {
    /// Speed at the lip, m/s, and over that of the plan.
    pub speed: f64,
    pub pace: f64,
    /// Longest time off the snow, s, how high over it, m, and how far it
    /// carried past the lip, m.
    pub air: f64,
    pub high: f64,
    pub far: f64,
    /// Fall onto the flat that lands as hard, m, and most load over body
    /// weight in the half second after touchdown, evened out over 50 ms.
    pub fall: f64,
    pub load: f64,
    /// Metres past the lip where the skier fell.
    pub fell: Option<f64>,
    /// A binding opened, or the body touched the snow.
    pub ski_off: bool,
    /// Farthest from the middle of the track, m, and highest over it, m.
    pub wide: f64,
    pub up: f64,
    /// Got to the end of the part.
    pub through: bool,
}

/// Both skis carry the skier.
fn standing(sim: &Sim) -> bool {
    let skis = &sim.snapshot().skis;
    skis[0].load.min(skis[1].load) > 0.2 * sim.skier.mass() * G
}

/// Steers for a point ahead on the middle of the track, as a player would.
fn follow(track: &Track, sim: &Sim) -> f64 {
    let s = sim.snapshot();
    let v = DVec3::new(s.velocity.x, 0.0, s.velocity.z);
    let ahead = clamp(0.75 * v.length(), 5.0, 14.0);
    let (dx, dz) = (track.way(s.com.z + ahead) - s.com.x, ahead);
    let off = atan2(dx, dz) - atan2(v.x, v.z);
    // Left on the map is a negative stick.
    clamp(-3.0 * off, -1.0, 1.0)
}

/// Rides a halfpipe from wall to wall, turning back at a share of its half
/// width. `side` is the wall ahead.
fn swing(track: &Track, sim: &Sim, half: f64, turn_at: f64, side: &mut f64) -> f64 {
    let s = sim.snapshot();
    let u = (s.com.x - track.middle(s.com.z)) / half;
    if u * *side > turn_at {
        *side = -*side;
    }
    let off = *side * 0.65 - atan2(s.velocity.x, s.velocity.z);
    clamp(-1.6 * off, -1.0, 1.0)
}

/// Standing relaxed with the steering at `steer`, -1 to 1.
pub fn stick(steer: f64) -> InputFrame {
    InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default())
}

/// Steers through the parts that need it, and lines up for the next one.
pub struct Rider<'a> {
    track: &'a Track,
    side: f64,
    /// Adds to how high up the walls of a pipe the skier goes.
    bold: f64,
}

impl<'a> Rider<'a> {
    pub fn new(track: &'a Track, bold: f64) -> Self {
        Self {
            track,
            side: 1.0,
            bold,
        }
    }
    /// None for hands off, as on every takeoff and in the air.
    pub fn steer(&mut self, sim: &Sim) -> Option<f64> {
        let (track, z) = (self.track, sim.snapshot().com.z);
        let on = track
            .features()
            .iter()
            .find(|f| (f.start..f.end).contains(&z));
        match on.map(|f| (f, &f.sort)) {
            Some((_, Sort::Turns { .. } | Sort::Hit { .. })) => Some(follow(track, sim)),
            Some((f, Sort::Pipe { half, .. })) if (f.at..f.end - 20.0).contains(&z) => {
                let turn_at = 0.55 + 0.1 * self.bold;
                Some(swing(track, sim, *half, turn_at, &mut self.side))
            }
            Some((_, Sort::Pipe { .. })) => Some(follow(track, sim)),
            // Down again, with time to line up for what comes next.
            Some((f, Sort::Jump(jump))) if z > f.at + 1.2 * jump.distance && standing(sim) => {
                Some(0.5 * follow(track, sim))
            }
            Some(_) => None,
            None => Some(0.5 * follow(track, sim)),
        }
    }
}

/// Watches a skier over one part.
struct Watch {
    told: Told,
    lip: f64,
    plan: f64,
    air: f64,
    high: f64,
    landed: f64,
    /// Load over body weight.
    load: f64,
    weight: f64,
}

impl Watch {
    fn new(feature: &Feature, sim: &Sim) -> Self {
        Self {
            told: Told::default(),
            lip: feature.at,
            plan: feature.speed,
            air: 0.0,
            high: 0.0,
            landed: 1.0,
            load: 1.0,
            weight: sim.skier.mass() * G,
        }
    }

    fn look(&mut self, world: &World, track: &Track, sim: &Sim) {
        let s = sim.snapshot();
        let foot = (s.boots[0].p + s.boots[1].p) * 0.5;
        let past = foot.z - self.lip;
        if past > 0.0 {
            let middle = track.middle(foot.z);
            self.told.wide = self.told.wide.max((foot.x - middle).abs());
            self.told.up = self
                .told
                .up
                .max(foot.y - 0.1 - world.height(middle, foot.z));
        }
        if self.told.speed == 0.0 && past >= 0.0 {
            self.told.speed = s.velocity.length();
            self.told.pace = self.told.speed / self.plan;
        }
        if s.mode == SkierMode::Crashed {
            self.told.fell.get_or_insert(past);
            for event in &s.events {
                self.told.ski_off |= matches!(event, SimEvent::BindingRelease { .. });
            }
            return;
        }
        let load = s.skis[0].load + s.skis[1].load;
        self.load += (load / self.weight - self.load) * TICK / 0.05;
        self.landed += TICK;
        if load < 20.0 {
            self.air += TICK;
            self.high = self.high.max(foot.y - 0.1 - world.height(foot.x, foot.z));
        } else {
            if past > 0.0 && self.air > self.told.air.max(0.12) {
                self.told.air = self.air;
                self.told.high = self.high;
                self.told.far = past;
                self.told.load = 0.0;
                self.landed = 0.0;
            }
            self.air = 0.0;
            self.high = 0.0;
        }
        for event in &s.events {
            if let SimEvent::Landing { speed } = event
                && self.landed < 0.01
            {
                self.told.fall = speed * speed / (2.0 * G);
            }
        }
        if self.landed < 0.5 {
            self.told.load = self.told.load.max(self.load);
        }
    }
}

impl Feature {
    fn weaves(&self) -> bool {
        matches!(
            self.sort,
            Sort::Turns { .. } | Sort::Hit { .. } | Sort::Pipe { .. } | Sort::Garden
        )
    }
    fn on(&self, sim: &Sim) -> bool {
        sim.snapshot().com.z > self.start - 15.0
    }
    /// A skier is through, or has come to rest at the top of a quarterpipe.
    fn done(&self, sim: &Sim) -> bool {
        let s = sim.snapshot();
        let top = matches!(self.sort, Sort::Wall { .. })
            && s.com.z > self.at - 2.5
            && s.velocity.length() < 0.7
            && s.skis[0].load + s.skis[1].load > 0.8 * sim.skier.mass() * G;
        // Nobody is through while still in the air.
        s.com.z > self.end + 4.0 && standing(sim) || top
    }
}

fn sim(world: &World, spawn: Spawn, ski: SkiPreset) -> Sim {
    let setup = Setup {
        ski,
        ..Setup::default()
    };
    Sim::with_tuning(world, spawn, setup, SkierTuning::default())
}

/// Skis one part, from a little above it to a little below.
pub fn attempt(world: &World, track: &Track, index: usize, entry: &Entry) -> Told {
    let feature = &track.features()[index];
    let run_in = track.run_in(index);
    let close = feature.start - 14.0;
    // A part right behind another is reached over that one.
    let after = |f: &Feature| f.end > close;
    let chained = index > 0 && after(&track.features()[index - 1]);
    let z = if chained {
        run_in.z
    } else {
        run_in.z.max(close)
    };
    let heading = glam::DQuat::from_rotation_y(entry.aim.to_radians()) * run_in.heading;
    let spawn = Spawn {
        x: track.way(z) + entry.aside,
        z,
        heading,
        speed: track.pace(z) * entry.pace,
    };
    let mut sim = sim(world, spawn, entry.ski);
    let mut watch = Watch::new(feature, &sim);
    let mut rider = Rider::new(track, entry.aside);
    // Mistakes stay as they are up to the lip.
    let hands_off = !chained
        && matches!(
            feature.sort,
            Sort::Jump(_) | Sort::Wall { .. } | Sort::Rollers | Sort::Garden
        );
    let tap = feature.at - 0.5 * feature.speed;
    for _ in 0..(45.0 / TICK) as usize {
        let s = sim.snapshot();
        let since = (s.com.z - tap) / feature.speed;
        let tapped = f64::from((0.0..0.1).contains(&since)) * -entry.tap;
        let steer = if hands_off { None } else { rider.steer(&sim) };
        let steer = steer.unwrap_or(tapped);
        let to_lip = (feature.at - s.com.z) / feature.speed;
        let up = match to_lip {
            _ if !entry.pop => 0.0,
            0.1..0.5 => -1.0,
            -0.05..0.06 => 1.0,
            _ => 0.0,
        };
        let input =
            InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default()).with_body(up, 0.0);
        sim.step(world, &input);
        watch.look(world, track, &sim);
        if watch.told.fell.is_some() {
            break;
        }
        if watch.landed > 0.4 && feature.done(&sim) {
            watch.told.through = true;
            break;
        }
    }
    watch.told
}

/// How a whole lane went.
#[derive(Clone, Debug, Default)]
pub struct Lap {
    /// Every part, up to the first fall.
    pub told: Vec<Told>,
    /// Seconds to the end of the last part.
    pub time: f64,
    /// Where they began to brake, m down the hill, and how fast they were, m/s.
    pub brake: [f64; 2],
    /// From where they came to rest to the edge of the map, m. None if they never did.
    pub room: Option<f64>,
}

/// Seconds from the last touch until somebody brakes.
const LATE: f64 = 1.0;

/// Skis a whole lane from its start without pushing, keeping to the track between the
/// parts, and stops below the last one: with the brake a second after touching down
/// there, or if they `coast` with hands off.
pub fn lap(world: &World, track: &Track, ski: SkiPreset, way: Way, coast: bool) -> Lap {
    let mut sim = sim(world, track.start(), ski);
    let mut lap = Lap::default();
    let mut rider = Rider::new(track, 0.0);
    let edge = world.mountain().size as f64;
    let features = track.features();
    for (i, feature) in features.iter().enumerate() {
        let mut watch = Watch::new(feature, &sim);
        let mut last = false;
        while lap.time < 150.0 {
            let s = sim.snapshot();
            let steer = rider.steer(&sim).unwrap_or(0.0);
            // Nobody stays in a tuck where there is much to steer.
            let busy = steer.abs() > 0.25 || feature.weaves() && feature.on(&sim);
            let go = f64::from(u8::from(way.tuck && !busy));
            let body = match feature.sort {
                Sort::Jump(_) => way.body((feature.at - s.com.z) / s.velocity.length().max(1.0)),
                _ => 0.0,
            };
            let input = InputFrame::from_axes(steer, 0.0, go, 0.0, Buttons::default());
            sim.step(world, &input.with_body(body, 0.0));
            lap.time += TICK;
            watch.look(world, track, &sim);
            watch.told.through = watch.landed > 0.4 && feature.done(&sim);
            // From the last jump they need not ride out the landing.
            last = i + 1 == features.len()
                && matches!(feature.sort, Sort::Jump(_))
                && watch.told.air > 0.0
                && watch.landed > LATE;
            if watch.told.through || watch.told.fell.is_some() || last {
                break;
            }
        }
        watch.told.through |= last;
        lap.told.push(watch.told);
        if !watch.told.through {
            return lap;
        }
    }
    lap.brake = [sim.snapshot().com.z, sim.snapshot().velocity.length()];
    for _ in 0..(60.0 / TICK) as usize {
        let brake = f64::from(u8::from(!coast));
        let steer = 0.5 * follow(track, &sim);
        let input = InputFrame::from_axes(steer, 0.0, 0.0, brake, Buttons::default());
        sim.step(world, &input);
        let s = sim.snapshot();
        if s.mode == SkierMode::Crashed {
            break;
        }
        // On a bank they roll back down.
        if s.velocity.length() < 1.0 || s.velocity.z < 0.0 {
            lap.room = Some(edge - s.com.z);
            break;
        }
    }
    lap
}

/// Runs jobs on `THREADS` threads, or on half of the processors, and keeps their order.
pub fn share<J: Sync, R: Send>(jobs: &[J], run: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::env::var("THREADS").ok();
    let half = || std::thread::available_parallelism().map_or(4, |n| n.get().div_ceil(2));
    let threads = threads.and_then(|t| t.parse().ok()).unwrap_or_else(half);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(i) else { return mine };
                        mine.push((i, run(job)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a run"))
            .collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}
