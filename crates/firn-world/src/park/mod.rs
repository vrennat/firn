//! The terrain park: lanes of jumps and shaped snow side by side on one hill,
//! described in `data/park.ron`.
//!
//! [`parts`] lists what a lane can hold. [`line`] walks a skier down each lane
//! and shapes it for the speed they arrive at. [`flight`] works out jumps and
//! their landings. This module lays the lanes side by side, puts snow on them
//! and lets the game ski them.

pub mod flight;
pub mod line;
pub mod parts;
pub mod trial;

use crate::generate::noise;
use crate::sample::cubic;
use firn_sim::math::{Pcg32, fabs, fmax, lerp, smoothstep};
use firn_sim::sim::Spawn;
use firn_sim::snow::{ContactProfile, SnowPreset, SnowTuning, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain};
use flight::STEP;
use glam::DVec3;
use line::{Build, Feature, Line, Planned, Sort};
use parts::Lane;
use serde::Deserialize;

pub const PARK: &str = include_str!("../../../../data/park.ron");

/// Spacing of the ground's posts across the hill, m. Down it they are `STEP`.
const WIDE: f64 = 0.5;
/// Spacing of the snow map, m.
const PATCH: f64 = 1.0;

/// `data/park.ron`.
#[derive(Clone, Debug, Deserialize)]
pub struct Plan {
    build: Build,
    /// How far down the hill the ground reaches, m.
    length: f64,
    /// Open snow outside the first and last lanes, m.
    margin: f64,
    /// Height of the ridge of piled snow between two lanes, m, and the steepest
    /// the ground between them gets, degrees.
    ridge: f64,
    bank: f64,
    lanes: Vec<Lane>,
}

impl Plan {
    pub fn parse(text: &str) -> Result<Self, String> {
        let plan: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if plan.lanes.is_empty() || plan.lanes.iter().any(|l| l.half <= 0.0 || l.gap < 0.0) {
            return Err("a park needs lanes with a width".into());
        }
        Ok(plan)
    }
}

/// One finished lane on the hill.
#[derive(Clone, Debug)]
pub struct Track {
    pub plan: Lane,
    /// Its axis, m.
    pub x: f64,
    line: Line,
}

impl Track {
    pub fn features(&self) -> &[Feature] {
        &self.line.features
    }
    /// Speed of a skier who glides from the top, m/s.
    pub fn pace(&self, z: f64) -> f64 {
        let (i, t) = self.line.along(z);
        lerp(self.line.speeds[i], self.line.speeds[i + 1], t)
    }
    /// Middle of the track at `z`, which snakes through banked turns.
    pub fn middle(&self, z: f64) -> f64 {
        let (i, t) = self.line.along(z);
        let s = &self.line.sections;
        self.x + lerp(s[i].shift, s[i + 1].shift, t)
    }
    fn spawn(&self, z: f64) -> Spawn {
        let ahead = self.middle(z + 2.0) - self.middle(z);
        Spawn {
            x: self.middle(z),
            z,
            heading: DVec3::new(ahead, 0.0, 2.0).normalize(),
            speed: self.pace(z),
        }
    }
    pub fn start(&self) -> Spawn {
        self.spawn(START)
    }
    /// Where to come in from for a part, at the speed it is built for. Parts
    /// that follow at once are taken together.
    pub fn run_in(&self, index: usize) -> Spawn {
        let start = self.line.features[index].start;
        let Some(before) = index.checked_sub(1) else {
            return self.spawn(fmax(start - RUN_IN, START));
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

/// Where a lane starts, m down the hill.
const START: f64 = 12.0;
/// Longest way back up from a part when starting it again, m.
const RUN_IN: f64 = 45.0;
/// Below the last part by this much a lane is done, m.
const BELOW: f64 = 25.0;

/// Kinds of snow, as places in `Park::profiles`.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Snow {
    /// Firm and groomed: run-ins, lips and walls.
    Firm,
    /// Groomed and loosened: landings.
    Soft,
    /// Untouched, beside the lanes.
    Powder,
    /// Settled powder over a firm base, on the natural lanes.
    Natural,
}

fn profiles(tuning: &SnowTuning) -> Vec<ContactProfile> {
    [
        SnowPreset::FirmGroomed.column(1.5),
        SnowPreset::SoftGroomed.over_base(0.3, SnowPreset::FirmGroomed),
        SnowPreset::ColdPowder.over_base(0.35, SnowPreset::FirmGroomed),
        SnowPreset::SettledPowder.over_base(0.2, SnowPreset::FirmGroomed),
    ]
    .iter()
    .map(|column| ContactProfile::from_column(column, tuning))
    .collect()
}

/// A pair of these marks a lip. Nothing for a skier to hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub x: f64,
    pub z: f64,
    /// Level direction away from the skier's path, + to their left.
    pub out: f64,
    pub cliff: bool,
}

#[derive(Clone)]
pub struct Park {
    plan: Plan,
    tracks: Vec<Track>,
    /// Height of the top, m.
    lift: f64,
    wide: usize,
    long: usize,
    ground: Vec<f32>,
    /// Kind of snow every `PATCH` metres.
    patches: Vec<Snow>,
    across: usize,
    profiles: Vec<ContactProfile>,
    trees: Vec<Obstacle>,
}

impl Park {
    pub fn standard(tuning: &SnowTuning) -> Self {
        Self::build(Plan::parse(PARK).expect("data/park.ron"), tuning)
    }

    pub fn build(plan: Plan, tuning: &SnowTuning) -> Self {
        let mut tracks: Vec<Track> = Vec::new();
        let mut x = plan.margin;
        for lane in &plan.lanes {
            let line = Line::build(lane, &plan.build, plan.length);
            if let Some(before) = tracks.last() {
                // Far enough apart that no bank between them is too steep.
                let apart = (before.line.sections.iter())
                    .zip(&line.sections)
                    .map(|(a, b)| fabs(a.side - b.side))
                    .fold(0.0, fmax);
                x += fmax(lane.gap, 1.5 * apart / plan.bank.to_radians().tan());
            }
            x += lane.half;
            tracks.push(Track {
                plan: lane.clone(),
                x,
                line,
            });
            x += lane.half;
        }
        let width = x + plan.margin;
        let (wide, long) = (
            (width / WIDE).ceil() as usize + 1,
            (plan.length / STEP) as usize + 1,
        );
        let sides = (tracks.iter()).flat_map(|t| t.line.sections.iter().map(|s| s.side));
        let mut park = Self {
            // The lowest snow lies a little above 0.
            lift: 10.0 - sides.fold(0.0, f64::min),
            tracks,
            wide,
            long,
            ground: Vec::new(),
            patches: Vec::new(),
            across: (width / PATCH).ceil() as usize + 1,
            profiles: profiles(tuning),
            trees: Vec::new(),
            plan,
        };
        park.ground = (0..wide * long)
            .map(|k| park.shape((k % wide) as f64 * WIDE, (k / wide) as f64 * STEP) as f32)
            .collect();
        let down = (park.plan.length / PATCH) as usize + 1;
        park.patches = (0..park.across * down)
            .map(|k| {
                park.kind(
                    (k % park.across) as f64 * PATCH,
                    (k / park.across) as f64 * PATCH,
                )
            })
            .collect();
        park.plant();
        park
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// The lanes on either side of `x`, and how far it is from the edge of the
    /// first to the edge of the second.
    fn between(&self, x: f64) -> (usize, usize, f64) {
        let right = self.tracks.partition_point(|t| t.x + t.plan.half <= x);
        let last = self.tracks.len() - 1;
        if right > last {
            return (last, last, 0.0);
        }
        let b = &self.tracks[right];
        let from = right.checked_sub(1);
        match from {
            Some(left) if x < b.x - b.plan.half => {
                let a = &self.tracks[left];
                let start = a.x + a.plan.half;
                (left, right, (x - start) / (b.x - b.plan.half - start))
            }
            _ => (right, right, 0.0),
        }
    }

    /// Height of the hill from the lanes, their ridges and the open snow.
    fn shape(&self, x: f64, z: f64) -> f64 {
        let (a, b, t) = self.between(x);
        let height = |i: usize| {
            let track = &self.tracks[i];
            let half = track.plan.half;
            self.lift
                + (track.line).height(z, x - track.x, half, self.plan.build.shoulder)
        };
        let lane = &self.tracks[a];
        let past = fabs(x - lane.x) - lane.plan.half;
        let waves = |seed: u64| noise(seed, x / 13.0, z / 17.0) + 0.4 * noise(seed ^ 9, x / 5.0, z / 6.0);
        if a != b {
            let next = &self.tracks[b];
            let gap = next.x - next.plan.half - lane.x - lane.plan.half;
            let ridge = self.plan.ridge * (4.0 * t * (1.0 - t)).powi(2);
            let open = smoothstep(24.0, 60.0, gap) * (4.0 * t * (1.0 - t));
            return lerp(height(a), height(b), smoothstep(0.0, 1.0, t))
                + ridge
                + open * (2.5 * waves(5) + 1.0);
        }
        // Rough snow beside the line of a natural lane.
        let rough = if lane.plan.natural {
            let clear = (lane.line.features.iter())
                .map(|f| {
                    smoothstep(f.start - 20.0, f.start - 8.0, z)
                        * (1.0 - smoothstep(f.end, f.end + 16.0, z))
                        * (1.0 - smoothstep(f.half + 1.0, f.half + 5.0, fabs(x - lane.x)))
                })
                .fold(0.0, fmax);
            0.22 * (1.0 - clear) * waves(3)
        } else {
            0.0
        };
        height(a) + rough + 1.6 * smoothstep(4.0, 40.0, past) * waves(5)
    }

    fn kind(&self, x: f64, z: f64) -> Snow {
        let (a, b, _) = self.between(x);
        let track = &self.tracks[a];
        let side = fabs(x - track.x);
        if a != b || side > track.plan.half {
            return Snow::Powder;
        }
        if track.plan.natural {
            return Snow::Natural;
        }
        let soft = track.line.features.iter().any(|f| match &f.sort {
            Sort::Jump(j) => (j.landing[0] - 1.5..j.landing[1] + 6.0).contains(&(z - f.at)),
            _ => false,
        });
        if soft { Snow::Soft } else { Snow::Firm }
    }

    /// Trees in the wide gaps and along both sides.
    fn plant(&mut self) {
        let mut rng = Pcg32::new(31, 7);
        let edge = self.bounds();
        for _ in 0..2600 {
            let x = rng.range(4.0, edge.max_x + 14.0);
            let z = rng.range(4.0, self.plan.length - 4.0);
            let size = rng.unit();
            let (a, b, t) = self.between(x);
            let (first, last) = (&self.tracks[a], &self.tracks[b]);
            let room = if a == b {
                fabs(x - first.x) - first.plan.half
            } else {
                let gap = last.x - last.plan.half - first.x - first.plan.half;
                gap * t.min(1.0 - t)
            };
            let stand = noise(77, x / 31.0, z / 43.0) + 0.5 * noise(12, x / 11.0, z / 13.0);
            if room < 9.0 || stand < -0.1 {
                continue;
            }
            let y = self.surface(x, z).height;
            self.trees.push(Obstacle {
                kind: ObstacleKind::Tree,
                position: DVec3::new(x, y, z),
                radius: 0.12 + 0.2 * size,
                height: 4.0 + 10.0 * size,
                variant: rng.next_u32(),
            });
        }
        self.trees.sort_by(|a, b| a.position.z.total_cmp(&b.position.z));
    }

    /// The marked edge of every lip, a pair at a time.
    pub fn markers(&self) -> Vec<Marker> {
        let mut all = Vec::new();
        for track in &self.tracks {
            for f in &track.line.features {
                let cliff = matches!(&f.sort, Sort::Jump(Planned { cliff: true, .. }));
                let half = match f.sort {
                    Sort::Jump(_) | Sort::Wall { .. } => f.half + 0.4,
                    Sort::Pipe { half, .. } => half + 1.5,
                    _ => track.plan.half - 0.5,
                };
                for out in [-1.0, 1.0] {
                    all.push(Marker {
                        x: track.middle(f.at) + out * half,
                        z: f.at,
                        out,
                        cliff,
                    });
                }
            }
        }
        all
    }
}

impl Terrain for Park {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let axis = |p: f64, n: usize| {
            let u = p.clamp(0.0, (n - 1) as f64);
            let i = (u as usize).min(n - 2);
            let around = [i.abs_diff(1), i, i + 1, if i + 2 == n { i } else { i + 2 }];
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

    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        let parts = self.parts(x, z).map(|(k, w)| (&self.profiles[k], w));
        if parts.iter().all(|p| std::ptr::eq(p.0, parts[0].0)) {
            out.clone_from(parts[0].0);
        } else {
            out.blend_from(&parts);
        }
    }

    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        let parts = self.parts(x, z);
        if parts.iter().all(|p| p.0 == parts[0].0) {
            self.profiles[parts[0].0].surface
        } else {
            SurfaceDesc::blend(&parts.map(|(k, w)| (&self.profiles[k].surface, w as f32)))
        }
    }

    fn obstacles(&self, x: f64, z: f64, radius: f64, visit: &mut dyn FnMut(&Obstacle)) {
        let from = self.trees.partition_point(|t| t.position.z < z - radius - 1.0);
        for tree in &self.trees[from..] {
            let (dx, dz) = (tree.position.x - x, tree.position.z - z);
            if dz > radius + 1.0 {
                break;
            }
            let reach = radius + tree.radius;
            if dx * dx + dz * dz <= reach * reach {
                visit(tree);
            }
        }
    }

    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: 2.0,
            min_z: 1.0,
            max_x: (self.wide - 1) as f64 * WIDE - 2.0,
            max_z: self.plan.length - 2.0,
        }
    }

    fn again(&self, x: f64, z: f64) -> Option<Spawn> {
        let far = |t: &&Track| fabs(x - t.x) - t.plan.half;
        let near = self.tracks.iter().min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some(near.again(z))
    }
}

impl Park {
    fn parts(&self, x: f64, z: f64) -> [(usize, f64); 4] {
        let down = self.patches.len() / self.across;
        let axis = |p: f64, n: usize| {
            let u = (p / PATCH).clamp(0.0, (n - 1) as f64);
            let i = (u as usize).min(n - 2);
            (i, u - i as f64)
        };
        let ((i, u), (j, v)) = (axis(x, self.across), axis(z, down));
        let k = j * self.across + i;
        [
            (k, (1.0 - u) * (1.0 - v)),
            (k + 1, u * (1.0 - v)),
            (k + self.across, (1.0 - u) * v),
            (k + self.across + 1, u * v),
        ]
        .map(|(k, w)| (self.patches[k] as usize, w))
    }
}
