//! The rail garden: a slope of its own with rails and boxes, described in
//! `data/rails.ron`, until it finds its place in the terrain park.

pub mod trial;

use firn_sim::grind::{Plan, Rail};
use firn_sim::math::{G, clamp, cos, fabs, fmax, lerp, sin, smoothstep, sqrt, tan};
use firn_sim::sim::Spawn;
use firn_sim::snow::{ContactProfile, SnowPreset, SnowTuning, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, SurfacePoint, Terrain};
use glam::DVec3;
use serde::Deserialize;

pub const RAILS: &str = include_str!("../../../../data/rails.ron");

/// Metres between the stored heights down the hill.
const STEP: f64 = 0.5;

/// `data/rails.ron`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub length: f64,
    pub width: f64,
    /// Slope: from how far down, m, and degrees.
    pub slope: Vec<(f64, f64)>,
    /// Metres over which one slope runs into the next.
    pub ease: f64,
    /// Speed at the top, m/s.
    pub push: f64,
    pub lanes: Vec<Lane>,
}

/// Rails one after another. The skier's right is the lowest `x`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub name: String,
    pub x: f64,
    /// How far down each rail starts, how far left of the lane, degrees it
    /// points to the left, and the rail.
    pub rails: Vec<(f64, f64, f64, Plan)>,
}

#[derive(Clone, Debug)]
pub struct Garden {
    layout: Layout,
    /// Height of the middle every `STEP` metres, and the speed of a skier who
    /// just glides.
    heights: Vec<f64>,
    speeds: Vec<f64>,
    rails: Vec<Rail>,
    /// Lane of each rail.
    lanes: Vec<usize>,
    profile: ContactProfile,
    beside: ContactProfile,
}

impl Layout {
    pub fn parse(text: &str) -> Result<Self, String> {
        let plan: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if plan.slope.is_empty() || plan.lanes.iter().all(|l| l.rails.is_empty()) {
            return Err("a garden needs a slope and rails".into());
        }
        let rails = plan.lanes.iter().flat_map(|l| &l.rails);
        for (_, _, _, rail) in rails {
            let short = rail.legs.is_empty() || rail.legs.iter().any(|l| l.long < rail.round);
            if short || rail.width <= 0.0 || rail.lip.run <= 0.0 {
                return Err(format!(
                    "{}: every piece must be longer than its bends",
                    rail.name
                ));
            }
        }
        Ok(plan)
    }

    fn pitch(&self, z: f64) -> f64 {
        let mut deg = self.slope[0].1;
        for (from, next) in &self.slope[1..] {
            let half = 0.5 * self.ease;
            deg = lerp(deg, *next, smoothstep(from - half, from + half, z));
        }
        deg.to_radians()
    }
}

impl Garden {
    pub fn standard(tuning: &SnowTuning) -> Self {
        Self::build(Layout::parse(RAILS).expect("data/rails.ron"), tuning)
    }

    pub fn build(layout: Layout, tuning: &SnowTuning) -> Self {
        let n = (layout.length / STEP) as usize + 4;
        let (mut heights, mut speeds) = (Vec::new(), Vec::new());
        let (mut h, mut v2) = (0.0, layout.push * layout.push);
        for i in 0..n {
            heights.push(h);
            speeds.push(sqrt(v2));
            let slope = layout.pitch((i as f64 + 0.5) * STEP);
            h -= tan(slope) * STEP;
            // Snow, and the air on an upright skier of 87 kg.
            let pull = G * (sin(slope) - 0.05 * cos(slope)) - 0.0042 * v2;
            v2 = fmax(v2 + 2.0 * pull * STEP / cos(slope), 1.0);
        }
        let lift = 20.0 - h;
        for h in &mut heights {
            *h += lift;
        }
        let bake = |p: SnowPreset| ContactProfile::from_column(&p.column(1.5), tuning);
        let mut garden = Self {
            profile: bake(SnowPreset::FirmGroomed),
            beside: bake(SnowPreset::SoftGroomed),
            heights,
            speeds,
            rails: Vec::new(),
            lanes: Vec::new(),
            layout,
        };
        let (mut rails, mut lanes) = (Vec::new(), Vec::new());
        for (k, lane) in garden.layout.lanes.iter().enumerate() {
            for (z, left, turn, plan) in &lane.rails {
                let turn = turn.to_radians();
                let along = DVec3::new(sin(turn), 0.0, cos(turn));
                let ground = |x: f64, z: f64| garden.hill(x, z).height;
                rails.push(Rail::build(plan, &ground, lane.x + left, *z, along));
                lanes.push(k);
            }
        }
        (garden.rails, garden.lanes) = (rails, lanes);
        garden
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The lane a rail stands in.
    pub fn lane(&self, rail: usize) -> usize {
        self.lanes[rail]
    }

    /// Speed of a skier who glides from the top, m/s.
    pub fn pace(&self, z: f64) -> f64 {
        let u = clamp(z / STEP, 0.0, (self.speeds.len() - 2) as f64);
        let i = u as usize;
        lerp(self.speeds[i], self.speeds[i + 1], u - i as f64)
    }

    /// The top of a lane.
    pub fn start(&self, lane: usize) -> Spawn {
        let z = 8.0;
        Spawn {
            x: self.layout.lanes[lane].x,
            z,
            heading: DVec3::Z,
            speed: self.pace(z),
        }
    }

    /// The hill without its lips.
    fn hill(&self, x: f64, z: f64) -> SurfacePoint {
        let u = clamp(z / STEP, 1.0, (self.heights.len() - 3) as f64);
        let i = u as usize;
        let around = [i - 1, i, i + 1, i + 2].map(|k| self.heights[k]);
        let (height, slope) = crate::sample::cubic(around, u - i as f64);
        // Banks of pushed snow along both sides keep the eye in the garden.
        let middle = 0.5 * self.layout.width;
        let out = fabs(x - middle) - middle + 9.0;
        let t = clamp(out / 9.0, 0.0, 1.0);
        SurfacePoint {
            height: height + 1.6 * t * t * (3.0 - 2.0 * t),
            dhdx: 1.6 * 6.0 * t * (1.0 - t) / 9.0 * if x < middle { -1.0 } else { 1.0 },
            dhdz: slope / STEP,
        }
    }

    fn beside(&self, x: f64) -> f64 {
        let middle = 0.5 * self.layout.width;
        smoothstep(middle - 9.0, middle - 6.0, fabs(x - middle))
    }
}

impl Terrain for Garden {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut p = self.hill(x, z);
        for rail in &self.rails {
            let lip = rail.lip();
            if fabs(z - lip.top.z) < lip.reach() {
                let snow = lip.snow(x, z);
                p.height += snow.height;
                p.dhdx += snow.dhdx;
                p.dhdz += snow.dhdz;
            }
        }
        p
    }

    fn profile(&self, x: f64, _z: f64, out: &mut ContactProfile) {
        let t = self.beside(x);
        if t == 0.0 {
            out.clone_from(&self.profile);
        } else {
            out.blend_from(&[(&self.profile, 1.0 - t), (&self.beside, t)]);
        }
    }

    fn appearance(&self, x: f64, _z: f64) -> SurfaceDesc {
        let t = self.beside(x) as f32;
        SurfaceDesc::blend(&[(&self.profile.surface, 1.0 - t), (&self.beside.surface, t)])
    }

    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}

    fn rails(&self) -> &[Rail] {
        &self.rails
    }

    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: 0.0,
            min_z: 0.0,
            max_x: self.layout.width,
            max_z: self.layout.length,
        }
    }
}
