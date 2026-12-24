//! Memory of what happened to the snow surface (SPEC section 6.6).
//!
//! 5 cm cells near anything that touched the snow, and coarser track memory
//! that lasts the whole session.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::math::{floor, fmax};

/// Cell size, m.
pub const CELL: f64 = 0.05;
/// Cells along a tile edge, so a tile is 3.2 m square.
pub const TILE_CELLS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TileKey {
    pub x: i32,
    pub z: i32,
}

/// One 5 cm cell. All zero means undisturbed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Depth below the undisturbed surface to which the snow has been pressed, m.
    pub packed: f32,
    /// Loose snow lying on top (berms, landed spray, crater rims), m.
    pub loose: f32,
    /// Net change in snow mass, kg/m². Compaction leaves it at zero.
    pub mass: f32,
    /// 0 to 1, how polished or scraped the surface is. For drawing.
    pub scraped: f32,
    /// A crust here has broken.
    pub broken: bool,
}

impl Cell {
    /// Change in height of the visible surface, m. Negative in a track.
    #[inline]
    pub fn height_change(&self) -> f32 {
        self.loose - self.packed
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    /// Row-major: `cells[z * TILE_CELLS + x]`.
    pub cells: Vec<Cell>,
    /// Goes up on every change.
    pub revision: u32,
    last_used: u64,
}

/// One level of long-lived track memory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackLevel {
    /// Cell size, m.
    pub cell: f64,
    pub tiles: BTreeMap<TileKey, Box<TrackTile>>,
}

/// 64 × 64 coarse cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackTile {
    /// Share of the cell that has been touched, 0 to 255.
    pub coverage: Vec<u8>,
    /// Mean height change of the touched part, m.
    pub height: Vec<f32>,
    pub revision: u32,
}

impl TrackLevel {
    fn new(cell: f64) -> Self {
        Self {
            cell,
            tiles: BTreeMap::new(),
        }
    }

    /// `(coverage 0..1, height change m)` at a world point.
    pub fn sample(&self, x: f64, z: f64) -> (f32, f32) {
        let (key, i) = locate(x, z, self.cell);
        self.tiles.get(&key).map_or((0.0, 0.0), |t| {
            (f32::from(t.coverage[i]) / 255.0, t.height[i])
        })
    }

    fn add(&mut self, x: f64, z: f64, coverage: f32, height: f32) {
        let (key, i) = locate(x, z, self.cell);
        let tile = self.tiles.entry(key).or_insert_with(|| {
            Box::new(TrackTile {
                coverage: alloc::vec![0; TILE_CELLS * TILE_CELLS],
                height: alloc::vec![0.0; TILE_CELLS * TILE_CELLS],
                revision: 0,
            })
        });
        let old = f32::from(tile.coverage[i]) / 255.0;
        let new = (old + coverage).min(1.0);
        let blend = coverage / (old + coverage).max(1.0e-6);
        tile.height[i] += (height - tile.height[i]) * blend;
        tile.coverage[i] = (new * 255.0 + 0.5) as u8;
        tile.revision += 1;
    }
}

/// Splits a world point into a tile and a cell index.
#[inline]
pub fn locate(x: f64, z: f64, cell: f64) -> (TileKey, usize) {
    let (cx, cz) = (floor(x / cell) as i64, floor(z / cell) as i64);
    let n = TILE_CELLS as i64;
    let key = TileKey {
        x: cx.div_euclid(n) as i32,
        z: cz.div_euclid(n) as i32,
    };
    let i = cz.rem_euclid(n) as usize * TILE_CELLS + cx.rem_euclid(n) as usize;
    (key, i)
}

/// Every change skiers have made to the snow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnowTiles {
    tiles: BTreeMap<TileKey, Box<Tile>>,
    /// 20 cm and 80 cm track memory.
    pub tracks: [TrackLevel; 2],
    dirty: Vec<TileKey>,
    clock: u64,
    /// Fine tiles kept before the oldest is dropped into track memory.
    pub capacity: usize,
    /// Mass of loose snow in evicted tiles, kg. Part of the conserved total.
    pub evicted_mass: f64,
    /// Set by `clear()` so the renderer wipes its long-lived track archive.
    #[serde(skip)]
    cleared: bool,
}

impl Default for SnowTiles {
    fn default() -> Self {
        Self::new(3000)
    }
}

impl SnowTiles {
    pub fn new(capacity: usize) -> Self {
        Self {
            tiles: BTreeMap::new(),
            tracks: [TrackLevel::new(0.2), TrackLevel::new(0.8)],
            dirty: Vec::new(),
            clock: 0,
            capacity,
            evicted_mass: 0.0,
            cleared: false,
        }
    }

    /// Fresh snow everywhere.
    pub fn clear(&mut self) {
        let keys: Vec<TileKey> = self.tiles.keys().copied().collect();
        self.tiles.clear();
        self.tracks = [TrackLevel::new(0.2), TrackLevel::new(0.8)];
        self.evicted_mass = 0.0;
        self.dirty = keys;
        self.cleared = true;
    }

    /// Returns `true` once after `clear()` so GPU track archives reset cleanly.
    pub fn take_cleared(&mut self) -> bool {
        core::mem::replace(&mut self.cleared, false)
    }

    pub fn tile(&self, key: TileKey) -> Option<&Tile> {
        self.tiles.get(&key).map(|t| &**t)
    }

    pub fn tiles(&self) -> impl Iterator<Item = (TileKey, &Tile)> {
        self.tiles.iter().map(|(k, t)| (*k, &**t))
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// The cell under a world point. Zero where nothing has happened, and
    /// rebuilt from track memory where the fine tile was evicted.
    pub fn cell(&self, x: f64, z: f64) -> Cell {
        let (key, i) = locate(x, z, CELL);
        if let Some(tile) = self.tiles.get(&key) {
            return tile.cells[i];
        }
        self.coarse_cell(x, z)
    }

    fn coarse_cell(&self, x: f64, z: f64) -> Cell {
        let (coverage, height) = self.tracks[0].sample(x, z);
        Self::from_track(coverage, height)
    }

    fn from_track(coverage: f32, height: f32) -> Cell {
        if coverage < 0.05 {
            return Cell::default();
        }
        let h = height * coverage;
        Cell {
            packed: (-h).max(0.0),
            loose: h.max(0.0),
            ..Cell::default()
        }
    }

    /// Height change of the visible surface, bilinear between cell centres, m.
    pub fn height_change(&self, x: f64, z: f64) -> f64 {
        let (fx, fz) = (x / CELL - 0.5, z / CELL - 0.5);
        let (ix, iz) = (floor(fx), floor(fz));
        let (tx, tz) = (fx - ix, fz - iz);
        let at = |dx: f64, dz: f64| {
            f64::from(
                self.cell((ix + dx + 0.5) * CELL, (iz + dz + 0.5) * CELL)
                    .height_change(),
            )
        };
        let a = at(0.0, 0.0) * (1.0 - tx) + at(1.0, 0.0) * tx;
        let b = at(0.0, 1.0) * (1.0 - tx) + at(1.0, 1.0) * tx;
        a * (1.0 - tz) + b * tz
    }

    /// Changes one cell, creating its tile if needed.
    pub fn edit(&mut self, x: f64, z: f64, change: impl FnOnce(&mut Cell)) {
        let (key, i) = locate(x, z, CELL);
        self.clock += 1;
        let tile = match self.tiles.get_mut(&key) {
            Some(tile) => tile,
            None => {
                self.create(key);
                self.tiles.get_mut(&key).expect("just inserted")
            }
        };
        let old = tile.cells[i];
        let cell = &mut tile.cells[i];
        change(cell);
        let new = *cell;
        tile.last_used = self.clock;
        if new == old {
            return;
        }
        // Edits alternate between a few tiles at a seam. Bound the search
        // even when a headless replay never drains the dirty list.
        if !self.dirty[self.dirty.len().saturating_sub(4)..].contains(&key) {
            self.dirty.push(key);
        }
        tile.revision += 1;

        let fresh = old.packed == 0.0 && old.loose == 0.0;
        for level in &mut self.tracks {
            let share = ((CELL * CELL) / (level.cell * level.cell)) as f32;
            level.add(
                x,
                z,
                if fresh { share } else { share * 0.1 },
                new.height_change(),
            );
        }
    }

    fn create(&mut self, key: TileKey) {
        let mut cells = Vec::new();
        if self.tiles.len() >= self.capacity {
            let oldest = self
                .tiles
                .iter()
                .min_by_key(|(_, t)| t.last_used)
                .map(|(k, _)| *k);
            if let Some(old) = oldest
                && let Some(tile) = self.tiles.remove(&old)
            {
                self.evicted_mass += tile_mass(&tile);
                self.dirty.push(old);
                cells = tile.cells;
                cells.clear();
            }
        }
        cells.resize(TILE_CELLS * TILE_CELLS, Cell::default());
        let level = &self.tracks[0];
        if level.cell == 4.0 * CELL {
            // A fine tile lies wholly inside one archive tile. Restore only
            // touched 4x4 blocks, with one tree lookup for the whole tile.
            const N: usize = TILE_CELLS / 4;
            let parent = TileKey {
                x: key.x.div_euclid(4),
                z: key.z.div_euclid(4),
            };
            if let Some(track) = level.tiles.get(&parent) {
                let x0 = key.x.rem_euclid(4) as usize * N;
                let z0 = key.z.rem_euclid(4) as usize * N;
                for z in 0..N {
                    for x in 0..N {
                        let i = (z0 + z) * TILE_CELLS + x0 + x;
                        if track.coverage[i] == 0 {
                            continue;
                        }
                        let c =
                            Self::from_track(f32::from(track.coverage[i]) / 255., track.height[i]);
                        for row in 4 * z..4 * z + 4 {
                            let start = row * TILE_CELLS + 4 * x;
                            cells[start..start + 4].fill(c);
                        }
                    }
                }
            }
        } else if !level.tiles.is_empty() {
            // Nonstandard archive spacing can straddle a tile boundary.
            let size = CELL * TILE_CELLS as f64;
            let (x0, z0) = (f64::from(key.x) * size, f64::from(key.z) * size);
            for (i, c) in cells.iter_mut().enumerate() {
                let (x, z) = (i % TILE_CELLS, i / TILE_CELLS);
                *c = self.coarse_cell(x0 + (x as f64 + 0.5) * CELL, z0 + (z as f64 + 0.5) * CELL);
            }
        }
        self.tiles.insert(
            key,
            Box::new(Tile {
                cells,
                revision: 0,
                last_used: self.clock,
            }),
        );
    }

    /// Drops loose snow over a round patch. Mass is conserved exactly up to
    /// `f32` rounding.
    pub fn deposit(&mut self, x: f64, z: f64, mass: f64, radius: f64, density: f64) {
        let r = fmax(radius, CELL * 0.5);
        let n = libm::ceil(r / CELL) as i32;
        // Revisit the small footprint in the same order instead of
        // allocating a temporary buffer for every landing.
        let weights = || {
            (-n..=n).flat_map(|j| {
                (-n..=n).filter_map(move |i| {
                    let (dx, dz) = (f64::from(i) * CELL, f64::from(j) * CELL);
                    let w = 1.0 - (dx * dx + dz * dz) / (r * r + CELL * CELL);
                    (w > 0.0).then_some((dx, dz, w))
                })
            })
        };
        let total: f64 = weights().map(|(_, _, w)| w).sum();
        for (dx, dz, w) in weights() {
            let per_area = mass * w / total / (CELL * CELL);
            self.edit(x + dx, z + dz, |c| {
                c.mass += per_area as f32;
                c.loose += (per_area / density) as f32;
            });
        }
    }

    /// Sum of mass changes over every tile, kg. Zero for pure compaction.
    pub fn net_mass(&self) -> f64 {
        self.tiles.values().map(|t| tile_mass(t)).sum::<f64>() + self.evicted_mass
    }

    /// Tiles changed since the last call, without repeats. The renderer calls
    /// this once a frame.
    pub fn drain_dirty(&mut self) -> Vec<TileKey> {
        let mut out = core::mem::take(&mut self.dirty);
        out.sort_unstable();
        out.dedup();
        out
    }
}

fn tile_mass(tile: &Tile) -> f64 {
    tile.cells
        .iter()
        .map(|c| f64::from(c.mass) * CELL * CELL)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_negative_cells() {
        let (key, i) = locate(-0.01, -0.01, CELL);
        assert_eq!(key, TileKey { x: -1, z: -1 });
        assert_eq!(i, TILE_CELLS * TILE_CELLS - 1);
    }

    #[test]
    fn deposit_conserves_mass() {
        let mut tiles = SnowTiles::default();
        for i in 0..200 {
            let a = f64::from(i) * 0.37;
            tiles.deposit(a, -a * 0.5, 0.31, 0.05 + 0.001 * f64::from(i), 200.0);
        }
        assert!((tiles.net_mass() / (200.0 * 0.31) - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn eviction_keeps_a_coarse_track() {
        let mut tiles = SnowTiles::new(4);
        for i in 0..2000 {
            let z = f64::from(i) * CELL;
            tiles.edit(0.02, z, |c| c.packed = 0.2);
            tiles.edit(0.07, z, |c| c.packed = 0.2);
        }
        assert!(tiles.len() <= 4);
        assert!(tiles.tile(TileKey { x: 0, z: 0 }).is_none());
        let far = tiles.tracks[1].sample(0.05, 1.0);
        assert!(far.0 > 0.05 && far.1 < -0.1, "{far:?}");
        assert!(tiles.cell(0.05, 1.0).packed > 0.02);
    }

    #[test]
    fn restored_cells_match_coarse_samples_across_tile_boundaries() {
        let mut tiles = SnowTiles::new(1);
        for (x, z) in [(-13., -3.2), (3.2, 0.), (0., 12.8)] {
            let (key, _) = locate(x, z, CELL);
            let at =
                |i: usize, axis: i32| (axis as f64 * TILE_CELLS as f64 + i as f64 + 0.5) * CELL;
            for i in 0..TILE_CELLS {
                tiles.edit(at(i, key.x), at(TILE_CELLS - 1 - i, key.z), |c| {
                    c.packed = (i + 1) as f32 * 0.001
                });
            }
            tiles.edit(50., 50., |c| c.packed = 0.3);
            let mut expected = Vec::new();
            for j in 0..TILE_CELLS {
                for i in 0..TILE_CELLS {
                    expected.push(tiles.cell(at(i, key.x), at(j, key.z)));
                }
            }
            assert!(expected.iter().any(|c| c.packed > 0.));
            tiles.edit(x, z, |_| {});
            assert_eq!(tiles.tile(key).unwrap().cells, expected);
        }
    }

    #[test]
    fn eviction_reuses_storage_without_leaking_cell_state() {
        let mut tiles = SnowTiles::new(1);
        tiles.edit(0., 0., |c| {
            c.broken = true;
            c.mass = 3.;
            c.loose = 0.1;
        });
        let mass = tiles.net_mass();
        let old = tiles.tiles().next().unwrap().1.cells.as_ptr();
        tiles.edit(-3.2, -3.2, |_| {});
        let tile = tiles.tiles().next().unwrap().1;
        assert_eq!(tile.cells.as_ptr(), old);
        assert!(tile.cells.iter().all(|c| *c == Cell::default()));
        assert_eq!(tiles.net_mass(), mass);
    }

    #[test]
    fn dirty_list_reports_each_tile_once() {
        let mut tiles = SnowTiles::default();
        for i in 0..10 {
            tiles.edit(f64::from(i) * 0.01, 0.0, |c| c.packed += 0.01);
            tiles.edit(10.0, 0.0, |c| c.packed += 0.01);
        }
        assert_eq!(tiles.dirty.len(), 2);
        assert_eq!(tiles.drain_dirty().len(), 2);
        assert!(tiles.drain_dirty().is_empty());
    }
}
