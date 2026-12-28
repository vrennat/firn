//! Simple terrain for tests: an endless plane, and a hill built from known
//! shapes (SPEC section 11.1).

use alloc::vec::Vec;

use glam::DVec3;

use crate::math::{PI, TAU, clamp, cos, exp, fmax, lerp, sin, smoothstep, tan};
use crate::snow::{ContactProfile, SnowColumn, SnowPreset, SnowTuning, SurfaceDesc};
use crate::terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain};
use crate::transition::Shapes;

/// A uniform slope that falls toward `+Z`.
#[derive(Clone, Debug)]
pub struct Plane {
    /// Radians below horizontal.
    pub slope: f64,
    pub profile: ContactProfile,
}

impl Plane {
    pub fn new(slope_degrees: f64, column: &SnowColumn, tuning: &SnowTuning) -> Self {
        Self {
            slope: slope_degrees * PI / 180.0,
            profile: ContactProfile::from_column(column, tuning),
        }
    }

    pub fn preset(slope_degrees: f64, preset: SnowPreset) -> Self {
        Self::new(slope_degrees, &preset.column(1.5), &SnowTuning::default())
    }
}

impl Terrain for Plane {
    fn surface(&self, _x: f64, z: f64) -> SurfacePoint {
        let g = -tan(self.slope);
        SurfacePoint {
            height: g * z,
            dhdx: 0.0,
            dhdz: g,
        }
    }
    fn profile(&self, _x: f64, _z: f64, out: &mut ContactProfile) {
        out.clone_from(&self.profile);
    }
    fn appearance(&self, _x: f64, _z: f64) -> SurfaceDesc {
        self.profile.surface
    }
    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: -1.0e6,
            min_z: -1.0e6,
            max_x: 1.0e6,
            max_z: 1.0e6,
        }
    }
}

/// A uniform slope with pipes and walls on it.
#[derive(Clone, Debug)]
pub struct Shaped {
    pub plane: Plane,
    pub shapes: Shapes,
}

impl Terrain for Shaped {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.shapes.over(self.plane.surface(x, z), x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.plane.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.plane.appearance(x, z)
    }
    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.plane.bounds()
    }
    fn shapes(&self) -> Option<&Shapes> {
        Some(&self.shapes)
    }
}

/// Width of each lane, m. Lane 0 starts at `x = 0`.
pub const LANE: f64 = 40.0;
pub const LENGTH: f64 = 700.0;

/// One strip of the test hill, west to east.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// Firm groomed snow, no features.
    Groomed,
    /// 40 cm of cold powder over a firm base.
    Powder,
    Ice,
    Crust,
    Moguls,
    /// A gully with banked walls.
    Gully,
    /// Powder and groomed snow in alternating 30 m bands.
    Seams,
    /// A 3 m drop into powder.
    Drop,
}

pub const LANES: [Lane; 8] = [
    Lane::Groomed,
    Lane::Powder,
    Lane::Ice,
    Lane::Crust,
    Lane::Moguls,
    Lane::Gully,
    Lane::Seams,
    Lane::Drop,
];

impl Lane {
    /// Middle of the lane, m.
    pub fn centre(self) -> f64 {
        let i = LANES.iter().position(|l| *l == self).unwrap_or(0);
        (i as f64 + 0.5) * LANE
    }
}

/// Slope angles down the hill: `(from z, degrees)`, eased between.
const PITCHES: [(f64, f64); 7] = [
    (0.0, 3.0),
    (20.0, 15.0),
    (160.0, 25.0),
    (320.0, 38.0),
    (400.0, 20.0),
    (470.0, 4.0),
    (560.0, 0.0),
];
const EASE: f64 = 16.0;
/// Places in `TestHill::profiles`.
const GROOMED: usize = 0;
const ICE: usize = 2;
const STEP: f64 = 0.5;

#[derive(Clone, Debug)]
pub struct TestHill {
    /// Height of the centreline every `STEP` metres.
    heights: Vec<f64>,
    profiles: Vec<ContactProfile>,
    trees: Vec<Obstacle>,
    west: Vec<Obstacle>,
}

impl Default for TestHill {
    fn default() -> Self {
        Self::new(&SnowTuning::default())
    }
}

fn pitch(z: f64) -> f64 {
    let mut deg = PITCHES[0].1;
    for w in PITCHES.windows(2) {
        let t = smoothstep(w[1].0 - EASE, w[1].0 + EASE, z);
        deg = lerp(deg, w[1].1, t);
    }
    deg * PI / 180.0
}

impl TestHill {
    pub fn new(tuning: &SnowTuning) -> Self {
        let n = (LENGTH / STEP) as usize + 4;
        let mut heights = Vec::with_capacity(n);
        let mut h = 220.0;
        for i in 0..n {
            heights.push(h);
            h -= tan(pitch((i as f64 + 0.5) * STEP)) * STEP;
        }
        let profiles = [
            SnowPreset::FirmGroomed.column(1.5),
            SnowPreset::ColdPowder.over_base(0.4, SnowPreset::FirmGroomed),
            SnowPreset::Ice.column(1.5),
            SnowPreset::Crust.over_base(0.3, SnowPreset::FirmGroomed),
            SnowPreset::SoftGroomed.column(1.5),
        ]
        .iter()
        .map(|c| ContactProfile::from_column(c, tuning))
        .collect();
        let mut hill = Self {
            heights,
            profiles,
            trees: Vec::new(),
            west: Vec::new(),
        };
        // A few trees and rocks outside the lanes, for drawing and crash tests.
        for i in 0..36 {
            let side = if i % 2 == 0 { -8.0 } else { LANE * 8.0 + 8.0 };
            let x = side + 5.0 * sin(f64::from(i) * 2.4);
            let z = 30.0 + f64::from(i) * 15.0;
            let rock = i % 9 == 4;
            let y = hill.height(x, z);
            hill.trees.push(Obstacle {
                kind: if rock {
                    ObstacleKind::Rock
                } else {
                    ObstacleKind::Tree
                },
                position: DVec3::new(x, y, z),
                radius: if rock { 1.1 } else { 0.22 },
                height: 7.0 + 3.0 * sin(f64::from(i) * 1.7),
                variant: i as u32,
            });
        }
        // The western treeline reaches into the playable strip near the boundary.
        let mut rng = crate::math::Pcg32::new(397, 73);
        for _ in 0..1840 {
            let z = rng.range(0., 560.);
            let x = rng.range(-158., -21.) + 7. * sin(z * 0.11);
            if cos(x * 0.06) + sin(z * 0.12) < -0.47 {
                continue;
            }
            let rock = rng.unit() < 0.09;
            let height = rng.range(4., 16.);
            let variant = rng.next_u32();
            let radius = rng.range(0.9, 2.5);
            hill.west.push(Obstacle {
                kind: if rock {
                    ObstacleKind::Rock
                } else {
                    ObstacleKind::Tree
                },
                position: DVec3::new(x, hill.height(x, z), z),
                height,
                variant,
                radius: if rock { radius } else { height * 0.024 },
            });
        }
        hill.west
            .sort_by(|a, b| a.position.x.total_cmp(&b.position.x));
        hill
    }

    /// The hill with nothing on it but one tree, to look at that alone.
    pub fn with_only(tree: Obstacle) -> Self {
        Self::with_obstacles(Vec::from([tree]))
    }

    /// A small stand of trees or rocks in place of the usual test course.
    pub fn with_obstacles(trees: Vec<Obstacle>) -> Self {
        Self {
            trees,
            west: Vec::new(),
            ..Self::default()
        }
    }

    fn base(&self, z: f64) -> (f64, f64) {
        // Cubic Hermite with central slopes: continuous gradient.
        let u = clamp(z / STEP, 1.0, (self.heights.len() - 3) as f64);
        let i = u as usize;
        let t = u - i as f64;
        let h = |k: usize| self.heights[k];
        let (a, b) = (h(i), h(i + 1));
        let (ma, mb) = (0.5 * (h(i + 1) - h(i - 1)), 0.5 * (h(i + 2) - h(i)));
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * a
            + (t3 - 2.0 * t2 + t) * ma
            + (3.0 * t2 - 2.0 * t3) * b
            + (t3 - t2) * mb;
        let dy = (6.0 * t2 - 6.0 * t) * a
            + (3.0 * t2 - 4.0 * t + 1.0) * ma
            + (6.0 * t - 6.0 * t2) * b
            + (3.0 * t2 - 2.0 * t) * mb;
        (y, dy / STEP)
    }

    /// Height added by lane features.
    fn feature(x: f64, z: f64) -> f64 {
        let mut h = 0.0;
        let window = |lane: Lane| {
            let d = libm::fabs(x - lane.centre());
            1.0 - smoothstep(LANE * 0.5 - 8.0, LANE * 0.5 - 1.0, d)
        };
        let m = window(Lane::Moguls);
        if m > 0.0 {
            let along = smoothstep(40.0, 60.0, z) * (1.0 - smoothstep(300.0, 330.0, z));
            let row = z * TAU / 7.0;
            h += m * along * 0.32 * sin(row) * cos((x - Lane::Moguls.centre()) * TAU / 5.0);
        }
        let g = window(Lane::Gully);
        if g > 0.0 {
            let mid = Lane::Gully.centre() + 5.0 * sin(z * TAU / 90.0);
            let d = (x - mid) / 6.0;
            let along = smoothstep(30.0, 60.0, z) * (1.0 - smoothstep(420.0, 470.0, z));
            h -= g * along * 2.6 * exp(-d * d);
        }
        let d = window(Lane::Drop);
        if d > 0.0 {
            // Flat lip, then 3 m lost over 1.2 m.
            h -= d * 3.0 * smoothstep(220.0, 221.2, z) * (1.0 - smoothstep(240.0, 330.0, z));
        }
        h
    }

    /// How much of the ice lane is groomed snow instead: it ends on the runout.
    fn ice_end(z: f64) -> f64 {
        smoothstep(500.0, 540.0, z)
    }

    /// Profile index either side of the nearest seam, and the blend.
    fn lane_mix(&self, x: f64, z: f64) -> (usize, usize, f64) {
        let kind = |lane: Lane| match lane {
            Lane::Groomed => GROOMED,
            Lane::Powder | Lane::Drop => 1,
            Lane::Ice => ICE,
            Lane::Crust => 3,
            Lane::Moguls | Lane::Gully => 4,
            Lane::Seams => 0,
        };
        let i = clamp(x / LANE, 0.0, LANES.len() as f64 - 1.0) as usize;
        if LANES[i] == Lane::Seams {
            let band = z / 30.0;
            let n = band as i64;
            let t = smoothstep(0.0, 3.0 / 30.0, band - n as f64);
            let (now, before) = if n % 2 == 0 { (0, 1) } else { (1, 0) };
            return (before, now, t);
        }
        let from_edge = x - i as f64 * LANE;
        let (a, b, t) = if from_edge < 2.0 && i > 0 {
            (i - 1, i, 0.5 + 0.25 * from_edge)
        } else if from_edge > LANE - 2.0 && i + 1 < LANES.len() {
            (i, i + 1, 0.25 * (from_edge - LANE + 2.0))
        } else {
            (i, i, 1.0)
        };
        (kind(LANES[a]), kind(LANES[b]), t)
    }
}

impl Terrain for TestHill {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let (h, dz) = self.base(z);
        const E: f64 = 1.0e-3;
        let f = Self::feature(x, z);
        SurfacePoint {
            height: h + f,
            dhdx: (Self::feature(x + E, z) - Self::feature(x - E, z)) / (2.0 * E),
            dhdz: dz + (Self::feature(x, z + E) - Self::feature(x, z - E)) / (2.0 * E),
        }
    }

    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        let (a, b, t) = self.lane_mix(x, z);
        let end = Self::ice_end(z);
        if end > 0.0 && (a == ICE || b == ICE) {
            let left = |k: usize| if k == ICE { 1.0 - end } else { 1.0 };
            let (wa, wb) = ((1.0 - t) * left(a), t * left(b));
            out.blend_from(&[
                (&self.profiles[a], wa),
                (&self.profiles[b], wb),
                (&self.profiles[GROOMED], 1.0 - wa - wb),
            ]);
        } else if a == b || t >= 1.0 {
            out.clone_from(&self.profiles[b]);
        } else {
            out.blend_from(&[(&self.profiles[a], 1.0 - t), (&self.profiles[b], t)]);
        }
    }

    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        let (a, b, t) = self.lane_mix(x, z);
        let end = Self::ice_end(z);
        let left = |k: usize| if k == ICE { 1.0 - end } else { 1.0 };
        let (wa, wb) = ((1.0 - t) * left(a), t * left(b));
        SurfaceDesc::blend(&[
            (&self.profiles[a].surface, wa as f32),
            (&self.profiles[b].surface, wb as f32),
            (&self.profiles[GROOMED].surface, (1.0 - wa - wb) as f32),
        ])
    }

    fn obstacles(&self, x: f64, z: f64, radius: f64, visit: &mut dyn FnMut(&Obstacle)) {
        let start = self
            .west
            .partition_point(|o| o.position.x < x - radius - 2.5);
        let west = self.west[start..]
            .iter()
            .take_while(|o| o.position.x <= x + radius + 2.5);
        for o in self.trees.iter().chain(west) {
            let (dx, dz) = (o.position.x - x, o.position.z - z);
            let r = radius + o.radius;
            if dx * dx + dz * dz <= r * r {
                visit(o);
            }
        }
    }

    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: -20.0,
            min_z: fmax(0.0, STEP),
            max_x: LANE * LANES.len() as f64 + 20.0,
            max_z: LENGTH - 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hill_gradient_is_continuous_and_correct() {
        let hill = TestHill::default();
        let e = 1.0e-4;
        for i in 0..4000 {
            let x = 3.0 + f64::from(i % 97) * 3.2;
            let z = 5.0 + f64::from(i) * 0.17;
            let s = hill.surface(x, z);
            let dz = (hill.height(x, z + e) - hill.height(x, z - e)) / (2.0 * e);
            let dx = (hill.height(x + e, z) - hill.height(x - e, z)) / (2.0 * e);
            assert!((s.dhdz - dz).abs() < 1.0e-2, "z slope at {x},{z}");
            assert!((s.dhdx - dx).abs() < 1.0e-2, "x slope at {x},{z}");
        }
    }

    #[test]
    fn lanes_have_the_named_snow() {
        let hill = TestHill::default();
        let hard = |lane: Lane| hill.appearance(lane.centre(), 100.0).hardness;
        assert!(hard(Lane::Ice) > hard(Lane::Groomed));
        assert!(hard(Lane::Groomed) > hard(Lane::Powder));
    }

    #[test]
    fn the_western_treeline_is_solid_inside_the_map() {
        let hill = TestHill::default();
        let mut trees = 0;
        let mut rocks = 0;
        for expected in &hill.west {
            let p = expected.position;
            if !hill.bounds().contains(p.x, p.z) {
                continue;
            }
            let mut found = false;
            hill.obstacles(p.x, p.z, 0., &mut |o| found |= o == expected);
            assert!(found, "{expected:?}");
            match expected.kind {
                ObstacleKind::Tree => trees += 1,
                ObstacleKind::Rock => rocks += 1,
            }
        }
        assert!(trees > 0 && rocks > 0, "{trees} trees and {rocks} rocks");
    }
}
