//! Static rings. Grid centres snap to even texels, so the hole in a
//! parent can occupy exactly four offsets. Only texture strips scroll.
use crate::{
    camera::View,
    render::{bind, texture},
};
use firn_sim::{
    snow::{CELL, Cell, SnowTiles, TILE_CELLS, TileKey, tiles::locate},
    terrain::Terrain,
};
use glam::{DVec2, IVec2, Vec3Swizzles, Vec4};
use std::ops::Range;
use wgpu::{util::DeviceExt, *};

const N: i32 = 128;
const R: i32 = 60;
const LEVELS: usize = 10;
const CACHE: i32 = 4096;
const ARCHIVE_MIPS: u32 = 8;

/// Byte offset and edge length of one mip level inside `Clip::memory_cpu`.
fn archive_mip_info(mip: u32) -> (usize, usize) {
    let mut off = 0usize;
    let mut side = CACHE as usize;
    for _ in 0..mip {
        off += side * side;
        side = (side / 2).max(1);
    }
    (off, side)
}

fn archive_total_bytes() -> usize {
    let (off, side) = archive_mip_info(ARCHIVE_MIPS - 1);
    off + side * side
}

pub struct Clip {
    pub index: Buffer,
    ranges: Vec<Range<u32>>,
    rings: [usize; LEVELS],
    first: usize,
    /// Fresh snow everywhere since the last frame.
    pub wiped: bool,
    centre: [Option<IVec2>; LEVELS],
    datum: [f64; LEVELS],
    base: Texture,
    material: Texture,
    deform: Texture,
    memory: Texture,
    memory_cpu: Vec<u8>,
    grains: TextureView,
}
#[derive(Clone, Copy)]
struct Rect {
    lo: IVec2,
    hi: IVec2,
}
impl Rect {
    fn square(lo: IVec2, n: i32) -> Self {
        Self { lo, hi: lo + n }
    }
    fn intersect(self, b: Self) -> Self {
        Self {
            lo: self.lo.max(b.lo),
            hi: self.hi.min(b.hi),
        }
    }
    fn valid(self) -> bool {
        self.lo.cmplt(self.hi).all()
    }
    // Split at torus seams before uploading contiguous rows.
    fn split(self, mut f: impl FnMut(Self)) {
        let mut z = self.lo.y;
        while z < self.hi.y {
            let end_z = (z + N - z.rem_euclid(N)).min(self.hi.y);
            let mut x = self.lo.x;
            while x < self.hi.x {
                let end_x = (x + N - x.rem_euclid(N)).min(self.hi.x);
                f(Self {
                    lo: IVec2::new(x, z),
                    hi: IVec2::new(end_x, end_z),
                });
                x = end_x;
            }
            z = end_z;
        }
    }
    fn strips(self, old: Self, mut f: impl FnMut(Self)) {
        let overlap = self.intersect(old);
        if !overlap.valid() {
            f(self);
            return;
        }
        for r in [
            Self {
                lo: self.lo,
                hi: IVec2::new(self.hi.x, overlap.lo.y),
            },
            Self {
                lo: IVec2::new(self.lo.x, overlap.hi.y),
                hi: self.hi,
            },
            Self {
                lo: IVec2::new(self.lo.x, overlap.lo.y),
                hi: IVec2::new(overlap.lo.x, overlap.hi.y),
            },
            Self {
                lo: IVec2::new(overlap.hi.x, overlap.lo.y),
                hi: IVec2::new(self.hi.x, overlap.hi.y),
            },
        ] {
            if r.valid() {
                f(r)
            }
        }
    }
}
fn upload<T: bytemuck::Pod>(q: &Queue, t: &Texture, r: Rect, l: usize, data: &[T]) {
    let size = r.hi - r.lo;
    let origin = Origin3d {
        x: r.lo.x.rem_euclid(t.width() as i32) as u32,
        y: r.lo.y.rem_euclid(t.height() as i32) as u32,
        z: l as u32,
    };
    q.write_texture(
        TexelCopyTextureInfo {
            origin,
            ..t.as_image_copy()
        },
        bytemuck::cast_slice(data),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x as u32 * size_of::<T>() as u32),
            rows_per_image: None,
        },
        Extent3d {
            width: size.x as u32,
            height: size.y as u32,
            depth_or_array_layers: 1,
        },
    );
}
/// Levels that read the 5 cm cells. The rest only know the long-lived tracks.
const FINE: usize = 3;

/// The 5 cm cells of a rectangle of the finest levels, as the shader wants
/// them: height change, polish, loose and packed snow. A ski either presses a
/// cell or misses it, so a deep trench has a wall that jumps a whole cell
/// wherever it crosses the grid. Snow that soft slumps, so round it off.
/// Shallow marks stay as they are where the grid can still show them.
fn cut(tiles: &SnowTiles, r: Rect, l: usize) -> Vec<[f32; 4]> {
    // How far a point looks for its mean.
    let reach = if l < 2 { 1 } else { 1 << (l - 1) };
    let lo = (r.lo << l as u32) - reach;
    let size = ((r.hi - 1) << l as u32) + reach + 1 - lo;
    let out = r.hi - r.lo;
    let mut raw = Vec::with_capacity(size.element_product() as usize);
    let mut touched = false;
    let n = TILE_CELLS as i32;
    let old = &tiles.tracks[0];
    for z in lo.y..lo.y + size.y {
        let mut x = lo.x;
        while x < lo.x + size.x {
            let key = TileKey {
                x: x.div_euclid(n),
                z: z.div_euclid(n),
            };
            let end = ((key.x + 1) * n).min(lo.x + size.x);
            let row = z.rem_euclid(n) * n;
            let at = |x: i32| (IVec2::new(x, z).as_dvec2() + 0.5) * CELL;
            let read = |c: Cell| {
                Vec4::new(
                    c.height_change(),
                    c.scraped.max((c.packed * 80.).min(1.)),
                    c.loose,
                    c.packed,
                )
            };
            if let Some(tile) = tiles.tile(key) {
                touched = true;
                let cells = &tile.cells[(row + x.rem_euclid(n)) as usize..];
                raw.extend(cells[..(end - x) as usize].iter().map(|c| read(*c)));
            } else if (old.tiles).contains_key(&locate(at(x).x, at(x).y, old.cell).0) {
                touched = true;
                raw.extend((x..end).map(|x| read(tiles.cell(at(x).x, at(x).y))));
            } else {
                raw.resize(raw.len() + (end - x) as usize, Vec4::ZERO);
            }
            x = end;
        }
    }
    let (across, down) = (out.x as usize, out.y as usize);
    if !touched {
        return vec![[0.; 4]; across * down];
    }
    // Halves at both ends, so that neighbours share every cell once. First
    // along the rows, then down the columns.
    let reach = reach as usize;
    let mean = |from: &[Vec4], at: usize, step: usize| {
        let inner: Vec4 = (1..2 * reach).map(|k| from[at + k * step]).sum();
        (inner + (from[at] + from[at + 2 * reach * step]) * 0.5) / (2 * reach) as f32
    };
    let width = size.x as usize;
    let rows: Vec<Vec4> = (raw.chunks_exact(width))
        .flat_map(|row| (0..across).map(|i| mean(row, i << l, 1)))
        .collect();
    let mut all = Vec::with_capacity(across * down);
    for j in 0..down {
        for i in 0..across {
            let mean = mean(&rows, (j << l) * across + i, across);
            let soft = if l < 2 {
                ((mean.w.max(mean.z) - 0.006) / 0.014).clamp(0., 1.)
            } else {
                1.
            };
            let own = raw[((j << l) + reach) * width + (i << l) + reach];
            all.push(own.lerp(mean, soft).to_array());
        }
    }
    all
}
impl Clip {
    pub fn new(d: &Device, q: &Queue) -> Self {
        let mut indices = vec![];
        let mut ranges = vec![];
        for k in 0..5 {
            let start = indices.len() as u32;
            let hole = Rect::square(IVec2::new(k % 2, k / 2) - R / 2, R);
            for z in -R..R {
                for x in -R..R {
                    let p = IVec2::new(x, z);
                    if k != 4 && p.cmpge(hole.lo).all() && p.cmplt(hole.hi).all() {
                        continue;
                    }
                    let i = ((z + R) * N + x + R) as u16;
                    let j = i + N as u16;
                    indices.extend([i, j, i + 1, i + 1, j, j + 1]);
                }
            }
            ranges.push(start..indices.len() as u32);
        }
        let index = d.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("rings"),
            contents: bytemuck::cast_slice(&indices),
            usage: BufferUsages::INDEX | BufferUsages::STORAGE,
        });
        let make = |label, n, layers, fmt| {
            texture(
                d,
                label,
                n,
                n,
                layers,
                fmt,
                1,
                TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            )
        };
        // Four independent value fields per filtered tap. The shader
        // combines them in metres at unrelated scales and orientations.
        let grains = make("snow grain", 512, 1, TextureFormat::Rgba8Unorm);
        let mut rng = firn_sim::math::Pcg32::new(813, 291);
        let grain: Vec<u32> = (0..512 * 512).map(|_| rng.next_u32().to_le()).collect();
        upload(q, &grains, Rect::square(IVec2::ZERO, 512), 0, &grain);
        Self {
            grains: grains.create_view(&Default::default()),
            index,
            ranges,
            rings: [4; LEVELS],
            first: 0,
            wiped: false,
            centre: [None; LEVELS],
            datum: [0.; LEVELS],
            base: make(
                "elevation and gradients",
                128,
                10,
                TextureFormat::Rgba32Float,
            ),
            material: make("snow weights", 128, 20, TextureFormat::Rgba8Unorm),
            deform: make("tracks", 128, 10, TextureFormat::Rgba32Float),
            memory: d.create_texture(&TextureDescriptor {
                label: Some("valley tracks"),
                size: Extent3d {
                    width: CACHE as u32,
                    height: CACHE as u32,
                    depth_or_array_layers: 1,
                },
                dimension: TextureDimension::D2,
                format: TextureFormat::R8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                mip_level_count: ARCHIVE_MIPS,
                sample_count: 1,
                view_formats: &[],
            }),
            memory_cpu: vec![0u8; archive_total_bytes()],
        }
    }

    /// Wipes the long-lived track archive (all mips) and forces all clipmap
    /// deformation rings to refill cleanly on the next `update()`.
    pub fn reset_snow(&mut self, q: &Queue) {
        self.memory_cpu.fill(0);
        for mip in 0..ARCHIVE_MIPS {
            let (off, side) = archive_mip_info(mip);
            let bytes = side * side;
            q.write_texture(
                TexelCopyTextureInfo {
                    mip_level: mip,
                    origin: Origin3d::ZERO,
                    ..self.memory.as_image_copy()
                },
                &self.memory_cpu[off..off + bytes],
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side as u32),
                    rows_per_image: None,
                },
                Extent3d {
                    width: side as u32,
                    height: side as u32,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.centre = [None; LEVELS];
    }

    fn upload_archive_patch(&mut self, q: &Queue, r: Rect, cells: &[u8; 16]) {
        let side0 = CACHE as usize;
        let x0 = r.lo.x.rem_euclid(CACHE) as usize;
        let z0 = r.lo.y.rem_euclid(CACHE) as usize;
        for j in 0..4usize {
            let z = (z0 + j) % side0;
            for i in 0..4usize {
                let x = (x0 + i) % side0;
                self.memory_cpu[z * side0 + x] = cells[j * 4 + i];
            }
        }
        upload(q, &self.memory, r, 0, cells);
        // Propagate the 4x4 box filter cleanly upward through mips 1..ARCHIVE_MIPS.
        let mut lo = IVec2::new(x0 as i32, z0 as i32);
        let mut hi = lo + IVec2::splat(4);
        for mip in 1..ARCHIVE_MIPS {
            let (prev_off, prev_side) = archive_mip_info(mip - 1);
            let (cur_off, cur_side) = archive_mip_info(mip);
            let mlo = lo.div_euclid(IVec2::splat(2));
            let mhi = (hi + IVec2::ONE).div_euclid(IVec2::splat(2));
            let w = (mhi.x - mlo.x) as usize;
            let h = (mhi.y - mlo.y) as usize;
            let mut patch = vec![0u8; w * h];
            for j in 0..h {
                let mz = (mlo.y + j as i32).rem_euclid(cur_side as i32) as usize;
                let pz0 = (mz * 2) % prev_side;
                let pz1 = (pz0 + 1) % prev_side;
                for i in 0..w {
                    let mx = (mlo.x + i as i32).rem_euclid(cur_side as i32) as usize;
                    let px0 = (mx * 2) % prev_side;
                    let px1 = (px0 + 1) % prev_side;
                    let s = u32::from(self.memory_cpu[prev_off + pz0 * prev_side + px0])
                        + u32::from(self.memory_cpu[prev_off + pz0 * prev_side + px1])
                        + u32::from(self.memory_cpu[prev_off + pz1 * prev_side + px0])
                        + u32::from(self.memory_cpu[prev_off + pz1 * prev_side + px1]);
                    let v = ((s + 2) / 4) as u8;
                    self.memory_cpu[cur_off + mz * cur_side + mx] = v;
                    patch[j * w + i] = v;
                }
            }
            q.write_texture(
                TexelCopyTextureInfo {
                    mip_level: mip,
                    origin: Origin3d {
                        x: mlo.x.rem_euclid(cur_side as i32) as u32,
                        y: mlo.y.rem_euclid(cur_side as i32) as u32,
                        z: 0,
                    },
                    ..self.memory.as_image_copy()
                },
                &patch,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w as u32),
                    rows_per_image: None,
                },
                Extent3d {
                    width: w as u32,
                    height: h as u32,
                    depth_or_array_layers: 1,
                },
            );
            lo = mlo;
            hi = mhi;
        }
    }
    pub fn group(
        &self,
        d: &Device,
        layout: &BindGroupLayout,
        frame: &Buffer,
        grooves: &crate::grooves::Grooves,
    ) -> BindGroup {
        let views = [&self.base, &self.material, &self.deform, &self.memory]
            .map(|t| t.create_view(&Default::default()));
        let mut items = vec![frame.as_entire_binding()];
        items.extend(views.iter().map(BindingResource::TextureView));
        items.push(BindingResource::TextureView(&grooves.view));
        items.push(BindingResource::Sampler(&grooves.sampler));
        items.push(BindingResource::TextureView(&self.grains));
        bind(d, layout, &items)
    }
    fn fill(
        &self,
        q: &Queue,
        hill: &dyn Terrain,
        tiles: &SnowTiles,
        l: usize,
        r: Rect,
        spacing: f64,
        base: bool,
    ) {
        // Tree wells belong to the static surface. Query once per incoming
        // strip, and taper before the grid can no longer resolve the bowl.
        let bounds = hill.bounds();
        let mut wells = Vec::new();
        if base && l <= 4 {
            let mid = (r.lo + r.hi).as_dvec2() * spacing * 0.5;
            let radius = (r.hi - r.lo).as_dvec2().length() * spacing * 0.5 + 2.;
            hill.obstacles(mid.x, mid.y, radius, &mut |o| {
                if o.kind == firn_sim::terrain::ObstacleKind::Tree && o.is_whole() {
                    wells.push((
                        DVec2::new(o.position.x, o.position.z),
                        (o.height * 0.108).clamp(0.42, 1.8),
                    ));
                }
            });
        }
        r.split(|r| {
            let n = (r.hi - r.lo).element_product() as usize;
            let mut ground = Vec::with_capacity(if base { n } else { 0 });
            let mut weights = [Vec::new(), Vec::new()];
            let mut snow = if l < FINE {
                cut(tiles, r, l)
            } else {
                Vec::with_capacity(n)
            };
            for j in r.lo.y..r.hi.y {
                for i in r.lo.x..r.hi.x {
                    let x = i as f64 * spacing + 0.025;
                    let z = j as f64 * spacing + 0.025;
                    if base {
                        let mut s = crate::range::surface(hill, x, z);
                        // Low-pass the centimetre-scale periodic relief at
                        // coarse LODs so distant slopes do not acquire stripes.
                        if l >= 5 {
                            let d = spacing * 0.42;
                            let at = |x, z| crate::range::surface(hill, x, z).height;
                            s.dhdx = (at(x + d, z) - at(x - d, z)) / (2. * d);
                            s.dhdz = (at(x, z + d) - at(x, z - d)) / (2. * d);
                        }
                        // Curved walls have a mesh of their own.
                        let walls = hill.shapes().map_or(&[][..], |s| &s.list);
                        let under = walls.iter().find_map(|w| w.under(x, z, spacing * 1.5));
                        s.height = under.unwrap_or(s.height);
                        for &(center, radius) in &wells {
                            let offset = DVec2::new(x, z) - center;
                            let u = 1. - offset.length_squared() / (radius * radius);
                            if u > 0. {
                                let depth = 0.38 * (radius - spacing).max(0.);
                                s.height -= depth * u * u;
                                let grad = offset * (4. * depth * u / (radius * radius));
                                s.dhdx += grad.x;
                                s.dhdz += grad.y;
                            }
                        }
                        let mut a = hill.appearance(x, z);
                        // The hill sampler repeats its last lane beyond
                        // the runout. Don't extrude a blue strip of ice
                        // across the surrounding valley.
                        if a.weights[3] > 0. && !bounds.contains(x, z) {
                            let outside = (x - bounds.max_x)
                                .max(bounds.min_x - x)
                                .max(z - bounds.max_z)
                                .max(bounds.min_z - z);
                            let drift = a.weights[3] * (outside / 48.).clamp(0., 1.) as f32;
                            a.weights[3] -= drift;
                            a.weights[0] += drift;
                        }
                        ground.push([
                            (s.height - self.datum[l]) as f32,
                            s.dhdx as f32,
                            s.dhdz as f32,
                            a.grain_mm,
                        ]);
                        for k in 0..2 {
                            weights[k].push(std::array::from_fn::<_, 4, _>(|b| {
                                (a.weights[k * 4 + b] * 255. + 0.5) as u8
                            }));
                        }
                    }
                    if l < FINE {
                        if l == 2 {
                            // From here on tracks show more by colour than by
                            // shape, and it is the coverage that has it.
                            let at = (j - r.lo.y) * (r.hi.x - r.lo.x) + i - r.lo.x;
                            snow[at as usize][1] = tiles.tracks[0].sample(x, z).0;
                        }
                        continue;
                    }
                    let mark = if l <= 4 {
                        let (coverage, h) = tiles.tracks[usize::from(l >= 4)].sample(x, z);
                        [h * coverage, coverage, 0., (-h * coverage).max(0.)]
                    } else {
                        [0.; 4]
                    };
                    snow.push(mark);
                }
            }
            if base {
                upload(q, &self.base, r, l, &ground);
                for k in 0..2 {
                    upload(q, &self.material, r, l * 2 + k, &weights[k]);
                }
            }
            upload(q, &self.deform, r, l, &snow);
        });
    }
    pub fn update(
        &mut self,
        q: &Queue,
        hill: &dyn Terrain,
        tiles: &mut SnowTiles,
        view: View,
        medium: bool,
    ) -> [Vec4; LEVELS] {
        self.first = usize::from(medium);
        self.wiped = tiles.take_cleared();
        if self.wiped {
            self.reset_snow(q);
        }
        let dirty = tiles.drain_dirty();
        // The 80 cm archive is sampled per fragment with mipmaps, independent
        // of the vertex spacing. A run occupies at most one mountain (3276.8 m).
        for key in &dirty {
            let r = Rect::square(IVec2::new(key.x, key.z) * 4, 4);
            let cells = std::array::from_fn::<_, 16, _>(|i| {
                let p = (r.lo + IVec2::new(i as i32 % 4, i as i32 / 4)).as_dvec2() * 0.8 + 0.4;
                let (c, h) = tiles.tracks[1].sample(p.x, p.y);
                (255. * (c * 1.85).min(1.) * (0.35 + (-h * 10.).clamp(0., 0.65))) as u8
            });
            self.upload_archive_patch(q, r, &cells);
        }
        let centre = (view.eye + view.direction * 2.8).xz();
        let mut levels = [Vec4::ZERO; LEVELS];
        for l in 0..LEVELS {
            let spacing = CELL * (1 << l) as f64;
            let c = ((centre - DVec2::splat(0.025)) / (spacing * 2.))
                .floor()
                .as_ivec2()
                * 2;
            let rect = Rect::square(c - N / 2, N);
            // Retain the same datum across strip updates. Subtract
            // the camera altitude in f64 before uploading the offset.
            if self.centre[l].is_none() {
                self.datum[l] = hill.height(centre.x, centre.y).round();
            }
            let fill = |r| self.fill(q, hill, tiles, l, r, spacing, true);
            if let Some(old) = self.centre[l] {
                rect.strips(Rect::square(old - N / 2, N), fill);
                if l <= 4 {
                    for k in &dirty {
                        let n = 64 >> l;
                        // Rounding off reaches one cell into the next tile.
                        let edge = i32::from(l < FINE);
                        let lo = IVec2::new(k.x, k.z) * n - edge;
                        let r = rect.intersect(Rect::square(lo, n + 2 * edge));
                        if r.valid() {
                            self.fill(q, hill, tiles, l, r, spacing, false);
                        }
                    }
                }
            } else {
                fill(rect);
            }
            if l > 0 {
                let offset = self.centre[l - 1].unwrap() / 2 - c;
                self.rings[l] = (offset.x + 2 * offset.y) as usize;
            }
            self.centre[l] = Some(c);
            levels[l] = Vec4::new(
                c.x as f32,
                c.y as f32,
                spacing as f32,
                (self.datum[l] - view.eye.y) as f32,
            );
        }
        levels
    }
    pub fn draw(&self, p: &mut RenderPass) {
        self.draw_range(p, LEVELS - 1);
    }
    pub fn draw_range(&self, p: &mut RenderPass, max_level: usize) {
        p.set_index_buffer(self.index.slice(..), IndexFormat::Uint16);
        self.rings(|range, layer| {
            if (layer as usize) <= max_level {
                p.draw_indexed(range, 0, layer..layer + 1);
            }
        });
    }
    pub fn rings(&self, mut draw: impl FnMut(Range<u32>, u32)) {
        for (l, &k) in self.rings.iter().enumerate().skip(self.first) {
            let k = if l == self.first { 4 } else { k };
            draw(self.ranges[k].clone(), l as u32);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Fills in cells around the origin, where indices change sign.
    fn dug(depth: impl Fn(i32, i32) -> f32) -> SnowTiles {
        let mut tiles = SnowTiles::default();
        for j in -70..70 {
            for i in -70..70 {
                let p = (IVec2::new(i, j).as_dvec2() + 0.5) * CELL;
                tiles.edit(p.x, p.y, |c| c.packed = depth(i, j));
            }
        }
        tiles
    }
    #[test]
    fn shallow_cells_match_the_simulation_even_across_zero() {
        let mark = |i: i32, j: i32| (i * 7 + j * 13).rem_euclid(17) as f32 * 0.0003;
        let tiles = dug(mark);
        for l in 0..2 {
            let r = Rect::square(IVec2::splat(-30), 60);
            for (k, got) in cut(&tiles, r, l).iter().enumerate() {
                let at = (r.lo + IVec2::new(k as i32 % 60, k as i32 / 60)) << l as u32;
                assert_eq!(got[3], mark(at.x, at.y), "level {l} {at}");
            }
        }
    }
    /// A trench at an angle to the grid once had a wall like a saw.
    #[test]
    fn a_deep_trench_has_an_even_wall() {
        let across = |i: i32, j: i32| f64::from(i) * 0.94 - f64::from(j) * 0.34;
        let tiles = dug(|i, j| if across(i, j).abs() < 3. { 0.25 } else { 0. });
        let worst = |cells: &[[f32; 4]]| {
            (cells.iter().enumerate())
                .map(|(k, c)| {
                    let x = across(k as i32 % 60 - 30, k as i32 / 60 - 30).abs();
                    // What a straight wall two cells wide would be here.
                    let even = 0.25 * (1.25 - x / 2.4 + 0.5).clamp(0., 1.);
                    (f64::from(c[3]) - even).abs()
                })
                .fold(0., f64::max)
        };
        let r = Rect::square(IVec2::splat(-30), 60);
        let off = worst(&cut(&tiles, r, 0));
        assert!(off < 0.09, "{off}");
    }
    #[test]
    fn wraps_negative_strips_once() {
        let a = Rect::square(IVec2::new(-80, -1), N);
        let b = Rect::square(a.lo + IVec2::new(-14, 3), N);
        let mut total = 0;
        a.strips(b, |r| {
            r.split(|w| {
                assert!(!w.intersect(b).valid());
                total += (w.hi - w.lo).element_product();
            })
        });
        assert_eq!(total, N * N - (N - 14) * (N - 3));
    }
}
