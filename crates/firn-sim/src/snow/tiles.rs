//! Memory of what happened to the snow surface (SPEC section 6.6).
//!
//! 5 cm cells near anything that touched the snow. Tiles out of use go on a
//! shelf, packed small, and come back as they were.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::math::{exp, floor, fmax};

/// Cell size, m.
pub const CELL: f64 = 0.05;
/// Cells along a tile edge, so a tile is 3.2 m square.
pub const TILE_CELLS: usize = 64;
/// Tiles packed away before the oldest is forgotten, about thirty long runs.
const SHELF: usize = 40_000;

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
    /// A fallen skier pressed this patch. Its banks crumble into the
    /// slide more readily than the walls of a clean ski cut. Drawing only.
    pub churned: bool,
}

impl Cell {
    /// Relief and the harder surface underneath fade together. The mass
    /// ledger measures transport, not the contrast of a track with its bed.
    fn settle(&mut self, left: f32) {
        self.packed *= left;
        self.loose *= left;
        self.scraped *= left;
    }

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
    weather: f64,
}

impl Tile {
    fn settle(&mut self, weather: f64) -> bool {
        let age = weather - self.weather;
        if age < 0.04 {
            return false;
        }
        let left = exp(-age) as f32;
        for c in &mut self.cells {
            c.settle(left);
        }
        self.weather = weather;
        self.revision += 1;
        true
    }
}

/// A tile nobody has touched for a while. The same cells at a twentieth of the
/// size: an old track keeps its shape for the whole session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Shelved {
    /// One bit for each cell that is not empty, row by row.
    touched: Vec<u64>,
    /// How many cells come before each row.
    before: Vec<u16>,
    cells: Vec<Small>,
    last_used: u64,
    weather: f64,
}

/// Depths in steps of 0.02 mm, polish in steps of 1/127 next to the crust bit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Small {
    packed: u16,
    loose: u16,
    scraped: u8,
    churned: bool,
}

const STEP: f32 = 0.000_02;

impl Small {
    fn of(c: &Cell) -> Self {
        let depth = |m: f32| (m / STEP + 0.5).clamp(0.0, 65_535.0) as u16;
        Self {
            packed: depth(c.packed),
            loose: depth(c.loose),
            scraped: ((c.scraped.clamp(0.0, 1.0) * 127.0 + 0.5) as u8) << 1 | u8::from(c.broken),
            churned: c.churned,
        }
    }

    fn cell(self) -> Cell {
        Cell {
            packed: f32::from(self.packed) * STEP,
            loose: f32::from(self.loose) * STEP,
            mass: 0.0,
            scraped: f32::from(self.scraped >> 1) / 127.0,
            broken: self.scraped & 1 == 1,
            churned: self.churned,
        }
    }
}

impl Shelved {
    fn new(tile: &Tile) -> Self {
        let mut out = Self {
            touched: Vec::with_capacity(TILE_CELLS),
            before: Vec::with_capacity(TILE_CELLS),
            cells: Vec::new(),
            last_used: tile.last_used,
            weather: tile.weather,
        };
        for row in tile.cells.as_chunks::<TILE_CELLS>().0 {
            out.before.push(out.cells.len() as u16);
            let mut bits = 0u64;
            for (x, c) in row.iter().enumerate() {
                // A dusting that no one can see or feel is not worth its place.
                if c.packed > 0.000_2 || c.loose > 0.001 || c.scraped > 0.04 || c.broken {
                    bits |= 1 << x;
                    out.cells.push(Small::of(c));
                }
            }
            out.touched.push(bits);
        }
        out.cells.shrink_to_fit();
        out
    }

    fn cell(&self, i: usize) -> Cell {
        let (row, bit) = (i / TILE_CELLS, 1u64 << (i % TILE_CELLS));
        if self.touched[row] & bit == 0 {
            return Cell::default();
        }
        let left = (self.touched[row] & (bit - 1)).count_ones() as usize;
        self.cells[usize::from(self.before[row]) + left].cell()
    }

    fn unpack(&self, out: &mut [Cell]) {
        let mut cells = self.cells.iter();
        for (row, &bits) in self.touched.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if let Some(c) = cells.next() {
                    out[row * TILE_CELLS + x] = c.cell();
                }
            }
        }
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
    #[serde(default)]
    pub sluff: super::Sluff,
    /// Integrated wind and snowfall, in e-folds of track relief.
    weather: f64,
    cursor: Option<TileKey>,
    tiles: BTreeMap<TileKey, Box<Tile>>,
    shelf: BTreeMap<TileKey, Shelved>,
    dirty: Vec<TileKey>,
    clock: u64,
    /// Tiles kept open before the oldest is packed away.
    pub capacity: usize,
    /// Mass of the snow in tiles packed away, kg. Part of the conserved total.
    pub evicted_mass: f64,
    /// Set by `clear()` so the renderer wipes its long-lived track archive.
    #[serde(skip)]
    cleared: bool,
}

impl Default for SnowTiles {
    fn default() -> Self {
        Self::new(1500)
    }
}

impl SnowTiles {
    pub fn new(capacity: usize) -> Self {
        Self {
            sluff: Default::default(),
            weather: 0.,
            cursor: None,
            tiles: BTreeMap::new(),
            shelf: BTreeMap::new(),
            dirty: Vec::new(),
            clock: 0,
            capacity,
            evicted_mass: 0.0,
            cleared: true,
        }
    }

    pub fn weather(&self) -> f64 {
        self.weather
    }

    /// Visit one open tile per 16 ticks. Collect a few percent of weather
    /// before touching all 4096 cells. Old tiles on the shelf settle on read.
    pub fn weather_by(&mut self, amount: f64) {
        use core::ops::Bound::{Excluded, Unbounded};
        if amount <= 0. {
            return;
        }
        self.weather += amount;
        let next = self
            .cursor
            .and_then(|k| self.tiles.range((Excluded(k), Unbounded)).next());
        let Some((&key, _)) = next.or_else(|| self.tiles.first_key_value()) else {
            return;
        };
        self.cursor = Some(key);
        if let Some(tile) = self.tiles.get_mut(&key)
            && tile.settle(self.weather)
        {
            self.dirty.push(key);
        }
    }

    /// A replay can skip a whole stretch at once.
    pub fn weather_to(&mut self, weather: f64) {
        if weather <= self.weather {
            return;
        }
        self.weather = weather;
        for (key, tile) in &mut self.tiles {
            if tile.settle(weather) {
                self.dirty.push(*key);
            }
        }
    }

    /// Fresh snow everywhere.
    pub fn clear(&mut self) {
        let keys = self
            .tiles
            .keys()
            .chain(self.shelf.keys())
            .copied()
            .collect();
        self.sluff = Default::default();
        self.cursor = None;
        self.tiles.clear();
        self.shelf.clear();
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

    /// The cell under a world point. Zero where nothing has happened.
    pub fn cell(&self, x: f64, z: f64) -> Cell {
        let (key, i) = locate(x, z, CELL);
        match self.tiles.get(&key) {
            Some(tile) => tile.cells[i],
            None => self.shelf.get(&key).map_or_else(Cell::default, |t| {
                let mut c = t.cell(i);
                c.settle(exp(t.weather - self.weather) as f32);
                c
            }),
        }
    }

    /// Copies the cells of a tile, in use or packed away. False, with `out`
    /// untouched, where nothing has happened.
    pub fn copy(&self, key: TileKey, out: &mut [Cell]) -> bool {
        if let Some(tile) = self.tiles.get(&key) {
            out.copy_from_slice(&tile.cells);
        } else if let Some(tile) = self.shelf.get(&key) {
            out.fill(Cell::default());
            tile.unpack(out);
            let left = exp(tile.weather - self.weather) as f32;
            for c in out {
                c.settle(left);
            }
        } else {
            return false;
        }
        true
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
        if tile.settle(self.weather) {
            self.dirty.push(key);
        }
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
                self.shelve(old, &tile);
                cells = tile.cells;
                cells.clear();
            }
        }
        cells.resize(TILE_CELLS * TILE_CELLS, Cell::default());
        if let Some(old) = self.shelf.remove(&key) {
            old.unpack(&mut cells);
            let left = exp(old.weather - self.weather) as f32;
            for c in &mut cells {
                c.settle(left);
            }
        }
        self.tiles.insert(
            key,
            Box::new(Tile {
                cells,
                revision: 0,
                last_used: self.clock,
                weather: self.weather,
            }),
        );
    }

    fn shelve(&mut self, key: TileKey, tile: &Tile) {
        let small = Shelved::new(tile);
        if small.cells.is_empty() {
            return;
        }
        if self.shelf.len() >= SHELF {
            let oldest = self.shelf.iter().min_by_key(|(_, t)| t.last_used);
            if let Some(old) = oldest.map(|(k, _)| *k) {
                self.shelf.remove(&old);
                self.dirty.push(old);
            }
        }
        self.shelf.insert(key, small);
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
    fn storm_fills_a_cut_and_its_lip_even_on_the_shelf() {
        for (preset, range) in [(0, 0.97..1.01), (2, 0.19..0.24)] {
            let setup = crate::sim::Setup::in_weather(
                Default::default(),
                &crate::weather::presets()[preset],
            );
            let mut tiles = SnowTiles::new(1);
            for x in [0., 5.] {
                tiles.edit(x, 0., |c| {
                    c.packed = 0.12;
                    c.loose = 0.03;
                    c.scraped = 0.7;
                    c.mass = 0.1;
                });
            }
            let mass = tiles.net_mass();
            for _ in 0..5625 {
                tiles.weather_by(0.016 * setup.weather_rate());
            }
            for x in [5., 0.] {
                let c = tiles.cell(x, 0.);
                assert!(range.contains(&(c.height_change() / -0.09)), "{c:?}");
                assert!(range.contains(&(c.loose / 0.03)));
                assert!(range.contains(&(c.scraped / 0.7)));
            }
            tiles.edit(0., 0., |c| c.loose += 0.04);
            assert!(range.contains(&((tiles.cell(0., 0.).loose - 0.04) / 0.03)));
            assert!((tiles.net_mass() - mass).abs() < 0.00001);
        }
    }

    #[test]
    fn replay_seek_does_not_age_a_fresh_crossing_twice() {
        let mut tiles = SnowTiles::default();
        tiles.edit(0., 0., |c| c.packed = 0.1);
        tiles.weather_by(1.);
        tiles.edit(0., 0., |c| c.packed += 0.1);
        tiles.weather_to(1.5);
        let expected = 0.1 * (exp(-1.5) + exp(-0.5));
        assert!((f64::from(tiles.cell(0., 0.).packed) - expected).abs() < 1e-6);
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
    fn a_track_keeps_its_shape_when_its_tile_is_packed_away() {
        let mut tiles = SnowTiles::new(4);
        // A groove that wanders over the grid, with a lip on one side.
        let depth = |z: i32, x: i32| match x - z / 9 {
            0 => (0.003, 0.0),
            1 | 2 => (0.21 + 0.0001 * z as f32, 0.0),
            3 => (0.0, 0.034),
            _ => (0.0, 0.0),
        };
        let at = |i: i32| (f64::from(i) + 0.5) * CELL;
        for z in -900..900 {
            for x in -110..110 {
                let (packed, loose) = depth(z, x);
                if packed + loose > 0.0 {
                    tiles.edit(at(x), at(z), |c| {
                        (c.packed, c.loose, c.scraped, c.broken) = (packed, loose, 0.5, x % 2 == 0);
                        c.churned = x % 3 == 0;
                    });
                }
            }
        }
        assert!(tiles.len() <= 4);
        let check = |tiles: &SnowTiles| {
            for z in -900..900 {
                for x in -110..110 {
                    let c = tiles.cell(at(x), at(z));
                    let (packed, loose) = depth(z, x);
                    let off = (c.packed - packed).abs().max((c.loose - loose).abs());
                    assert!(off < 0.000_02, "{x} {z}: {c:?}");
                    let half = if packed + loose > 0.0 { 0.5 } else { 0.0 };
                    assert!((c.scraped - half).abs() < 0.01);
                    assert_eq!(c.churned, packed + loose > 0. && x % 3 == 0);
                }
            }
        };
        check(&tiles);
        // Skiing over it again opens the tiles once more, still the same.
        for z in -900..900 {
            tiles.edit(at(z / 9 + 40), at(z), |c| c.mass += 1.0);
        }
        assert!(tiles.len() <= 4);
        check(&tiles);
        let mut copy = alloc::vec![Cell::default(); TILE_CELLS * TILE_CELLS];
        let key = locate(at(-90), at(-900), CELL).0;
        assert!(tiles.tile(key).is_none() && tiles.copy(key, &mut copy));
        assert!(copy.iter().any(|c| c.packed > 0.1));
        tiles.clear();
        assert!(!tiles.copy(key, &mut copy) && tiles.drain_dirty().contains(&key));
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
