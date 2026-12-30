//! What skiers dug and piled up, for drawing at any distance. A map of 5 cm
//! cells follows the viewer, a map of 20 cm cells reaches four times as far,
//! and an archive of 80 cm cells reaches past the last ring. Each coarser map
//! holds the average of the finer one, so a trail gets fainter with distance and
//! never wider or darker.
mod powder;
use crate::{
    bands::{Bands, ice},
    render::texture,
    shell::now,
};
use firn_sim::{
    math::smoothstep,
    snow::{CELL, Cell, SnowTiles, TILE_CELLS, TileKey},
    terrain::Terrain,
};
use glam::{DVec2, IVec2, Vec4};
pub(crate) use powder::{PrintTimes, Storm};
use std::collections::{HashMap, HashSet};
use wgpu::*;

/// Edge of a snow tile, m.
const TILE: f64 = CELL * TILE_CELLS as f64;
/// Texels along both maps.
const N: usize = 3072;
/// Cells of 20 cm and of 80 cm along a tile.
const MID: usize = 16;
const COARSE: usize = 4;
/// The archive, 4.1 km on a side. One page ends in one texel of its last
/// mip, so no average can straddle pages as the viewer moves.
const ARCHIVE: usize = 5120;
const MIPS: u32 = 8;
const PAGE: usize = 1 << (MIPS - 1);
const PAGE_TILES: i32 = (PAGE / COARSE) as i32;
const PAGE_METRES: f64 = TILE * PAGE_TILES as f64;
/// Frames between two updates of the archive, which only shows far away.
const PAUSE: u32 = 30;
/// Seconds to restore old tracks. Always finish a tile we have started.
const RESTORE: f64 = 0.0015;
/// The 5 cm map has 76.8 m on each side of its centre. Allow half a tile
/// for snapping its storage to the grid and a metre for the filter taps.
const REACH_FINE: f32 = 74.;
const FADE: f32 = 9.;

/// The part of the 5 cm map that is shown is a square. After a cut it grows from the skis,
/// where one looks, as fast as the old tracks come back. In the end it is all that the map
/// can show, which is around the viewer. So its middle moves as its edge does.
struct Shown {
    skis: DVec2,
    viewer: DVec2,
}

impl Shown {
    /// How far it has grown, 0 to 1, when its edge gets to a tile.
    fn reaches(&self, tile: IVec2) -> f32 {
        let to = (tile.as_dvec2() + 0.5) * TILE - self.skis;
        let moves = self.viewer - self.skis;
        // Half the tile, and room for the filter taps.
        let near = 0.5 * TILE + 1.;
        let side = |s: f64| (s * to - near) / (f64::from(REACH_FINE) + s * moves);
        side(1.).max_element().max(side(-1.).max_element()) as f32
    }

    /// What was `part` of it can be all that is `ready` in the next picture. But it opens
    /// up in a few steps, the larger the farther off they are, so that nothing pops.
    fn grown(part: f32, ready: f32) -> f32 {
        ready.min((1.6 * part).max(FADE / REACH_FINE)).clamp(0., 1.)
    }

    /// Its middle, and where from there it begins to fade and is gone.
    fn area(&self, part: f32) -> (DVec2, [f32; 2]) {
        let end = part * REACH_FINE;
        let middle = self.skis.lerp(self.viewer, part.into());
        (middle, [end - (0.5 * end).clamp(0.5, FADE), end])
    }
}

fn restore<T>(queue: &mut Vec<T>, until: f64, mut write: impl FnMut(T)) {
    while let Some(tile) = queue.pop() {
        write(tile);
        if now() >= until {
            break;
        }
    }
}

/// Tiles to remember as they were drawn, before starting over.
const SEEN: usize = 64;
/// A tile and those around it.
const SIDES: [IVec2; 9] = {
    let mut out = [IVec2::ZERO; 9];
    let mut i = 0;
    while i < 9 {
        out[i] = IVec2::new(i as i32 % 3 - 1, i as i32 / 3 - 1);
        i += 1;
    }
    out
};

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
/// On ice there is only the scratch of `imprint` in grooves.wgsl to match.
fn stain(c: &Cell, ice: f32) -> f32 {
    let packed = f64::from(c.packed);
    let deep = smoothstep(0.012, 0.052, packed);
    let broken = smoothstep(0.045, 0.14, packed + 1.4 * f64::from(c.loose));
    let track = (packed * 80.).min(1.) * (1. - 0.5 * deep);
    let bare = 1. - 0.55 * f64::from(ice) * (1. - deep);
    ((track * 0.96 + packed * 4.).min(1.) * (1. - 0.58 * broken) * bare) as f32
}

/// Averages of one tile.
struct Averages {
    mid: Box<[Texel]>,
    coarse: [u8; COARSE * COARSE],
    /// The cells with a track on them.
    extent: Area,
}

/// The first and the last column and row of some cells of a tile.
type Area = [IVec2; 2];
const ALL: Area = [IVec2::ZERO, IVec2::splat(TILE_CELLS as i32 - 1)];

/// The smallest area with every cell in it that `is` holds for.
fn area(mut is: impl FnMut(usize) -> bool) -> Option<Area> {
    let cell = |i: usize| IVec2::new((i % TILE_CELLS) as i32, (i / TILE_CELLS) as i32);
    (0..TILE_CELLS * TILE_CELLS)
        .filter(|i| is(*i))
        .map(|i| [cell(i); 2])
        .reduce(both)
}

/// Compare a dirty tile in place. Its hash lookup belongs outside the
/// loop over 4,096 cells. Mass changes alone need no texture update.
fn changes(previous: &mut [[f32; 2]], cells: &[Cell]) -> Option<Area> {
    area(|i| {
        let now = [cells[i].packed, cells[i].loose];
        std::mem::replace(&mut previous[i], now) != now
    })
}

fn both(a: Area, b: Area) -> Area {
    [a[0].min(b[0]), a[1].max(b[1])]
}

/// The cells of the tile `side` of this one whose smoothed height depends on
/// `area` of this one.
fn reached([first, last]: Area, side: IVec2) -> Option<Area> {
    let (off, reach) = (side * TILE_CELLS as i32, REACH as i32 + 1);
    let first = (first - off - reach).max(ALL[0]);
    let last = (last - off + reach).min(ALL[1]);
    first.cmple(last).all().then_some([first, last])
}

impl Averages {
    fn of(cells: &[Cell], ice: f32) -> Self {
        const STEP: usize = TILE_CELLS / MID;
        let mut sum = [[0.; 2]; MID * MID];
        for (z, row) in cells.as_chunks::<TILE_CELLS>().0.iter().enumerate() {
            for (x, c) in row.iter().enumerate() {
                if c.packed == 0. && c.loose == 0. {
                    continue;
                }
                let s = &mut sum[z / STEP * MID + x / STEP];
                s[0] += c.height_change();
                s[1] += stain(c, ice);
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
            extent: area(|i| cells[i].packed + cells[i].loose > 0.).unwrap_or(ALL),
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

    /// Writes an area of a tile.
    fn patch(&mut self, q: &Queue, key: IVec2, [first, last]: Area, data: &[Texel]) {
        let slot = self.slot(key);
        self.full[slot] = true;
        let at = key.rem_euclid(IVec2::splat(self.tiles())) * self.cells as i32;
        let size = (last - first + 1).as_uvec2().to_array();
        let data = bytemuck::cast_slice(data);
        put(q, &self.texture, 0, at + first, size, 4, data);
    }

    /// Writes a whole tile, or wipes it.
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
}

fn put(q: &Queue, t: &Texture, mip: u32, at: IVec2, size: [u32; 2], bytes: u32, data: &[u8]) {
    #[cfg(not(target_arch = "wasm32"))]
    crate::logbook::note_snow_tile();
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
    powder: powder::Powder,
}

/// Smoothed contact relief, including the one-cell halo used during collapse.
struct Bank {
    area: Area,
    shape: Vec<[f32; 2]>,
}

pub struct Trails {
    near: Window,
    /// Tiles with tracks that `near` still lacks.
    coming: Vec<IVec2>,
    pub budgeted: bool,
    /// How much of `near` is [`Shown`], and where that begins to fade and is gone.
    part: f32,
    pub fine: [f32; 2],
    /// Tiles touched lately, as they were last drawn: packed and loose snow.
    seen: HashMap<IVec2, Vec<[f32; 2]>>,
    mid: Window,
    archive: Texture,
    pages: Pages,
    /// Tiles the archive still lacks, and 60 Hz frame units since it was last
    /// brought up to date.
    waiting: Vec<IVec2>,
    waited: f32,
    pub step_frames: f32,
    under: Underfoot,
    banks: HashMap<IVec2, Bank>,
    live: Session,
    replay: Session,
    replaying: bool,
}

impl Trails {
    pub fn new(d: &Device) -> Self {
        Self {
            near: Window::new(d, "5 cm relief", TILE_CELLS),
            coming: Vec::new(),
            budgeted: false,
            part: 1.,
            fine: [REACH_FINE - FADE, REACH_FINE],
            seen: HashMap::new(),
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
            pages: Pages::new(),
            waiting: Vec::new(),
            waited: 0.0,
            step_frames: 1.0,
            under: Underfoot::default(),
            banks: HashMap::new(),
            live: Session::default(),
            replay: Session::default(),
            replaying: false,
        }
    }

    /// Walk the releases still aloft, not the whole run. A seek can
    /// cross an arbitrary number of landings in either direction.
    pub fn fallen(&mut self, events: &[crate::branches::Release], time: f64, moved: bool) {
        let layer = &mut self.under;
        if moved || time < layer.time || events.len() < layer.count {
            layer
                .dirty
                .extend(layer.heaps.drain().map(|(key, _)| (key, ALL)));
            layer.time = 0.;
        }
        for e in events.iter().rev() {
            if e.time < layer.time - 4. {
                break;
            }
            let t = e.time + e.flight;
            if layer.time < t && t <= time {
                layer.land(e);
            }
        }
        layer.time = time;
        layer.count = events.len();
    }

    pub fn views(&self) -> [TextureView; 3] {
        [&self.near.texture, &self.mid.texture, &self.archive]
            .map(|t| t.create_view(&Default::default()))
    }

    pub fn bands(&mut self) -> &mut Bands {
        &mut self.session().bands
    }

    pub fn evolve(
        &mut self,
        tiles: &SnowTiles,
        marks: &[firn_sim::snow::SkiMark],
        time: f64,
        setup: Option<firn_sim::sim::Setup>,
        layers: [bool; 2],
        times: PrintTimes,
    ) {
        let mut times = times;
        if !self.replaying {
            // Pole drags are app marks appended after the simulation queue.
            times.tick(marks.len(), time);
        }
        let session = self.session();
        session.powder.advance(
            marks,
            time as f32,
            tiles.weather() as f32,
            setup.unwrap_or_default(),
            layers,
            times,
        );
        session.bands.storm = session.powder.storm;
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
            self.near.lo = None;
            self.banks.clear();
            self.coming.clear();
            self.seen.clear();
            self.mid.lo = None;
            self.waiting.clear();
            self.refresh(q, None);
        }
        other || forget
    }

    fn refresh(&mut self, q: &Queue, viewer: Option<DVec2>) {
        let session = if self.replaying {
            &self.replay
        } else {
            &self.live
        };
        self.pages
            .refresh(viewer, &session.averages, |level, at, n, data| {
                put(q, &self.archive, level, at, [n; 2], 1, data);
            });
    }

    /// Brings the maps up to date. `skis` is where they matter most. Returns the middles
    /// of what is shown of the fine map and of the window of the coarse one.
    pub fn update(
        &mut self,
        q: &Queue,
        hill: &dyn Terrain,
        tiles: &mut SnowTiles,
        viewer: DVec2,
        skis: DVec2,
    ) -> Vec4 {
        self.refresh(q, Some(viewer));
        let new = self.near.scroll(viewer);
        let mut mid = self.mid.scroll(viewer);
        // Borrow open tiles. Only archived tracks need unpacking.
        let mut unpacked = Vec::new();
        let mut near: HashMap<IVec2, Area> = HashMap::new();
        for dirty in tiles.drain_dirty() {
            let cells = if let Some(tile) = tiles.tile(dirty) {
                Some(tile.cells.as_slice())
            } else {
                unpacked.resize(TILE_CELLS * TILE_CELLS, Cell::default());
                tiles
                    .copy(dirty, &mut unpacked)
                    .then_some(unpacked.as_slice())
            };
            let key = IVec2::new(dirty.x, dirty.z);
            let changed = if let Some(cells) = cells {
                let previous = self.seen.entry(key).or_default();
                let changed = if previous.is_empty() {
                    previous.extend(cells.iter().map(|c| [c.packed, c.loose]));
                    None
                } else if let Some(bounds) = changes(previous, cells) {
                    Some(bounds)
                } else {
                    continue;
                };
                let at = (key.as_dvec2() + 0.5) * TILE;
                let averages = Averages::of(cells, ice(hill.appearance(at.x, at.y).hardness));
                let extent = averages.extent;
                let old = self.session().averages.insert(key, averages);
                changed.unwrap_or_else(|| old.map_or(extent, |a| both(a.extent, extent)))
            } else {
                self.session().averages.remove(&key);
                self.seen.remove(&key);
                ALL
            };
            self.waiting.push(key);
            if self.mid.has(key) && !mid.contains(&key) {
                mid.push(key);
            }
            for side in SIDES {
                let to = key + side;
                if let Some(part) = reached(changed, side).filter(|_| self.near.has(to)) {
                    near.entry(to)
                        .and_modify(|a| *a = both(*a, part))
                        .or_insert(part);
                }
            }
        }
        if self.seen.len() > SEEN {
            self.seen.clear();
        }
        let session = if self.replaying {
            &mut self.replay
        } else {
            &mut self.live
        };
        for (key, area) in self.under.dirty.drain(..) {
            if self.near.has(key) {
                near.entry(key)
                    .and_modify(|a| *a = both(*a, area))
                    .or_insert(area);
            }
        }
        // Once the skis have passed a bank, only its collapse advances.
        // Retain the expensive filtered input just until it comes to rest.
        // Changes to the bank or any of its halo invalidate it together.
        self.banks
            .retain(|k, _| !near.contains_key(k) && self.near.has(*k) && session.powder.moving(*k));
        let moving = std::mem::take(&mut session.powder.dirty);
        for (key, part) in moving {
            if self.near.has(key) {
                near.entry(key)
                    .and_modify(|a| *a = both(*a, part))
                    .or_insert(part);
            }
        }
        for key in near.keys().chain(self.coming.iter()).chain(new.iter()) {
            session.powder.slope(hill, *key);
        }
        // Wipe what the map held of other ground at once. The tracks there come
        // in from the skis outward, a few in each frame.
        for key in new {
            self.near.write(q, key, None);
            let tracked = SIDES.iter().any(|side| {
                let near = session.averages.get(&(key - side));
                near.is_some_and(|a| reached(a.extent, *side).is_some())
            });
            if tracked || self.under.heaps.contains_key(&key) {
                self.coming.push(key);
            }
        }
        // A fresh cut has priority, but a patch alone cannot fill a missing tile.
        self.coming.retain(|k| {
            if let Some(area) = near.get_mut(k) {
                *area = ALL;
                return false;
            }
            self.near.has(*k)
        });
        // Fade about the moving eye. The map origin jumps by 3.2 m at a
        // tile boundary, enough to switch half the blend in one frame.
        let shown = Shown { skis, viewer };
        // The next one is the last.
        self.coming
            .sort_by_cached_key(|k| std::cmp::Reverse((shown.reaches(*k) * 1e6) as i64));
        let mut open = Open {
            under: Some(&self.under),
            powder: Some(&session.powder),
            ..Default::default()
        };
        for (key, area) in near {
            let data = if session.powder.moving(key) && self.banks.len() < SEEN {
                let bank = self.banks.entry(key).or_insert_with(|| Bank {
                    area,
                    shape: open.smoothed(tiles, key, area, true),
                });
                if bank.area != area {
                    bank.area = area;
                    bank.shape = open.smoothed(tiles, key, area, true);
                }
                let shape = session
                    .powder
                    .surface(key, area, &bank.shape, tiles.weather() as f32);
                open.paint(key, area, shape)
            } else {
                open.read(tiles, key, area)
            };
            self.near.patch(q, key, area, &data);
        }
        for key in mid {
            let data = session.averages.get(&key).map(|a| &*a.mid);
            self.mid.write(q, key, data);
        }
        // The clock starts here. After a cut the wiping alone would have used it up.
        let until = if self.budgeted {
            now() + RESTORE
        } else {
            f64::INFINITY
        };
        restore(&mut self.coming, until, |key| {
            let data = open.read(tiles, key, ALL);
            self.near.patch(q, key, ALL, &data);
        });
        let ready = self.coming.last().map_or(1., |k| shown.reaches(*k));
        self.part = Shown::grown(self.part, ready);
        let (middle, fine) = shown.area(self.part);
        self.fine = fine;
        self.waited += self.step_frames;
        if self.waited >= PAUSE as f32 {
            self.file(q, until);
            if self.waiting.is_empty() {
                self.waited = 0.0;
            }
        }
        let (a, b) = (middle.as_vec2(), viewer.as_vec2());
        Vec4::new(a.x, a.y, b.x, b.y)
    }

    /// Writes the tiles that wait into every mip of the archive.
    fn file(&mut self, q: &Queue, until: f64) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.sort_unstable_by_key(|k| (k.y, k.x));
        waiting.dedup();
        restore(&mut waiting, until, |key| {
            let tile = self.session().averages.get(&key);
            let coarse = tile.map_or([0; COARSE * COARSE], |a| a.coarse);
            // A pending edit may have scrolled out, even by a whole period.
            if self.pages.write(key, &coarse) {
                self.pages
                    .upload(filed(key), COARSE, &mut |level, at, n, data| {
                        put(q, &self.archive, level, at, [n; 2], 1, data);
                    });
            }
        });
        self.waiting = waiting;
    }
}

fn tile(key: IVec2) -> TileKey {
    TileKey { x: key.x, z: key.y }
}

/// First texel of a tile. Only use after testing the world page.
fn filed(key: IVec2) -> IVec2 {
    key.rem_euclid(IVec2::splat((ARCHIVE / COARSE) as i32)) * COARSE as i32
}

/// World pages in the 40 by 40 window and a CPU copy of its mips, finest first.
struct Pages {
    centre: IVec2,
    occupied: HashSet<IVec2>,
    memory: Vec<u8>,
}

fn covers(centre: IVec2, page: IVec2) -> bool {
    let half = (ARCHIVE / PAGE / 2) as i32;
    let d = page - centre;
    d.min_element() >= -half && d.max_element() < half
}

impl Pages {
    fn new() -> Self {
        Self {
            centre: IVec2::ZERO,
            occupied: HashSet::new(),
            memory: vec![0; mip(MIPS).0],
        }
    }

    fn write(&mut self, key: IVec2, data: &[u8; COARSE * COARSE]) -> bool {
        let page = key.div_euclid(IVec2::splat(PAGE_TILES));
        if !covers(self.centre, page) {
            return false;
        }
        let at = filed(key);
        // A clear can dirty a whole run after its pages were already wiped.
        let mut changed = false;
        for (i, row) in data.as_chunks::<COARSE>().0.iter().enumerate() {
            let start = (at.y as usize + i) * ARCHIVE + at.x as usize;
            let old = &mut self.memory[start..start + COARSE];
            if old != row {
                old.copy_from_slice(row);
                changed = true;
            }
        }
        if changed {
            self.occupied.insert(page);
        }
        changed
    }

    /// On a cut or a scroll, replace only pages that leave or enter. On a
    /// change of session (no viewer), replace everything that had tracks.
    fn refresh(
        &mut self,
        viewer: Option<DVec2>,
        tiles: &HashMap<IVec2, Averages>,
        mut send: impl FnMut(u32, IVec2, u32, &[u8]),
    ) {
        let before = if let Some(viewer) = viewer {
            let centre = (viewer / PAGE_METRES).round().as_ivec2();
            // Allow one page of slack to avoid bouncing at a boundary.
            if (centre - self.centre).abs().max_element() < 2 {
                return;
            }
            Some(std::mem::replace(&mut self.centre, centre))
        } else {
            None
        };
        let mut changed = HashSet::new();
        self.occupied.retain(|&page| {
            if before.is_some() && covers(self.centre, page) {
                return true;
            }
            let at = filed(page * PAGE_TILES);
            changed.insert(at);
            for i in 0..PAGE {
                let start = (at.y as usize + i) * ARCHIVE + at.x as usize;
                self.memory[start..start + PAGE].fill(0);
            }
            false
        });
        for (&key, tile) in tiles {
            let page = key.div_euclid(IVec2::splat(PAGE_TILES));
            if !before.is_some_and(|c| covers(c, page)) && self.write(key, &tile.coarse) {
                changed.insert(filed(page * PAGE_TILES));
            }
        }
        for at in changed {
            self.upload(at, PAGE, &mut send);
        }
    }

    /// A tile or a whole page, aligned in every mip. Once smaller than a
    /// texel, update that one texel from all four of its children.
    fn upload(&mut self, at: IVec2, width: usize, send: &mut impl FnMut(u32, IVec2, u32, &[u8])) {
        let mut patch = Vec::with_capacity(width * width);
        for level in 0..MIPS {
            let (to, side) = mip(level);
            let n = (width >> level).max(1);
            let (x, z) = (at.x as usize >> level, at.y as usize >> level);
            patch.clear();
            if level > 0 {
                let (from, wide) = mip(level - 1);
                for j in z..z + n {
                    for i in x..x + n {
                        let v = quarter(&self.memory, from + 2 * j * wide + 2 * i, wide);
                        self.memory[to + j * side + i] = v;
                    }
                }
            }
            for j in z..z + n {
                let start = to + j * side + x;
                patch.extend_from_slice(&self.memory[start..start + n]);
            }
            send(level, IVec2::new(x as i32, z as i32), n as u32, &patch);
        }
    }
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

/// An impact on the 5 cm snow tiles. Keep the relief apart from ski
/// support: even a large dump must not steer the skier on a return visit.
#[derive(Clone, Copy)]
struct Heap {
    center: glam::Vec2,
    radius: f32,
    depth: f32,
    side: glam::Vec2,
}

impl Heap {
    fn print(self, [first, last]: Area, cells: &mut [[f32; 2]]) {
        let r = self.radius;
        let lo = (self.center - 1.6 * r).floor().as_ivec2().max(first);
        let hi = (self.center + 1.6 * r).ceil().as_ivec2().min(last);
        let w = last.x - first.x + 1;
        for z in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let cell = &mut cells[((z - first.y) * w + x - first.x) as usize];
                let p = (IVec2::new(x, z).as_vec2() - self.center) / r;
                let bump = |v: glam::Vec2| (1. - v.length_squared()).max(0.).powi(2);
                // Broken core, a smaller pile beside it and the two
                // hollows punched by the outer lumps.
                let b = bump(p) + 0.47 * bump((p - self.side * 0.69) * 1.52);
                let holes =
                    bump((p + self.side * 0.94) * 2.52) + bump((p - self.side.perp()) * 2.86);
                cell[0] += self.depth * 0.45 * holes;
                cell[1] += self.depth * b;
            }
        }
    }
}

#[derive(Default)]
struct Underfoot {
    heaps: HashMap<IVec2, Vec<Heap>>,
    dirty: Vec<(IVec2, Area)>,
    time: f64,
    count: usize,
}

impl Underfoot {
    fn land(&mut self, r: &crate::branches::Release) {
        let center = DVec2::new(r.landing.x, r.landing.z) / CELL - 0.5;
        let radius = 0.215 * (r.mass as f32).cbrt();
        let depth = (r.mass as f32 * 0.88 / 160.) / (1.26 * radius * radius);
        let radius = radius / CELL as f32;
        let angle = (r.place.x * 17. + r.place.z * 31.) as f32;
        let side = glam::Vec2::from_angle(angle);
        let n = TILE_CELLS as i32;
        let bound = |sign: f64| (center + sign * 1.6 * f64::from(radius)).floor().as_ivec2();
        let (a, b) = (bound(-1.), bound(1.) + 1);
        for z in a.y.div_euclid(n)..=b.y.div_euclid(n) {
            for x in a.x.div_euclid(n)..=b.x.div_euclid(n) {
                let key = IVec2::new(x, z);
                let origin = key * n;
                self.heaps.entry(key).or_default().push(Heap {
                    center: (center - origin.as_dvec2()).as_vec2(),
                    radius,
                    depth,
                    side,
                });
                self.dirty
                    .push((key, [(a - origin).max(ALL[0]), (b - origin).min(ALL[1])]));
            }
        }
    }
}

/// Shelved tiles unpacked so far, so that neighbours do not unpack them again.
#[derive(Default)]
struct Open<'a> {
    under: Option<&'a Underfoot>,
    powder: Option<&'a powder::Powder>,
    tiles: HashMap<IVec2, Option<Vec<Cell>>>,
}

impl Open<'_> {
    /// Some cells of a tile, height change and loose snow, as snow that soft
    /// lies. See [`soften`].
    fn read(&mut self, tiles: &SnowTiles, key: IVec2, area: Area) -> Vec<Texel> {
        let powder = self.powder.filter(|p| p.has(key));
        let mut shape = self.smoothed(tiles, key, area, powder.is_some());
        if let Some(powder) = powder {
            shape = powder.surface(key, area, &shape, tiles.weather() as f32);
        }
        self.paint(key, area, shape)
    }

    fn smoothed(
        &mut self,
        tiles: &SnowTiles,
        key: IVec2,
        [first, last]: Area,
        halo: bool,
    ) -> Vec<[f32; 2]> {
        let n = TILE_CELLS as i32;
        let reach = REACH as i32 + i32::from(halo);
        let lo = key * n + first - reach;
        let hi = key * n + last + reach + 1;
        let wide = (hi.x - lo.x) as usize;
        let mut raw = vec![[0.; 2]; wide * (hi.y - lo.y) as usize];
        let mut slide = None;
        let ends = [lo, hi - 1].map(|v| v.div_euclid(IVec2::splat(n)));
        for (z, x) in
            (ends[0].y..=ends[1].y).flat_map(|z| (ends[0].x..=ends[1].x).map(move |x| (z, x)))
        {
            let from = IVec2::new(x, z);
            let cells = if let Some(open) = tiles.tile(tile(from)) {
                &open.cells[..]
            } else {
                let shelved = self.tiles.entry(from).or_insert_with(|| {
                    let mut cells = vec![Cell::default(); TILE_CELLS * TILE_CELLS];
                    tiles.copy(tile(from), &mut cells).then_some(cells)
                });
                let Some(cells) = shelved else { continue };
                cells
            };
            // The part of that tile inside the padded area.
            let corner = from * n;
            let (a, b) = (corner.max(lo), (corner + n).min(hi));
            for z in a.y..b.y {
                let at = ((z - corner.y) * n + a.x - corner.x) as usize;
                let to = (z - lo.y) as usize * wide + (a.x - lo.x) as usize;
                let len = (b.x - a.x) as usize;
                for (i, c) in cells[at..at + len].iter().enumerate() {
                    raw[to + i] = [c.packed, c.loose];
                    if c.churned && c.packed > 0.035 {
                        let depths = slide.get_or_insert_with(|| vec![[0.]; raw.len()]);
                        depths[to + i] = [c.packed];
                    }
                }
            }
        }
        let mut shape = soften(&raw, wide);
        if let Some(depths) = slide {
            slump(depths, wide, &mut shape);
        }
        shape
    }

    fn paint(&self, key: IVec2, [first, last]: Area, mut shape: Vec<[f32; 2]>) -> Vec<Texel> {
        let texel = |[packed, loose]: [f32; 2]| [half(loose - packed), half(loose)];
        if let Some(heaps) = self.under.and_then(|u| u.heaps.get(&key)) {
            for heap in heaps {
                heap.print([first, last], &mut shape);
            }
        }
        shape.into_iter().map(texel).collect()
    }
}

/// A sliding body crushes the narrow ridges between its contact points.
/// Spread the deepest prints into a rounded trough, with a shorter reach for
/// a shallow scrape. The two passes subtract the squared distance in cells,
/// so an oblique slide gets the same width. Leave the simulation's load
/// history and loose snow alone. Total support is REACH (5 + 3 cells).
fn slump(mut depth: Vec<[f32; 1]>, wide: usize, shape: &mut [[f32; 2]]) {
    for d in &mut depth {
        d[0] = (0.9 * d[0] - 0.018).max(0.).sqrt();
    }
    for step in [1, wide] {
        let from = depth.clone();
        let edge = 5 * step;
        for i in edge..from.len() - edge {
            for r in 1..=5 {
                let side = from[i - r * step][0].max(from[i + r * step][0]);
                depth[i][0] = depth[i][0].max(side - 0.020 * (r * r) as f32);
            }
        }
    }
    for d in &mut depth {
        d[0] *= d[0];
    }
    let rounded = blur(
        &depth,
        wide,
        [1., 6., 15., 20., 15., 6., 1.].map(|w| w / 64.),
    );
    for (z, row) in shape.chunks_exact_mut(wide - 2 * REACH).enumerate() {
        let base = (z + REACH) * wide + REACH;
        for (x, value) in row.iter_mut().enumerate() {
            value[0] = value[0].max(rounded[base + x][0]);
        }
    }
}

/// Weighs every value with its neighbours in both directions, in rows of
/// `wide`. The outermost ones stay as they are.
fn blur<const N: usize, const W: usize>(
    of: &[[f32; N]],
    wide: usize,
    weights: [f32; W],
) -> Vec<[f32; N]> {
    let mut out = of.to_vec();
    for step in [1, wide] {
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
/// that soft slumps. Average along normal tracks to keep the skis distinct.
/// Wide, deep skids also shed their steep shoulders.
///
/// Takes rows of `wide` cells and leaves out [`REACH`] of them on every side.
fn soften(raw: &[[f32; 2]], wide: usize) -> Vec<[f32; 2]> {
    let inner = || {
        (REACH..raw.len() / wide - REACH)
            .flat_map(|z| (REACH..wide - REACH).map(move |x| z * wide + x))
    };
    if raw.iter().all(|c| c[0].max(c[1]) < 0.006) {
        return inner().map(|at| raw[at]).collect();
    }
    let mean = blur(raw, wide, [1., 4., 6., 4., 1.].map(|w| w / 16.));
    // A sideways skid can compress forty centimetres of powder right up
    // to the edge. Round the banks across the cut as well as along it.
    // Measure the extent on the mean so a pair of thin ski tracks stays
    // separate. Carry the footprint past the lip to avoid a second step.
    let banks = raw.iter().any(|c| c[0] > 0.21).then(|| {
        let cover: Vec<_> = mean
            .iter()
            .map(|c| [c[0], c[1], ((c[0] - 0.21) / 0.10).clamp(0., 1.)])
            .collect();
        blur(
            &cover,
            wide,
            [1., 3., 7., 12., 16., 19., 20., 19., 16., 12., 7., 3., 1.].map(|w| w / 136.),
        )
    });
    // Thrown snow comes down in clods, a row of them beside every turn.
    let calm = blur(raw, wide, [1., 6., 15., 20., 15., 6., 1.].map(|w| w / 64.));
    // Where the snow falls away most, whichever way, over five cells.
    let height = |at: usize| mean[at][1] - mean[at][0];
    let mut fall = vec![[0.; 3]; raw.len()];
    for at in wide..raw.len() - wide {
        let x = height(at + 1) - height(at - 1);
        let z = height(at + wide) - height(at - wide);
        fall[at] = [x * x, x * z, z * z];
    }
    let fall = blur(&fall, wide, [1., 4., 6., 4., 1.].map(|w| w / 16.));
    let mix =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    inner()
        .map(|at| {
            let roll = |cell: [f32; 2]| {
                if let Some(banks) = &banks {
                    let [depth, loose, cover] = banks[at];
                    mix(cell, [depth, loose], 1. - (1. - cover).powi(8))
                } else {
                    cell
                }
            };
            let soft = ((calm[at][0].max(calm[at][1]) - 0.006) / 0.014).clamp(0., 1.);
            if soft == 0. {
                return roll(raw[at]);
            }
            let [xx, xz, zz] = fall[at];
            let turned = ((xx - zz) * (xx - zz) + 4. * xz * xz).sqrt();
            // One where the ground falls to two sides only, zero in a crater.
            let trench = turned / (xx + zz).max(1e-12);
            let step = trench * trench;
            // Half the angle of (xx - zz, 2 xz), and a quarter turn more.
            let double = (xx - zz) / turned.max(1e-12);
            let [cos, sin] = [1. + double, 1. - double].map(|v| (v * 0.5).max(0.).sqrt());
            let along = [-sin.copysign(xz) * step, cos * step];
            let mut sum = [0.; 2];
            for i in -6..=6_i32 {
                let weight = (7 - i.abs()) as f32 / 49.;
                let [x, z] = along.map(|v| v * i as f32 + REACH as f32);
                let (left, up) = (x.floor(), z.floor());
                let corner = at - REACH * (wide + 1) + up as usize * wide + left as usize;
                let row = |i: usize| mix(mean[i], mean[i + 1], x - left);
                let v = mix(row(corner), row(corner + wide), z - up);
                sum = std::array::from_fn(|k| sum[k] + weight * v[k]);
            }
            let dug = (mean[at][0] / 0.02).min(1.);
            sum[1] = calm[at][1] + (sum[1] - calm[at][1]) * dug;
            roll(mix(raw[at], sum, soft))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_has_room_for_the_outer_ring_and_last_mip_taps() {
        // 60 cells, up to two more for snapping, then clip::middle's offset.
        let ring = 62. * CELL * 512. + 2.8 + 6.;
        let side = ARCHIVE as f64 * TILE / COARSE as f64;
        let reach = 1800.;
        assert!(ring < reach && reach + 2. * PAGE_METRES < side / 2.);
        let shader = include_str!("snow.wgsl");
        assert!(shader.contains(&format!("const ARCHIVE={side:.0}.")));
        assert!(shader.contains(&format!("const ARCHIVE_REACH={reach:.0}.")));
        assert!(covers(IVec2::ZERO, IVec2::splat(-20)));
        assert!(!covers(IVec2::ZERO, IVec2::splat(20)));
    }

    #[test]
    fn distant_tracks_follow_the_world_page_through_cuts_and_rewinds() {
        let mut pages = Pages::new();
        let a = IVec2::splat(20);
        let b = IVec2::splat(1300);
        assert_eq!(filed(a), filed(b));
        let mut tiles = HashMap::new();
        // A 4 by 4 patch of tiles survives even the last average.
        for (key, value) in [(a, 64), (b, 192)] {
            for i in 0..16 {
                tiles.insert(
                    key + IVec2::new(i % 4, i / 4),
                    Averages {
                        mid: Box::default(),
                        coarse: [value; COARSE * COARSE],
                        extent: ALL,
                    },
                );
            }
        }
        let read = |pages: &mut Pages, viewer, tiles: &HashMap<_, _>| {
            let mut mips = vec![];
            pages.refresh(viewer, tiles, |level, at, n, data| {
                assert_eq!(at, IVec2::ZERO);
                let i = filed(a).x as usize >> level;
                mips.push(data[i * n as usize + i]);
            });
            mips
        };
        let near = [64, 64, 64, 64, 64, 16, 4, 1];
        let far = [192, 192, 192, 192, 192, 48, 12, 3];
        assert_eq!(read(&mut pages, None, &tiles), near);
        // Negative tiles just beyond the window must round down a page.
        assert!(!pages.write(IVec2::splat(-641), &[255; COARSE * COARSE]));
        assert!(read(&mut pages, Some(DVec2::splat(210.)), &tiles).is_empty());
        assert_eq!(read(&mut pages, Some(DVec2::splat(5376.)), &tiles), far);
        assert!(!pages.write(a, &[255; COARSE * COARSE]));
        // An empty corner sharing the same slot clears every mip.
        assert_eq!(
            read(&mut pages, Some(DVec2::new(5376., 0.)), &tiles),
            [0; 8]
        );
        assert_eq!(read(&mut pages, Some(DVec2::splat(-1.)), &tiles), near);
        assert_eq!(read(&mut pages, None, &HashMap::new()), [0; 8]);
        assert_eq!(read(&mut pages, None, &tiles), near);
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn looking_back_across_old_tracks() {
        let g = pollster::block_on(crate::render::Gpu::new(&Instance::default(), None));
        let mut trails = Trails::new(&g.device);
        let hill = firn_sim::test_hill::TestHill::default();
        let mut tiles = SnowTiles::new(200);
        for x in -5..5 {
            for z in -8..8 {
                tiles.edit((x as f64 + 0.5) * TILE, (z as f64 + 0.5) * TILE, |c| {
                    c.packed = 0.2
                });
            }
        }
        trails.show(&g.queue, &mut tiles, false);
        let away = DVec2::new(170., 0.);
        trails.update(&g.queue, &hill, &mut tiles, away, away);
        trails.budgeted = true;
        trails.step_frames = 0.06;
        for _ in 0..5 {
            trails.update(&g.queue, &hill, &mut tiles, away, away);
            let mut times = Vec::new();
            loop {
                let start = std::time::Instant::now();
                trails.update(&g.queue, &hill, &mut tiles, DVec2::ZERO, DVec2::ZERO);
                times.push(start.elapsed().as_secs_f64() * 1e3);
                g.queue.submit([]);
                if trails.coming.is_empty() {
                    break;
                }
                assert!(times.len() < 161);
            }
            println!("burst ms {times:?}");
            assert!(times.len() > 1);
            assert_eq!(trails.near.full.iter().filter(|&&x| x).count(), 160);
        }
    }
    #[test]
    fn what_is_shown_after_a_cut_grows_from_the_skis_and_never_leaves_what_is_ready() {
        let skis = DVec2::new(41.3, -7.9);
        let shown = Shown {
            skis,
            viewer: skis + DVec2::new(-6.2, 3.4),
        };
        let edge = |part: f32| {
            let (middle, [fade, end]) = shown.area(part);
            assert!(fade < end && end - fade <= FADE);
            [middle - f64::from(end), middle + f64::from(end)]
        };
        assert_eq!(shown.area(1.), (shown.viewer, [65., 74.]));
        // Even at the farthest the eye can be from the rounded tile
        // centre, the filter still reads inside the 5 cm map.
        let limit = 0.5 * (N as f64 * CELL - TILE);
        assert!(f64::from(shown.area(1.).1[1]) + 1. <= limit);
        // It touches no tile before its time.
        let tile = |i: i32| IVec2::new(i % 47 - 10, i / 47 - 25);
        for (k, part) in (0..47 * 47).map(|i| (tile(i), shown.reaches(tile(i)))) {
            let [lo, hi] = edge(part.clamp(0., 1.));
            let [a, b] = [k, k + 1].map(|k| k.as_dvec2() * TILE);
            let apart = (a - hi).max(lo - b).max_element();
            assert!(part < 0. || apart > 0.99, "{k} at {part}: {apart}");
        }
        // Nothing shows while the tile under the skis is missing.
        let under = (skis / TILE).floor().as_ivec2();
        assert!(shown.reaches(under) < 0. && shown.area(0.).1[1] == 0.);
        // From a cut on: at once what is ready, and all of it in a few pictures.
        let mut part = Shown::grown(1., 0.2);
        assert_eq!(part, 0.2);
        let mut pictures = 0;
        while part < 1. {
            let next = Shown::grown(part, 1.);
            let [[lo, hi], [new_lo, new_hi]] = [edge(part), edge(next)];
            assert!(new_lo.cmple(lo).all() && new_hi.cmpge(hi).all());
            (part, pictures) = (next, pictures + 1);
        }
        assert!(pictures <= 4);
    }

    #[test]
    fn an_expired_budget_finishes_one_tile_and_resumes_in_order() {
        let mut pending: Vec<_> = (0..160).rev().collect();
        let mut drawn = vec![];
        for n in 1..=3 {
            restore(&mut pending, now(), |k| drawn.push(k));
            assert_eq!(drawn.len(), n);
        }
        restore(&mut pending, f64::INFINITY, |k| drawn.push(k));
        assert_eq!(drawn, (0..160).collect::<Vec<_>>());
    }

    const PADDED: usize = TILE_CELLS + 2 * REACH;

    #[test]
    fn dirty_tiles_only_redraw_where_relief_changed() {
        let mut last = vec![[0.; 2]; TILE_CELLS * TILE_CELLS];
        let mut cells = vec![Cell::default(); last.len()];
        cells[1].mass = 2.;
        cells[3].packed = 0.04;
        cells[TILE_CELLS + 7].loose = 0.03;
        assert_eq!(
            changes(&mut last, &cells),
            Some([IVec2::new(3, 0), IVec2::new(7, 1)])
        );
        assert_eq!(changes(&mut last, &cells), None);
        cells[3].packed = 0.;
        assert_eq!(changes(&mut last, &cells), Some([IVec2::new(3, 0); 2]));
    }

    #[test]
    fn a_cut_on_ice_stays_faint_from_afar() {
        use firn_sim::test_hill::{Lane, TestHill};
        let hill = TestHill::default();
        let [snow, bare] = [Lane::Groomed, Lane::Ice]
            .map(|lane| ice(hill.appearance(lane.centre(), 100.).hardness));
        assert_eq!([snow, bare], [0., 1.]);
        for packed in [0.002, 0.005, 0.01] {
            let cell = Cell {
                packed,
                ..Default::default()
            };
            let share = stain(&cell, bare) / stain(&cell, snow);
            assert!((0.3..0.5).contains(&share), "{packed} m: {share}");
        }
    }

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
    #[ignore = "requires a WebGPU adapter"]
    fn a_replay_leaves_the_tracks_on_the_hill_alone() {
        let g = pollster::block_on(crate::render::Gpu::new(&Instance::default(), None));
        let mut trails = Trails::new(&g.device);
        let hill = firn_sim::test_hill::TestHill::default();
        let track = |tiles: &mut SnowTiles, x: f64| {
            for i in 0..400 {
                tiles.edit(x, f64::from(i) * CELL, |c| c.packed = 0.2);
            }
        };
        let (mut live, mut replay) = (SnowTiles::new(50), SnowTiles::new(50));
        let mut look = |tiles: &mut SnowTiles, replaying| {
            trails.show(&g.queue, tiles, replaying);
            for _ in 0..PAUSE {
                trails.update(&g.queue, &hill, tiles, DVec2::ZERO, DVec2::ZERO);
            }
            let dark = |x: f64| trails.pages.memory[(x / 0.8) as usize] > 0;
            [dark(10.), dark(30.)]
        };
        track(&mut live, 10.);
        assert_eq!(look(&mut live, false), [true, false]);
        track(&mut replay, 30.);
        assert_eq!(look(&mut replay, true), [false, true]);
        assert_eq!(look(&mut live, false), [true, false]);
        // Rewinding a replay takes its tracks away again.
        replay.clear();
        assert_eq!(look(&mut replay, true), [false, false]);
        assert_eq!(look(&mut live, false), [true, false]);
    }

    #[test]
    fn a_slide_crushes_the_ridge_between_limbs_but_carves_stay_separate() {
        // Two narrow prints 30 cm apart, spanning two tiles. A body should
        // leave one trough, a pair of skis should leave two grooves.
        let cut = |churned| {
            let mut tiles = SnowTiles::new(4);
            for z in 0..64 {
                for x in [61, 67] {
                    tiles.edit((x as f64 + 0.5) * CELL, (z as f64 + 0.5) * CELL, |c| {
                        c.packed = 0.28;
                        c.churned = churned;
                    });
                }
            }
            let mut open = Open::default();
            let whole = open.read(&tiles, IVec2::X, ALL);
            let mid = open.read(&tiles, IVec2::X, [IVec2::new(0, 31); 2])[0];
            assert_eq!(mid, whole[31 * TILE_CELLS]);
            assert_eq!(whole[31 * TILE_CELLS + 12], [0; 2]);
            assert_eq!(tiles.cell(64.5 * CELL, 31.5 * CELL).packed, 0.);
            mid[0]
        };
        assert_eq!(cut(false), 0);
        assert!(cut(true) >= half(-0.07));
    }

    #[test]
    fn part_of_a_tile_is_smoothed_as_the_whole_of_it() {
        let mut tiles = SnowTiles::new(50);
        for i in 0..3000 {
            let (a, r) = (f64::from(i) * 0.02, 0.5 + f64::from(i % 700) * 0.004);
            tiles.edit(a.cos() * r + 1.6, a.sin() * r + 1.6, |c| {
                c.packed = 0.1 + 0.0001 * i as f32;
                c.loose = 0.02 * (i % 3) as f32;
                c.churned = i % 4 == 0;
            });
        }
        let whole = Open::default().read(&tiles, IVec2::ZERO, ALL);
        assert!(whole.iter().any(|t| t[0] != 0));
        for [a, b] in [
            [[0, 0], [9, 63]],
            [[20, 31], [47, 40]],
            [[63, 63], [63, 63]],
        ] {
            let part = [IVec2::from(a), IVec2::from(b)];
            let cells = Open::default().read(&tiles, IVec2::ZERO, part);
            let rows =
                (a[1]..=b[1]).flat_map(|z| (a[0]..=b[0]).map(move |x| (z * 64 + x) as usize));
            assert!(cells.into_iter().eq(rows.map(|i| whole[i])), "{part:?}");
        }
    }

    #[test]
    fn a_trench_has_straight_walls_at_any_angle_to_the_grid() {
        for degrees in [4_f32, 8., 14., 27., 45., 70.] {
            let angle = degrees.to_radians();
            let cells = soften(&trench(angle), PADDED);
            // The depth along lines inside, on the wall and outside.
            for (across, depth) in [(0., 0.2), (3., 0.1), (5.5, 0.)] {
                for t in -20..=20 {
                    let off = (depth_at(&cells, angle, across, t as f32) - depth).abs();
                    assert!(off < 0.02, "{degrees} deg, {across} cells: {off} at {t}");
                }
            }
        }
    }

    /// How deep the snow is pressed `across` and `along` a trench, in cells
    /// from the middle of the tile.
    fn depth_at(cells: &[[f32; 2]], angle: f32, across: f32, along: f32) -> f32 {
        let (sin, cos) = angle.sin_cos();
        let [x, z] = [across * cos + along * sin, along * cos - across * sin]
            .map(|v| v + TILE_CELLS as f32 / 2. - 0.5);
        let at = |x: f32, z: f32| cells[z as usize * TILE_CELLS + x as usize][0];
        let (u, v) = (x.fract(), z.fract());
        (at(x, z) * (1. - u) + at(x + 1., z) * u) * (1. - v)
            + (at(x, z + 1.) * (1. - u) + at(x + 1., z + 1.) * u) * v
    }

    /// A trench of a skid has several edges, each a stair where it crosses the
    /// grid. What is left of the stairs looks like a comb in a low sun.
    #[test]
    fn a_skid_in_deep_snow_leaves_no_comb() {
        for degrees in [11.3_f32, 18.4, 26.6, 33.7, 45., 63.4] {
            let angle = degrees.to_radians();
            let (sin, cos) = angle.sin_cos();
            let raw: Vec<_> = (0..PADDED * PADDED)
                .map(|i| {
                    let [x, z] =
                        [i % PADDED, i / PADDED].map(|v| v as f32 - PADDED as f32 / 2. + 0.5);
                    let across = x * cos - z * sin;
                    let depth = [(-6., 0.18), (-2., 0.28), (3., 0.38), (6., 0.)];
                    let edge = depth.iter().rev().find(|(from, _)| across > *from);
                    [edge.map_or(0., |e| e.1), 0.]
                })
                .collect();
            let cells = soften(&raw, PADDED);
            // The slope along the trench as `tent` in snow.wgsl reads it.
            for across in [-6., -2., 0., 3., 6.] {
                let slope = |t: i32| {
                    let at = |a: f32, b: f32| {
                        // Half a cell along the grid, seen from the trench.
                        let [a, b] = [a * cos - b * sin, a * sin + b * cos];
                        depth_at(&cells, angle, across + a, t as f32 * 0.33 + b)
                    };
                    let c =
                        [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(a, b)| at(a, b));
                    let x = c[1] + c[3] - c[0] - c[2];
                    let z = c[2] + c[3] - c[0] - c[1];
                    (x * sin + z * cos) / 0.1
                };
                let (lo, hi) = (-60..=60)
                    .map(slope)
                    .fold((9_f32, -9_f32), |(lo, hi), s| (lo.min(s), hi.max(s)));
                assert!(
                    hi - lo < 0.15,
                    "{degrees} deg, {across} cells: {lo} to {hi}"
                );
            }
        }
    }
    #[test]
    fn powder_banks_roll_off_at_the_sides_of_a_deep_skid() {
        // Both skis sliding sideways across nearly 40 cm of fresh snow.
        // A single five-centimetre cell must not read as a vertical wall.
        let mut raw = vec![[0., 0.]; PADDED * PADDED];
        for row in raw.as_chunks_mut::<PADDED>().0 {
            row[PADDED / 2 - 11..PADDED / 2 + 11].fill([0.40, 0.]);
        }
        let cells = soften(&raw, PADDED);
        let mid = TILE_CELLS / 2;
        let row = &cells[mid * TILE_CELLS..(mid + 1) * TILE_CELLS];
        assert!(row[mid][0] > 0.37);
        assert!(row[0][0] == 0.);
        let step = row
            .windows(2)
            .map(|w| (w[0][0] - w[1][0]).abs())
            .fold(0_f32, f32::max);
        assert!(step < 0.066, "powder wall rose {step} m in one cell");
        assert!(row[..mid].windows(2).all(|w| w[0][0] <= w[1][0] + 1e-6));
    }
}
