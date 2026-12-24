//! Firn's southern face. Positions are metres from the NW corner, heights ASL.
#![forbid(unsafe_code)]
pub use firn_sim;
mod generate;
pub mod park;
#[cfg(feature = "fit")]
pub mod real;
mod sample;
pub mod stats;
pub use generate::{Jump, Lip, Mountain, Relief, Stamp};
pub const N: usize = 1601;
pub const M: usize = 801;
pub const DEFAULT_SEED: u64 = 27;
pub struct Mountainside {
    ground: Vec<f32>,
    mask: Vec<u8>,
    seed: u64,
    drops: [(String, f64, f64); 6],
}
impl Mountainside {
    pub fn statistics(&self) -> stats::Stats {
        stats::measure(&self.ground, N)
    }
}

mod cache;
mod maps;
mod snow;
pub use cache::WorldDecode;
use firn_sim::{
    snow::{ContactProfile, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
};
use glam::DVec3;
pub use maps::Land;
use sample::Sample;
pub use snow::WeatherBake;

pub const MOUNTAIN: &str = include_str!("../../../data/mountain.ron");
pub const TARGETS: &str = include_str!("../../../data/terrain_targets.ron");

#[derive(Clone, Debug)]
pub struct DropPoint {
    pub name: String,
    pub position: DVec3,
    /// Unit tangent pointing down the fall line.
    pub facing: DVec3,
}
pub struct World {
    side: Mountainside,
    land: Vec<Land>,
    horizon: Vec<maps::Horizon>,
    placement: maps::Placement,
    grid: Vec<Sample>,
    snow: snow::Snow,
    drops: Vec<DropPoint>,
}
fn weights(x: f64, z: f64, step: f64, n: usize) -> [(usize, f64); 4] {
    let axis = |p: f64| {
        let t = (p / step).clamp(0., (n - 1) as f64);
        let i = (t as usize).min(n - 2);
        (i, t - i as f64)
    };
    let ((i, u), (j, v)) = (axis(x), axis(z));
    let k = j * n + i;
    [
        (k, (1. - u) * (1. - v)),
        (k + 1, u * (1. - v)),
        (k + n, (1. - u) * v),
        (k + n + 1, u * v),
    ]
}
fn nearest(x: f64, z: f64) -> usize {
    let index = |v: f64| ((v * 0.25).round() as usize).min(M - 1);
    index(z) * M + index(x)
}
impl World {
    /// Builds bare ground. Apply the chosen conditions before starting a run.
    pub fn generate(seed: u64) -> Result<Self, String> {
        let targets: stats::Targets = ron::from_str(TARGETS).map_err(|e| e.to_string())?;
        Ok(Self::from_ground(
            Mountain::parse(MOUNTAIN)?.generate_ground(seed, targets.fit),
        ))
    }
    pub fn from_ground(side: Mountainside) -> Self {
        let horizon = maps::skyline(&side);
        Self::assemble(side, horizon)
    }
    fn assemble(side: Mountainside, horizon: Vec<maps::Horizon>) -> Self {
        let mut world = Self {
            grid: side
                .ground
                .iter()
                .map(|&y| Sample { y, amplitude: 0. })
                .collect(),
            land: maps::derive(&side),
            side,
            horizon,
            placement: Default::default(),
            snow: snow::Snow::bare(),
            drops: vec![],
        };
        world.placement = maps::Placement::build(&world);
        world.update_drops();
        world
    }
    fn update_drops(&mut self) {
        self.drops = self
            .side
            .drops
            .iter()
            .map(|(name, x, z)| {
                let s = self.surface(*x, *z);
                let facing = (-DVec3::Y + s.normal() * s.normal().y).normalize_or(DVec3::Z);
                DropPoint {
                    name: name.clone(),
                    position: DVec3::new(*x, s.height, *z),
                    facing,
                }
            })
            .collect()
    }
    pub fn seed(&self) -> u64 {
        self.side.seed
    }
    /// Row-major, north to south, stride N.
    pub fn ground(&self) -> &[f32] {
        &self.side.ground
    }
    pub fn land(&self, x: f64, z: f64) -> &Land {
        &self.land[nearest(x, z)]
    }
    pub fn statistics(&self) -> stats::Stats {
        self.side.statistics()
    }
    pub fn groomed(&self, x: f64, z: f64) -> bool {
        self.side.mask[nearest(x, z)] & generate::GROOM != 0
    }
    pub fn piste(&self, x: f64, z: f64) -> bool {
        self.side.mask[nearest(x, z)] & generate::TRAIL != 0
    }
    pub fn drop_points(&self) -> &[DropPoint] {
        &self.drops
    }
    pub fn trees(&self) -> &[Obstacle] {
        &self.placement.trees
    }
    pub fn rocks(&self) -> &[Obstacle] {
        &self.placement.rocks
    }
}
impl Terrain for World {
    #[inline]
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        sample::sample(&self.grid, N, x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        let p = self.snow.parts(x, z);
        if p.iter().all(|q| std::ptr::eq(q.0, p[0].0)) {
            out.clone_from(p[0].0)
        } else {
            out.blend_from(&p)
        }
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        let parts = self.snow.parts(x, z);
        if parts.iter().all(|q| std::ptr::eq(q.0, parts[0].0)) {
            parts[0].0.surface
        } else {
            SurfaceDesc::blend(&parts.map(|(p, w)| (&p.surface, w as f32)))
        }
    }
    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: 0.,
            min_z: 0.,
            max_x: 3200.,
            max_z: 3200.,
        }
    }
    fn obstacles(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.placement.visit(x, z, r, visit)
    }
}

#[cfg(test)]
mod tests;
