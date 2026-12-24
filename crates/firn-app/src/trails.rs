//! What skiers dug and piled up, for drawing at any distance. A map of 5 cm
//! cells follows the viewer, a map of 20 cm cells reaches four times as far,
//! and an archive of 80 cm cells covers the mountain. Each coarser map holds
//! the average of the finer one, so a trail gets fainter with distance and
//! never wider or darker.
use crate::{bands::Bands, render::texture};
use firn_sim::{
    math::smoothstep,
    snow::{CELL, Cell, SnowTiles, TILE_CELLS, TileKey},
};
use glam::{DVec2, IVec2, Vec4};
use std::collections::HashMap;
use wgpu::*;

/// Edge of a snow tile, m.
const TILE: f64 = CELL * TILE_CELLS as f64;
/// Texels along both maps.
const N: usize = 3072;
/// Cells of 20 cm and of 80 cm along a tile.
const MID: usize = 16;
const COARSE: usize = 4;
/// The archive, 4.1 km on a side.
const ARCHIVE: usize = 5120;
const MIPS: u32 = 8;
/// Frames between two updates of the archive, which only shows far away.
const PAUSE: u32 = 30;

/// Height change and loose snow, or height change and [`stain`], as `f16`.
type Texel = [u16; 2];

/// A number for a half-float texture. Good for anything below 1000.
fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = (bits >> 16 & 0x8000) as u16;
    // Move the exponent and round off thirteen bits.
    let small = (bits & 0x7fff_ffff) as i32 - (112 << 23) + 0x1000;
    if small < 1 << 23 {
        return sign;
    }
    sign | (small >> 13) as u16
}

/// How much darker a cell looks, 0 to 1. Keep in step with `stain` in
/// snow.wgsl, or trails change where one map hands over to the next.
fn stain(c: &Cell) -> f32 {
    let packed = f64::from(c.packed);
    let deep = smoothstep(0.02, 0.07, packed);
    let broken = smoothstep(0.045, 0.14, packed + 1.4 * f64::from(c.loose));
    let track = (packed * 80.).min(1.) * (1. - 0.5 * deep);
    ((track * 0.96 + packed * 4.).min(1.) * (1. - 0.58 * broken)) as f32
}

/// Averages of one tile.
struct Averages {
    mid: Box<[Texel]>,
    coarse: [u8; COARSE * COARSE],
}

impl Averages {
    fn of(cells: &[Cell]) -> Self {
        const STEP: usize = TILE_CELLS / MID;
        let mut sum = [[0.; 2]; MID * MID];
        for (z, row) in cells.as_chunks::<TILE_CELLS>().0.iter().enumerate() {
            for (x, c) in row.iter().enumerate() {
                if c.packed == 0. && c.loose == 0. {
                    continue;
                }
                let s = &mut sum[z / STEP * MID + x / STEP];
                s[0] += c.height_change();
                s[1] += stain(c);
            }
        }
        let share = 1. / (STEP * STEP) as f32;
        let mut coarse = [0.; COARSE * COARSE];
        for (i, s) in sum.iter().enumerate() {
            let step = MID / COARSE;
            coarse[i / MID / step * COARSE + i % MID / step] += s[1] / (step * step) as f32;
        }
        Self {
            mid: sum.map(|s| s.map(|v| half(v * share))).into(),
            coarse: coarse.map(|v| (v * share * 255. + 0.5) as u8),
        }
    }
}

/// A square of tiles around the viewer. World coordinates wrap.
struct Window {
    texture: Texture,
    /// Cells along a tile.
    cells: usize,
    lo: Option<IVec2>,
    /// Which tiles of the texture are not blank.
    full: Vec<bool>,
}

impl Window {
    fn new(d: &Device, label: &str, cells: usize) -> Self {
        let n = N as u32;
        let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
        Self {
            texture: texture(d, label, n, n, 1, TextureFormat::Rg16Float, 1, usage),
            cells,
            lo: None,
            full: vec![false; (N / cells) * (N / cells)],
        }
    }

    fn tiles(&self) -> i32 {
        (N / self.cells) as i32
    }

    fn slot(&self, key: IVec2) -> usize {
        let at = key.rem_euclid(IVec2::splat(self.tiles()));
        (at.y * self.tiles() + at.x) as usize
    }

    fn has(&self, key: IVec2) -> bool {
        let inside = |lo: IVec2| (key - lo).cmpge(IVec2::ZERO).all();
        self.lo
            .is_some_and(|lo| inside(lo) && (key - lo).cmplt(IVec2::splat(self.tiles())).all())
    }

    /// Moves to the viewer and lists the tiles that came into the window.
    fn scroll(&mut self, viewer: DVec2) -> Vec<IVec2> {
        let side = self.tiles();
        let lo = (viewer / TILE).round().as_ivec2() - side / 2;
        let old = self.lo.replace(lo);
        if old == Some(lo) {
            return Vec::new();
        }
        let known = |k: IVec2| {
            old.is_some_and(|o| {
                (k - o).cmpge(IVec2::ZERO).all() && (k - o).cmplt(IVec2::splat(side)).all()
            })
        };
        (0..side * side)
            .map(|i| lo + IVec2::new(i % side, i / side))
            .filter(|k| !known(*k))
            .collect()
    }

    fn write(&mut self, q: &Queue, key: IVec2, data: Option<&[Texel]>) {
        let slot = self.slot(key);
        let was = std::mem::replace(&mut self.full[slot], data.is_some());
        let blank;
        let data = match data {
            Some(data) => data,
            None if was => {
                blank = vec![[0; 2]; self.cells * self.cells];
                &blank
            }
            None => return,
        };
        let at = key.rem_euclid(IVec2::splat(self.tiles())) * self.cells as i32;
        let n = self.cells as u32;
        put(
            q,
            &self.texture,
            0,
            at,
            [n, n],
            4,
            bytemuck::cast_slice(data),
        );
    }

    /// Its middle, world X and Z.
    fn centre(&self) -> DVec2 {
        (self.lo.unwrap_or_default() + self.tiles() / 2).as_dvec2() * TILE
    }
}

fn put(q: &Queue, t: &Texture, mip: u32, at: IVec2, size: [u32; 2], bytes: u32, data: &[u8]) {
    let origin = Origin3d {
        x: at.x as u32,
        y: at.y as u32,
        z: 0,
    };
    q.write_texture(
        TexelCopyTextureInfo {
            mip_level: mip,
            origin,
            ..t.as_image_copy()
        },
        data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * bytes),
            rows_per_image: None,
        },
        Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
}

/// The tracks of one hill as it stands, or as a replay builds them up again.
#[derive(Default)]
struct Session {
    averages: HashMap<IVec2, Averages>,
    bands: Bands,
}

pub struct Trails {
    near: Window,
    mid: Window,
    archive: Texture,
    /// Every mip of the archive, the finest first.
    memory: Vec<u8>,
    /// Tiles the archive still lacks, and frames since it was last brought up
    /// to date.
    waiting: Vec<IVec2>,
    waited: u32,
    live: Session,
    replay: Session,
    replaying: bool,
}

impl Trails {
    pub fn new(d: &Device) -> Self {
        Self {
            near: Window::new(d, "5 cm relief", TILE_CELLS),
            mid: Window::new(d, "20 cm relief", MID),
            archive: d.create_texture(&TextureDescriptor {
                label: Some("valley tracks"),
                size: Extent3d {
                    width: ARCHIVE as u32,
                    height: ARCHIVE as u32,
                    depth_or_array_layers: 1,
                },
                dimension: TextureDimension::D2,
                format: TextureFormat::R8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                mip_level_count: MIPS,
                sample_count: 1,
                view_formats: &[],
            }),
            memory: vec![0; mip(MIPS).0],
            waiting: Vec::new(),
            waited: 0,
            live: Session::default(),
            replay: Session::default(),
            replaying: false,
        }
    }

    pub fn views(&self) -> [TextureView; 3] {
        [&self.near.texture, &self.mid.texture, &self.archive]
            .map(|t| t.create_view(&Default::default()))
    }

    pub fn bands(&mut self) -> &mut Bands {
        &mut self.session().bands
    }

    fn session(&mut self) -> &mut Session {
        if self.replaying {
            &mut self.replay
        } else {
            &mut self.live
        }
    }

    /// Changes between the hill as it stands and a replay, which has snow of
    /// its own, and forgets old tracks where the snow is new. True when every
    /// map has to be drawn again.
    pub fn show(&mut self, q: &Queue, tiles: &mut SnowTiles, replaying: bool) -> bool {
        let other = std::mem::replace(&mut self.replaying, replaying) != replaying;
        let forget = tiles.take_cleared();
        if forget {
            *self.session() = Session::default();
        }
        if other || forget {
            self.redraw(q);
        }
        other || forget
    }

    fn redraw(&mut self, q: &Queue) {
        self.near.lo = None;
        self.mid.lo = None;
        self.waiting.clear();
        self.memory.fill(0);
        let session = if self.replaying {
            &self.replay
        } else {
            &self.live
        };
        for (key, tile) in &session.averages {
            let at = key.rem_euclid(IVec2::splat((ARCHIVE / COARSE) as i32)) * COARSE as i32;
            for (i, v) in tile.coarse.iter().enumerate() {
                let x = at.x as usize + i % COARSE;
                self.memory[(at.y as usize + i / COARSE) * ARCHIVE + x] = *v;
            }
        }
        for level in 1..MIPS {
            let (from, wide) = mip(level - 1);
            let (to, side) = mip(level);
            for i in 0..side * side {
                let at = from + i / side * 2 * wide + i % side * 2;
                self.memory[to + i] = quarter(&self.memory, at, wide);
            }
        }
        for level in 0..MIPS {
            let (from, side) = mip(level);
            let n = side as u32;
            let data = &self.memory[from..from + side * side];
            put(q, &self.archive, level, IVec2::ZERO, [n, n], 1, data);
        }
    }

    /// Brings the maps up to date. Returns the middles of both windows.
    pub fn update(&mut self, q: &Queue, tiles: &mut SnowTiles, viewer: DVec2) -> Vec4 {
        let mut dirty = Vec::new();
        let mut cells = vec![Cell::default(); TILE_CELLS * TILE_CELLS];
        for key in tiles.drain_dirty() {
            let averages = tiles.copy(key, &mut cells).then(|| Averages::of(&cells));
            let key = IVec2::new(key.x, key.z);
            dirty.push((key, averages.as_ref().map_or(!0, |_| touches(&cells))));
            let kept = &mut self.session().averages;
            match averages {
                Some(tile) => kept.insert(key, tile),
                None => kept.remove(&key),
            };
        }
        let mut near = self.near.scroll(viewer);
        let mut mid = self.mid.scroll(viewer);
        for &(key, edges) in &dirty {
            // Rounding off reaches one cell into the next tile.
            for (i, step) in [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]]
                .iter()
                .enumerate()
            {
                let key = key + IVec2::from(*step);
                if edges & 1 << i != 0 && self.near.has(key) && !near.contains(&key) {
                    near.push(key);
                }
            }
            if self.mid.has(key) && !mid.contains(&key) {
                mid.push(key);
            }
        }
        let session = if self.replaying {
            &self.replay
        } else {
            &self.live
        };
        let mut open = Open::default();
        for key in near {
            let any = (0..9).any(|i| {
                let near = key + IVec2::new(i % 3 - 1, i / 3 - 1);
                session.averages.contains_key(&near)
            });
            let data = any.then(|| open.soften(tiles, key));
            self.near.write(q, key, data.as_deref());
        }
        for key in mid {
            let data = session.averages.get(&key).map(|a| &*a.mid);
            self.mid.write(q, key, data);
        }
        self.waiting.extend(dirty.iter().map(|d| d.0));
        self.waited += 1;
        if self.waited >= PAUSE {
            self.waited = 0;
            self.file(q);
        }
        let (a, b) = (self.near.centre().as_vec2(), self.mid.centre().as_vec2());
        Vec4::new(a.x, a.y, b.x, b.y)
    }

    /// Writes the tiles that wait into every mip of the archive.
    fn file(&mut self, q: &Queue) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.sort_unstable_by_key(|k| (k.y, k.x));
        waiting.dedup();
        for key in waiting {
            let coarse = self.session().averages.get(&key);
            let coarse = coarse.map_or([0; COARSE * COARSE], |a| a.coarse);
            let at = key.rem_euclid(IVec2::splat((ARCHIVE / COARSE) as i32)) * COARSE as i32;
            for (i, v) in coarse.iter().enumerate() {
                let x = at.x as usize + i % COARSE;
                self.memory[(at.y as usize + i / COARSE) * ARCHIVE + x] = *v;
            }
            put(q, &self.archive, 0, at, [COARSE as u32; 2], 1, &coarse);
            for level in 1..MIPS {
                let (from, wide) = mip(level - 1);
                let (to, side) = mip(level);
                // Two texels, then one: a tile lies wholly inside.
                let n = (COARSE >> level).max(1);
                let (x, z) = (at.x as usize >> level, at.y as usize >> level);
                let mut patch = Vec::with_capacity(n * n);
                for i in 0..n * n {
                    let (x, z) = (x + i % n, z + i / n);
                    let v = quarter(&self.memory, from + 2 * z * wide + 2 * x, wide);
                    self.memory[to + z * side + x] = v;
                    patch.push(v);
                }
                let at = IVec2::new(x as i32, z as i32);
                put(q, &self.archive, level, at, [n as u32; 2], 1, &patch);
            }
        }
    }
}

fn tile(key: IVec2) -> TileKey {
    TileKey { x: key.x, z: key.y }
}

/// Bit 0, and one more for each side of the tile that has a track on it: west,
/// east, north, south.
fn touches(cells: &[Cell]) -> u8 {
    const LAST: usize = TILE_CELLS - 1;
    let on = |i: usize| cells[i].packed + cells[i].loose > 0.;
    let side = |at: fn(usize) -> usize| (0..TILE_CELLS).any(|i| on(at(i)));
    1 | u8::from(side(|i| i * TILE_CELLS)) << 1
        | u8::from(side(|i| i * TILE_CELLS + LAST)) << 2
        | u8::from(side(|i| i)) << 3
        | u8::from(side(|i| LAST * TILE_CELLS + i)) << 4
}

/// Where a mip starts in the memory of the archive, and its side.
fn mip(level: u32) -> (usize, usize) {
    let side = |l: u32| ARCHIVE >> l;
    ((0..level).map(|l| side(l) * side(l)).sum(), side(level))
}

/// The mean of four texels, the first at `at`.
fn quarter(memory: &[u8], at: usize, wide: usize) -> u8 {
    let sum: u32 = [at, at + 1, at + wide, at + wide + 1]
        .map(|i| u32::from(memory[i]))
        .iter()
        .sum();
    ((sum + 2) / 4) as u8
}

/// Tiles read so far, so that neighbours do not unpack them again.
#[derive(Default)]
struct Open {
    tiles: HashMap<IVec2, Option<Vec<Cell>>>,
}

impl Open {
    /// The cells of a tile, height change and loose snow. A ski either presses
    /// a cell or misses it, so a deep trench has a wall that jumps a whole
    /// cell wherever it crosses the grid. Snow that soft slumps, so round it
    /// off. Shallow marks stay as they are.
    fn soften(&mut self, tiles: &SnowTiles, key: IVec2) -> Vec<Texel> {
        const M: usize = TILE_CELLS + 2;
        const LAST: usize = TILE_CELLS - 1;
        let mut raw = vec![[0.; 2]; M * M];
        for i in 0..9 {
            let side = IVec2::new(i % 3 - 1, i / 3 - 1);
            let cells = self.tiles.entry(key + side).or_insert_with(|| {
                let mut cells = vec![Cell::default(); TILE_CELLS * TILE_CELLS];
                (tiles.copy(tile(key + side), &mut cells)).then_some(cells)
            });
            let Some(cells) = cells else { continue };
            // Where a row or column of the neighbour goes in the padded square.
            let range = |s: i32| match s {
                -1 => (LAST, 0, 1),
                0 => (0, 1, TILE_CELLS),
                _ => (0, M - 1, 1),
            };
            let (from_x, to_x, across) = range(side.x);
            let (from_z, to_z, down) = range(side.y);
            for z in 0..down {
                let row = &cells[(from_z + z) * TILE_CELLS + from_x..][..across];
                let out = &mut raw[(to_z + z) * M + to_x..][..across];
                for (out, c) in out.iter_mut().zip(row) {
                    *out = [c.packed, c.loose];
                }
            }
        }
        let mut all = Vec::with_capacity(TILE_CELLS * TILE_CELLS);
        for z in 1..=TILE_CELLS {
            for x in 1..=TILE_CELLS {
                let at = z * M + x;
                let mean: [f32; 2] = std::array::from_fn(|k| {
                    let row = |i: usize| raw[i - 1][k] + 2. * raw[i][k] + raw[i + 1][k];
                    (row(at - M) + 2. * row(at) + row(at + M)) / 16.
                });
                let soft = ((mean[0].max(mean[1]) - 0.006) / 0.014).clamp(0., 1.);
                let [packed, loose]: [f32; 2] =
                    std::array::from_fn(|k| raw[at][k] + (mean[k] - raw[at][k]) * soft);
                all.push([half(loose - packed), half(loose)]);
            }
        }
        all
    }
}
