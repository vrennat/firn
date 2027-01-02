//! Flood only the connected bed of each basin. Other valleys, including
//! the lift station below the outlet, may lie below the same water level.
use crate::{Mountainside, World, sample};
use firn_sim::{sim::Spawn, terrain::Water};
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3;

pub(crate) struct Basin {
    pub level: f64,
    #[cfg(not(target_arch = "wasm32"))]
    pub seed: (usize, usize),
    // The first few lanes cut through forest. Later ones clear only the ski width.
    pub clearings: usize,
    pub shore: &'static [Spawn],
}

#[derive(Default)]
pub(crate) struct Lakes {
    basins: &'static [Basin],
    // Basin number plus one at each submerged post in the flooded rectangle.
    // Rebuilt from bare ground on cache decode as well as a fresh build.
    cells: Vec<u8>,
    origin: (usize, usize),
    width: usize,
}

impl Lakes {
    pub fn fill(side: &Mountainside) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        if side.mountain.id == crate::horseshoe::ID {
            return Self::flood(side, crate::horseshoe::BASINS);
        }
        let _ = side;
        Self::default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn flood(side: &Mountainside, basins: &'static [Basin]) -> Self {
        let n = side.n();
        let mut cells = vec![0u8; n * n];
        let mut lo = (n, n);
        let mut hi = (0, 0);
        let mut todo = Vec::new();
        for (i, b) in basins.iter().enumerate() {
            let (x, z) = b.seed;
            todo.push(z / 2 * n + x / 2);
            while let Some(k) = todo.pop() {
                if cells[k] != 0 || side.ground[k] >= b.level as f32 {
                    continue;
                }
                cells[k] = i as u8 + 1;
                let (x, z) = (k % n, k / n);
                lo = (lo.0.min(x), lo.1.min(z));
                hi = (hi.0.max(x), hi.1.max(z));
                if x > 0 {
                    todo.push(k - 1);
                }
                if z > 0 {
                    todo.push(k - n);
                }
                if x + 1 < n {
                    todo.push(k + 1);
                }
                if z + 1 < n {
                    todo.push(k + n);
                }
            }
        }
        if lo.0 > hi.0 {
            return Self::default();
        }
        let width = hi.0 - lo.0 + 1;
        let mut rect = Vec::with_capacity(width * (hi.1 - lo.1 + 1));
        for j in lo.1..=hi.1 {
            rect.extend_from_slice(&cells[j * n + lo.0..=j * n + hi.0]);
        }
        Self {
            basins,
            cells: rect,
            origin: lo,
            width,
        }
    }

    fn at(&self, x: usize, z: usize) -> Option<u8> {
        let i = x.checked_sub(self.origin.0)?;
        let j = z.checked_sub(self.origin.1)?;
        if i >= self.width {
            return None;
        }
        self.cells.get(j * self.width + i)?.checked_sub(1)
    }

    // Falling snow melts in open water. Keep submerged posts at bed level.
    pub fn melt(&self, side: &Mountainside, grid: &mut [sample::Sample]) {
        if self.cells.is_empty() {
            return;
        }
        let n = side.n();
        for (j, row) in self.cells.chunks_exact(self.width).enumerate() {
            let start = (self.origin.1 + j) * n + self.origin.0;
            for (i, &id) in row.iter().enumerate() {
                if id == 0 {
                    continue;
                }
                let k = start + i;
                grid[k].y = side.ground[k];
                grid[k].amplitude = 0.;
            }
        }
    }

    pub fn shore(&self, basin: u8) -> &[Spawn] {
        self.basins.get(usize::from(basin)).map_or(&[], |b| b.shore)
    }

    /// Keep the narrow strip out of a shore start clear of trees and loose
    /// rocks. Do this after drawing the random variant, as for rail approaches,
    /// so the rest of the forest keeps its positions.
    pub fn exit_lane(&self, x: f64, z: f64, radius: f64) -> bool {
        if self.cells.is_empty() {
            return false;
        }
        let dx = x - (self.origin.0 * 2) as f64;
        let dz = z - (self.origin.1 * 2) as f64;
        let height = self.cells.len() / self.width;
        if dx < -100.
            || dz < -100.
            || dx > (2 * self.width) as f64 + 100.
            || dz > (2 * height) as f64 + 100.
        {
            return false;
        }
        self.basins.iter().any(|b| {
            b.shore[b.clearings..].iter().any(|s| {
                let (u, v) = (x - s.x, z - s.z);
                let d = (u * s.heading.x + v * s.heading.z).clamp(0., 36.);
                (u - d * s.heading.x).powi(2) + (v - d * s.heading.z).powi(2)
                    < (radius + 2.5).powi(2)
            })
        })
    }

    pub fn sample(&self, w: &World, x: f64, z: f64) -> Option<Water> {
        if self.cells.is_empty() || !(0. ..w.size()).contains(&x) || !(0. ..w.size()).contains(&z) {
            return None;
        }
        let (i, j) = ((x * 0.5) as usize, (z * 0.5) as usize);
        let basin = self
            .at(i, j)
            .or_else(|| self.at(i + 1, j))
            .or_else(|| self.at(i, j + 1))
            .or_else(|| self.at(i + 1, j + 1))?;
        let level = self.basins[usize::from(basin)].level;
        let depth = level - sample::sample(&w.grid, w.posts(), x, z).height;
        (depth > 0.).then_some(Water {
            basin,
            level,
            depth,
        })
    }
}

impl World {
    /// Recover a saved position on the nearest usable bank. Keep dry
    /// starts, including their heading and speed, exactly as recorded.
    pub fn dry_start(&self, start: Spawn) -> Spawn {
        use firn_sim::terrain::Terrain;
        let Some(water) = self.water(start.x, start.z) else {
            return start;
        };
        let distance =
            |p: &Spawn| (p.x - start.x) * (p.x - start.x) + (p.z - start.z) * (p.z - start.z);
        self.shore(water.basin)
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .copied()
            .unwrap_or(start)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const fn bank(x: f64, z: f64, dx: f64, dz: f64) -> Spawn {
    Spawn {
        x,
        z,
        heading: DVec3::new(dx, 0., dz),
        speed: 0.,
    }
}
