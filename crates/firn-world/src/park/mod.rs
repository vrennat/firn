//! Terrain parks: lanes of jumps and shaped snow side by side on one hill. A
//! place whose ground is `Lanes` is one, see `docs/parks.md`.
//!
//! [`parts`] lists what a lane can hold. [`line`] walks a skier down each lane
//! and shapes it for the speed they arrive at. [`flight`] works out jumps and
//! their landings. This module lays the lanes side by side on ground fine enough
//! for a crisp lip, and says what snow is on them and where to start again.

pub mod flight;
pub mod line;
pub mod paint;
pub mod parts;
mod pipe;
pub mod stunt;
pub mod trial;

use crate::Marker;
use crate::generate::{BUILT, CLEAR, GROOM, TRAIL, noise};
use crate::rails::Placed;
use crate::sample::cubic;
use firn_sim::math::{atan, fabs, fmax, lerp, smoothstep};
use firn_sim::sim::Spawn;
use firn_sim::snow::{ContactProfile, SnowPreset, SnowTuning};
use firn_sim::terrain::SurfacePoint;
use flight::STEP;
use glam::DVec3;
use line::{Build, Feature, Line, Planned, Sort};
use parts::{Lane, Part};
use serde::Deserialize;

/// Spacing of the ground's posts across the hill, m. Down it they are `STEP`.
const WIDE: f64 = 0.5;
/// Spacing of the snow map, m.
const PATCH: f64 = 1.0;
/// No trees this close to a lane, m.
const VERGE: f64 = 7.0;
/// The groomer also shapes the flanks this far beside a lane, m.
const FLANK: f64 = 4.0;

/// What a park is made from: the `Lanes` of a place's file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    build: Build,
    /// Height of the ridge of piled snow between two lanes, m.
    ridge: f64,
    /// How the open ground beside the lanes rises: metres at 100 m.
    sides: f64,
    pub lanes: Vec<Lane>,
}

impl Plan {
    pub(crate) fn check(&self, size: f64) -> Result<(), String> {
        let edges = |l: &Lane| (l.x - l.half, l.x + l.half);
        let apart = |p: &[Lane]| edges(&p[0]).1 + 4.0 <= edges(&p[1]).0;
        let inside = |l: &Lane| l.half > 0.0 && edges(l).0 > 8.0 && edges(l).1 < size - 8.0;
        if self.lanes.is_empty()
            || !self.lanes.iter().all(inside)
            || !self.lanes.windows(2).all(apart)
        {
            return Err("a park needs lanes from west to east, 4 m or more apart".into());
        }
        for lane in &self.lanes {
            for part in &lane.parts {
                match part {
                    Part::Garden(g) => {
                        if let Some(spot) = g.rails.iter().find(|r| !r.fits(g.length)) {
                            return Err(format!(
                                "rail \"{}\" does not fit its garden",
                                spot.rail.name
                            ));
                        }
                    }
                    Part::Rollers(r) if !(0.0..=1.2).contains(&r.build) => {
                        return Err(format!("rollers \"{}\" build must be in 0..=1.2", r.name));
                    }
                    Part::Turns(t) if t.wide.is_some_and(|w| !(4.0..=lane.half).contains(&w)) => {
                        return Err(format!("turns \"{}\" trough does not fit lane", t.name));
                    }
                    Part::Sweep(s)
                        if s.length <= 10.0
                            || !(5.0..=65.0).contains(&s.bank)
                            || s.to.abs() > lane.half - 4.0
                            || s.wide.is_some_and(|w| !(4.0..=lane.half).contains(&w)) =>
                    {
                        return Err(format!("sweep \"{}\" does not fit lane", s.name));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    /// Where a lane starts, and where it is over.
    pub(crate) fn ends(&self, lane: &Lane, size: f64) -> [(f64, f64); 2] {
        [(lane.x, self.build.start), (lane.x, size - 40.0)]
    }
}

/// One finished lane on the hill.
#[derive(Clone, Debug)]
pub struct Track {
    pub plan: Lane,
    start: f64,
    line: Line,
}

impl Track {
    pub fn features(&self) -> &[Feature] {
        &self.line.features
    }
    pub(crate) fn rails(&self) -> &[Placed] {
        &self.line.rails
    }
    /// Speed of a skier who glides from the top, m/s.
    pub fn pace(&self, z: f64) -> f64 {
        let (i, t) = self.line.along(z);
        lerp(self.line.speeds[i], self.line.speeds[i + 1], t)
    }
    /// Speed of one who has been in a tuck since the start or the last landing, but for
    /// the parts that have to be steered through, m/s.
    pub fn fast(&self, z: f64) -> f64 {
        let (i, t) = self.line.along(z);
        lerp(self.line.fasts[i], self.line.fasts[i + 1], t)
    }
    /// Middle of the ground at `z`, which snakes through banked turns.
    pub fn middle(&self, z: f64) -> f64 {
        let (i, t) = self.line.along(z);
        let s = &self.line.sections;
        self.plan.x + lerp(s[i].shift, s[i + 1].shift, t)
    }
    /// The way down, which also weaves from hit to hit.
    pub fn way(&self, z: f64) -> f64 {
        let (i, t) = self.line.along(z);
        self.middle(z) + lerp(self.line.ways[i], self.line.ways[i + 1], t)
    }
    fn spawn(&self, z: f64) -> Spawn {
        let ahead = self.way(z + 2.0) - self.way(z);
        Spawn {
            x: self.way(z),
            z,
            heading: DVec3::new(ahead, 0.0, 2.0).normalize(),
            speed: self.pace(z),
        }
    }
    pub fn start(&self) -> Spawn {
        self.spawn(self.start)
    }
    /// Where to come in from for a part, at the speed it is built for. Parts
    /// that follow at once are taken together.
    pub fn run_in(&self, index: usize) -> Spawn {
        let start = self.line.features[index].start;
        let Some(before) = index.checked_sub(1) else {
            return self.spawn(fmax(start - RUN_IN, self.start));
        };
        let end = self.line.features[before].end;
        if start - end < 12.0 {
            return self.run_in(before);
        }
        self.spawn(fmax(start - RUN_IN, end + 4.0))
    }
    /// The way back for a skier who got to `z`: to the run-in of the part they
    /// are on or have just left, and from below the last one to the top.
    fn again(&self, z: f64) -> Spawn {
        let features = &self.line.features;
        let passed = features.partition_point(|f| f.start < z);
        match passed.checked_sub(1) {
            Some(last) if passed < features.len() || z < features[last].end + BELOW => {
                self.run_in(last)
            }
            _ => self.start(),
        }
    }
}

/// Shortest bank at the end of a lane, m.
const ROOM: f64 = 35.0;
/// Longest way back up from a part when starting it again, m.
const RUN_IN: f64 = 45.0;
/// Below the last part by this much a lane is done, m.
const BELOW: f64 = 25.0;

/// Kinds of snow the lanes are covered with, whatever the weather.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Snow {
    /// Firm and groomed: run-ins, lips and walls.
    Firm,
    /// Groomed and loosened: landings.
    Soft,
    /// Settled powder over a firm base, on the natural lanes.
    Natural,
    /// What the weather left, beside the lanes.
    Open,
}

fn profiles(tuning: &SnowTuning) -> [ContactProfile; 3] {
    [
        SnowPreset::FirmGroomed.column(1.5),
        SnowPreset::SoftGroomed.over_base(0.3, SnowPreset::FirmGroomed),
        SnowPreset::SettledPowder.over_base(0.2, SnowPreset::FirmGroomed),
    ]
    .map(|column| ContactProfile::from_column(&column, tuning))
}

pub struct Park {
    plan: Plan,
    seed: u64,
    tracks: Vec<Track>,
    /// Height of the top above the sea, m.
    top: f64,
    wide: usize,
    long: usize,
    ground: Vec<f32>,
    /// Kind of snow every `PATCH` metres.
    patches: Vec<Snow>,
    across: usize,
    profiles: [ContactProfile; 3],
}

impl Park {
    /// A square of `size` metres between two heights above the sea.
    pub fn build(plan: &Plan, size: usize, heights: (f64, f64), seed: u64) -> Self {
        let length = size as f64;
        let middle = 0.5 * (heights.0 + heights.1);
        let line = |lane| Line::build(lane, &plan.build, length, middle);
        let tracks = (plan.lanes.iter())
            .map(|lane| Track {
                plan: lane.clone(),
                start: plan.build.start,
                line: line(lane),
            })
            .collect();
        let mut park = Self {
            plan: plan.clone(),
            seed,
            tracks,
            top: heights.1,
            wide: (length / WIDE) as usize + 1,
            long: (length / STEP) as usize + 1,
            ground: Vec::new(),
            patches: Vec::new(),
            across: (length / PATCH) as usize + 1,
            profiles: profiles(&SnowTuning::default()),
        };
        park.ground = (0..park.wide * park.long)
            .map(|k| {
                let (x, z) = (k % park.wide, k / park.wide);
                park.shape(x as f64 * WIDE, z as f64 * STEP) as f32
            })
            .collect();
        park.patches = (0..park.across * park.across)
            .map(|k| {
                let (x, z) = (k % park.across, k / park.across);
                park.kind(x as f64 * PATCH, z as f64 * PATCH)
            })
            .collect();
        park
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// A lane whose parts leave no room for a bank throws whoever lands its last jump
    /// over the edge of the map.
    pub(crate) fn check(&self) -> Result<(), String> {
        let edge = (self.long - 1) as f64 * STEP;
        for track in &self.tracks {
            let heights = track.line.sections.iter().map(|s| s.mid).enumerate();
            let foot = heights.min_by(|a, b| a.1.total_cmp(&b.1));
            let room = edge - foot.map_or(0.0, |(i, _)| i as f64 * STEP);
            if room < ROOM {
                let name = &track.plan.name;
                return Err(format!(
                    "lane \"{name}\" goes down until {room:.0} m before the edge of the map, \
                     and needs {ROOM} m of bank to stop on"
                ));
            }
        }
        Ok(())
    }

    /// The steepest ground between each lane and the next: degrees, and how far
    /// down the hill it is, m.
    pub fn banks(&self) -> Vec<(f64, f64)> {
        let bank = |pair: &[Track]| {
            let edge = |t: &Track, side: f64| t.plan.x + side * t.plan.half;
            let (from, to) = (edge(&pair[0], 1.0) + 2.0, edge(&pair[1], -1.0) - 2.0);
            let steps = ((to - from) / WIDE) as usize;
            let slope = |i: usize, z: f64| {
                let point = self.surface(from + i as f64 * WIDE, z);
                (atan(point.dhdx.abs()).to_degrees(), z)
            };
            (0..self.long / 8)
                .flat_map(|j| (0..=steps).map(move |i| slope(i, j as f64 * 8.0 * STEP)))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .expect("ground between lanes")
        };
        self.tracks.windows(2).map(bank).collect()
    }

    pub(crate) fn prepare(&mut self, tuning: &SnowTuning) {
        self.profiles = profiles(tuning);
    }

    /// The lanes on either side of `x`, and how far it is from the edge of the
    /// first to the edge of the second.
    fn between(&self, x: f64) -> (usize, usize, f64) {
        let edge = |t: &Track, side: f64| t.plan.x + side * t.plan.half;
        let right = self.tracks.partition_point(|t| edge(t, 1.0) <= x);
        let last = self.tracks.len() - 1;
        if right > last {
            return (last, last, 0.0);
        }
        let from = edge(&self.tracks[right], -1.0);
        match right.checked_sub(1) {
            Some(left) if x < from => {
                let start = edge(&self.tracks[left], 1.0);
                (left, right, (x - start) / (from - start))
            }
            _ => (right, right, 0.0),
        }
    }

    /// Height of the hill from the lanes, their ridges and the open snow.
    fn shape(&self, x: f64, z: f64) -> f64 {
        let (a, b, t) = self.between(x);
        let height = |i: usize| {
            let track = &self.tracks[i];
            let (side, half) = (x - track.plan.x, track.plan.half);
            self.top + track.line.height(z, side, half, self.plan.build.shoulder)
        };
        let lane = &self.tracks[a];
        let side = fabs(x - lane.plan.x);
        let waves = |salt: u64| {
            let seed = self.seed ^ salt;
            noise(seed, x / 13.0, z / 17.0) + 0.4 * noise(seed ^ 9, x / 5.0, z / 6.0)
        };
        if a != b {
            let next = &self.tracks[b].plan;
            let gap = next.x - next.half - lane.plan.x - lane.plan.half;
            let arch = 4.0 * t * (1.0 - t);
            let open = smoothstep(24.0, 60.0, gap) * arch;
            return lerp(height(a), height(b), smoothstep(0.0, 1.0, t))
                + self.plan.ridge * arch * arch
                + open * (2.5 * waves(5) + 1.0);
        }
        // Rough snow beside the line of a natural lane.
        let rough = if lane.plan.natural {
            let clear = (lane.line.features.iter())
                .map(|f| {
                    smoothstep(f.start - 20.0, f.start - 8.0, z)
                        * (1.0 - smoothstep(f.end, f.end + 16.0, z))
                        * (1.0 - smoothstep(f.half + 1.0, f.half + 5.0, side))
                })
                .fold(0.0, fmax);
            0.22 * (1.0 - clear) * waves(3)
        } else {
            0.0
        };
        let past = fmax(side - lane.plan.half, 0.0);
        let bowl = self.plan.sides * (past / 100.0).powi(2);
        height(a) + rough + bowl + 1.6 * smoothstep(4.0, 40.0, past) * waves(5)
    }

    fn kind(&self, x: f64, z: f64) -> Snow {
        let (track, past) = self.nearest(x);
        match (track.plan.natural, past > 0.0) {
            (false, true) if past <= FLANK => return Snow::Soft,
            (_, true) => return Snow::Open,
            (true, false) => return Snow::Natural,
            (false, false) => {}
        }
        let soft = track.line.features.iter().any(|f| match &f.sort {
            Sort::Jump(j) => (j.landing[0] - 1.5..j.landing[1] + 6.0).contains(&(z - f.at)),
            _ => false,
        });
        if soft { Snow::Soft } else { Snow::Firm }
    }

    /// The lane closest to `x`, and how far it is outside of its edge, m.
    fn nearest(&self, x: f64) -> (&Track, f64) {
        let past = |t: &Track| fabs(x - t.plan.x) - t.plan.half;
        (self.tracks.iter().map(|t| (t, past(t))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("a park has lanes")
    }

    /// What was done to the ground at a point, as bits of a `Mountainside`'s mask.
    pub(crate) fn mask(&self, x: f64) -> u8 {
        let (lane, past) = self.nearest(x);
        match (lane.plan.natural, past) {
            (_, past) if past > VERGE => 0,
            (true, past) if past <= 0.0 => CLEAR | BUILT | TRAIL,
            (false, past) if past <= FLANK => CLEAR | BUILT | TRAIL | GROOM,
            _ => CLEAR | BUILT,
        }
    }

    /// The marked edge of every lip and where the good landing begins below it, a
    /// pair at a time.
    pub(crate) fn markers(&self) -> Vec<Marker> {
        let mut all = Vec::new();
        for track in &self.tracks {
            for f in &track.line.features {
                let cliff = matches!(&f.sort, Sort::Jump(Planned { cliff: true, .. }));
                let half = match f.sort {
                    Sort::Pipe { half, .. } => half + 1.5,
                    Sort::Jump(_) | Sort::Wall { .. } | Sort::Hit { .. } => f.half + 0.4,
                    _ => track.plan.half - 0.5,
                };
                let mut pair = |z: f64, side: f64, half: f64, cliff: bool| {
                    all.extend([-1.0, 1.0].map(|out| Marker {
                        x: track.middle(z) + side + out * half,
                        z,
                        out: (out, 0.0),
                        cliff,
                    }));
                };
                pair(f.at, f.side, half, cliff);
                // From the lip the ground there is out of sight behind the knuckle.
                if let Sort::Jump(jump) = &f.sort {
                    pair(f.at + jump.distance, 0.0, track.plan.half - 0.5, false);
                }
            }
        }
        all
    }

    pub(crate) fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let axis = |p: f64, n: usize| {
            let u = p.clamp(0.0, (n - 1) as f64);
            let i = (u as usize).min(n - 2);
            let around = [i.saturating_sub(1), i, i + 1, (i + 2).min(n - 1)];
            (around, u - i as f64)
        };
        let (xs, u) = axis(x / WIDE, self.wide);
        let (zs, v) = axis(z / STEP, self.long);
        let rows = zs.map(|j| {
            let row = &self.ground[j * self.wide..][..self.wide];
            cubic(xs.map(|i| f64::from(row[i])), u)
        });
        let (height, dhdz) = cubic(rows.map(|p| p.0), v);
        let dhdx = cubic(rows.map(|p| p.1), v).0;
        SurfacePoint {
            height,
            dhdx: dhdx / WIDE,
            dhdz: dhdz / STEP,
        }
    }

    /// The snow of the lanes at a point, and the share of the weather's snow.
    pub(crate) fn snow(&self, x: f64, z: f64) -> ([(&ContactProfile, f64); 4], f64) {
        let mut open = 0.0;
        let parts = crate::weights(x, z, PATCH, self.across).map(|(k, w)| {
            let kind = self.patches[k];
            if kind == Snow::Open {
                open += w;
                (&self.profiles[0], 0.0)
            } else {
                (&self.profiles[kind as usize], w)
            }
        });
        (parts, open)
    }

    /// Where a skier who got to a point goes back to.
    pub(crate) fn again(&self, x: f64, z: f64) -> Spawn {
        self.nearest(x).0.again(z)
    }

    /// The part of a lane where holding restart goes back to the start.
    pub fn on_runout(&self, x: f64, z: f64) -> bool {
        let (track, past) = self.nearest(x);
        past <= 0. && track.features().last().is_some_and(|f| z >= f.end + BELOW)
    }
}
