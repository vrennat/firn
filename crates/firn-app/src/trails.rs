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
/// Old tiles smoothed in one frame, when skiing and after a jump elsewhere.
const STEP: usize = 12;
const JUMP: usize = 160;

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

/// How much darker a cell looks, 0 to 1. Keep in step with `cavity` in
/// snow.wgsl, or trails change where the cells hand over to their averages.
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
    /// The first and the last column and row with a track on them.
    extent: [IVec2; 2],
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
            extent: extent(cells),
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
    /// Tiles with tracks that `near` still lacks.
    coming: Vec<IVec2>,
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
            coming: Vec::new(),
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
        self.coming.clear();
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
            let all = [IVec2::ZERO, IVec2::splat(TILE_CELLS as i32)];
            dirty.push((key, averages.as_ref().map_or(all, |a| a.extent)));
            let kept = &mut self.session().averages;
            match averages {
                Some(tile) => kept.insert(key, tile),
                None => kept.remove(&key),
            };
        }
        let mut near = Vec::new();
        let new = self.near.scroll(viewer);
        let mut mid = self.mid.scroll(viewer);
        for &(key, extent) in &dirty {
            for i in 0..9 {
                let side = IVec2::new(i % 3 - 1, i / 3 - 1);
                let other = key + side;
                if self.near.has(other) && reaches(extent, side) && !near.contains(&other) {
                    near.push(other);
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
        // Wipe what the map held of other ground at once. The tracks there come
        // in from the near side, a few in each frame.
        let budget = if new.len() > N { JUMP } else { STEP };
        for key in new {
            self.near.write(q, key, None);
            let tracked = (0..9).any(|i| {
                let side = IVec2::new(i % 3 - 1, i / 3 - 1);
                let near = session.averages.get(&(key - side));
                near.is_some_and(|a| reaches(a.extent, side))
            });
            if tracked {
                self.coming.push(key);
            }
        }
        self.coming
            .retain(|k| self.near.has(*k) && !near.contains(k));
        let off = |k: &IVec2| ((k.as_dvec2() + 0.5) * TILE).distance_squared(viewer);
        (self.coming).sort_by(|a, b| off(b).total_cmp(&off(a)));
        let rest = self.coming.len().saturating_sub(budget);
        near.extend(self.coming.drain(rest..));
        let mut open = Open::default();
        for key in near {
            self.near.write(q, key, Some(&open.read(tiles, key)));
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

/// The first and the last column and row of a tile with a track on them.
fn extent(cells: &[Cell]) -> [IVec2; 2] {
    let mut out = [IVec2::MAX, IVec2::MIN];
    for (i, c) in cells.iter().enumerate() {
        if c.packed + c.loose > 0. {
            let at = IVec2::new((i % TILE_CELLS) as i32, (i / TILE_CELLS) as i32);
            out = [out[0].min(at), out[1].max(at)];
        }
    }
    out
}

/// Whether the smoothed copy of the tile `side` of this one depends on it.
fn reaches([first, last]: [IVec2; 2], side: IVec2) -> bool {
    let (n, reach) = (TILE_CELLS as i32, REACH as i32);
    (0..2).all(|i| match side[i] {
        -1 => first[i] < reach,
        0 => true,
        _ => last[i] >= n - reach,
    })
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

/// Cells around a tile that its smoothed copy depends on.
const REACH: usize = 8;
const PADDED: usize = TILE_CELLS + 2 * REACH;

/// Tiles read so far, so that neighbours do not unpack them again.
#[derive(Default)]
struct Open {
    tiles: HashMap<IVec2, Option<Vec<Cell>>>,
}

impl Open {
    /// The cells of a tile, height change and loose snow, as snow that soft
    /// lies. See [`soften`].
    fn read(&mut self, tiles: &SnowTiles, key: IVec2) -> Vec<Texel> {
        let mut raw = vec![[0.; 2]; PADDED * PADDED];
        for i in 0..9 {
            let side = IVec2::new(i % 3 - 1, i / 3 - 1);
            let cells = self.tiles.entry(key + side).or_insert_with(|| {
                let mut cells = vec![Cell::default(); TILE_CELLS * TILE_CELLS];
                (tiles.copy(tile(key + side), &mut cells)).then_some(cells)
            });
            let Some(cells) = cells else { continue };
            // Where a row or column of the neighbour goes in the padded square.
            let range = |s: i32| match s {
                -1 => (TILE_CELLS - REACH, 0, REACH),
                0 => (0, REACH, TILE_CELLS),
                _ => (0, REACH + TILE_CELLS, REACH),
            };
            let (from_x, to_x, across) = range(side.x);
            let (from_z, to_z, down) = range(side.y);
            for z in 0..down {
                let row = &cells[(from_z + z) * TILE_CELLS + from_x..][..across];
                let out = &mut raw[(to_z + z) * PADDED + to_x..][..across];
                for (out, c) in out.iter_mut().zip(row) {
                    *out = [c.packed, c.loose];
                }
            }
        }
        let cells = soften(&raw);
        let texel = |[packed, loose]: [f32; 2]| [half(loose - packed), half(loose)];
        cells.into_iter().map(texel).collect()
    }
}

/// Weighs every value of a padded square with its neighbours in both
/// directions. The outermost ones stay as they are.
fn blur<const N: usize, const W: usize>(of: &[[f32; N]], weights: [f32; W]) -> Vec<[f32; N]> {
    let mut out = of.to_vec();
    for step in [1, PADDED] {
        let from = out.clone();
        let edge = W / 2 * step;
        for at in edge..from.len() - edge {
            let near = weights.iter().zip(from[at - edge..].iter().step_by(step));
            out[at] = near.fold([0.; N], |sum, (w, v)| {
                std::array::from_fn(|k| sum[k] + w * v[k])
            });
        }
    }
    out
}

/// A ski either presses a cell or misses it, so a trench that crosses the grid
/// at an angle has walls like a saw, and the saw is what shows from afar. Snow
/// that soft slumps. Average along the trench, never across it, so that its
/// walls get smooth and stay steep. Shallow marks stay as they are.
fn soften(raw: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let inner = || {
        (REACH..REACH + TILE_CELLS)
            .flat_map(|z| (REACH..REACH + TILE_CELLS).map(move |x| z * PADDED + x))
    };
    if raw.iter().all(|c| c[0].max(c[1]) < 0.006) {
        return inner().map(|at| raw[at]).collect();
    }
    let mean = blur(raw, [0.25, 0.5, 0.25]);
    // Where the snow falls away most, whichever way, over five cells.
    let height = |at: usize| mean[at][1] - mean[at][0];
    let mut fall = vec![[0.; 3]; raw.len()];
    for at in PADDED..raw.len() - PADDED {
        let x = height(at + 1) - height(at - 1);
        let z = height(at + PADDED) - height(at - PADDED);
        fall[at] = [x * x, x * z, z * z];
    }
    // Thrown snow comes down in clods, a row of them beside every turn.
    let loose: Vec<_> = raw.iter().map(|c| [c[1]]).collect();
    let loose = blur(&loose, [1., 6., 15., 20., 15., 6., 1.].map(|w| w / 64.));
    let fall = blur(&fall, [1., 4., 6., 4., 1.].map(|w| w / 16.));
    let mix =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    inner()
        .map(|at| {
            let soft = ((mean[at][0].max(mean[at][1]) - 0.006) / 0.014).clamp(0., 1.);
            if soft == 0. {
                return raw[at];
            }
            let [xx, xz, zz] = fall[at];
            let turn = (2. * xz).atan2(xx - zz) * 0.5;
            // One where the ground falls to two sides only, zero in a crater.
            let trench = (xx - zz).hypot(2. * xz) / (xx + zz).max(1e-12);
            let step = 1.5 * trench * trench;
            let along = [-turn.sin() * step, turn.cos() * step];
            let mut sum = [0.; 2];
            for i in -4..=4_i32 {
                let weight = (5 - i.abs()) as f32 / 25.;
                let [x, z] = along.map(|v| v * i as f32 + REACH as f32);
                let (left, up) = (x.floor(), z.floor());
                let corner = at - REACH * (PADDED + 1) + up as usize * PADDED + left as usize;
                let row = |i: usize| mix(mean[i], mean[i + 1], x - left);
                let v = mix(row(corner), row(corner + PADDED), z - up);
                sum = std::array::from_fn(|k| sum[k] + weight * v[k]);
            }
            let dug = (mean[at][0] / 0.02).min(1.);
            sum[1] = loose[at][0] + (sum[1] - loose[at][0]) * dug;
            mix(raw[at], sum, soft)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trench 30 cm wide and 20 cm deep at an angle to the grid.
    fn trench(angle: f32) -> Vec<[f32; 2]> {
        let (sin, cos) = angle.sin_cos();
        (0..PADDED * PADDED)
            .map(|i| {
                let [x, z] = [i % PADDED, i / PADDED].map(|v| v as f32 - PADDED as f32 / 2. + 0.5);
                let across = x * cos - z * sin;
                [f32::from(across.abs() < 3.) * 0.2, 0.]
            })
            .collect()
    }

    #[test]
    fn a_trench_has_straight_walls_at_any_angle_to_the_grid() {
        for degrees in [4_f32, 8., 14., 27., 45., 70.] {
            let angle = degrees.to_radians();
            let (sin, cos) = angle.sin_cos();
            let cells = soften(&trench(angle));
            // The depth along lines inside, on the wall and outside.
            for (across, depth) in [(0., 0.2), (3., 0.1), (5.5, 0.)] {
                let along = |t: f32| {
                    let [x, z] = [across * cos + t * sin, -across * sin + t * cos]
                        .map(|v| v + TILE_CELLS as f32 / 2. - 0.5);
                    let at = |x: f32, z: f32| cells[z as usize * TILE_CELLS + x as usize][0];
                    let (u, v) = (x.fract(), z.fract());
                    (at(x, z) * (1. - u) + at(x + 1., z) * u) * (1. - v)
                        + (at(x, z + 1.) * (1. - u) + at(x + 1., z + 1.) * u) * v
                };
                for t in -20..=20 {
                    let off = (along(t as f32) - depth).abs();
                    assert!(off < 0.02, "{degrees} deg, {across} cells: {off} at {t}");
                }
            }
        }
    }
}
