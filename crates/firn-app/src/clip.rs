//! Static rings. Grid centres snap to even texels, so the hole in a
//! parent can occupy exactly four offsets. Only texture strips scroll.
use crate::{
    camera::View,
    render::{bind, texture},
};
use firn_sim::{snow::CELL, terrain::Terrain};
use glam::{DVec2, DVec3, IVec2, Vec3Swizzles, Vec4};
use std::ops::Range;
use wgpu::{util::DeviceExt, *};

const N: i32 = 128;
const R: i32 = 60;
const LEVELS: usize = 10;

pub struct Clip {
    pub index: Buffer,
    ranges: Vec<Range<u32>>,
    rings: [usize; LEVELS],
    first: usize,
    centre: [Option<IVec2>; LEVELS],
    datum: [f64; LEVELS],
    base: Texture,
    material: Texture,
    grains: TextureView,
    along: Sampler,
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
impl Clip {
    pub fn new(g: &crate::render::Gpu) -> Self {
        let d = &g.device;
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
        let (grains, along) = crate::relief::bake(g);
        Self {
            grains,
            along,
            index,
            ranges,
            rings: [4; LEVELS],
            first: 0,
            centre: [None; LEVELS],
            datum: [0.; LEVELS],
            base: make(
                "elevation and gradients",
                128,
                10,
                TextureFormat::Rgba32Float,
            ),
            material: make("snow weights", 128, 20, TextureFormat::Rgba8Unorm),
        }
    }

    /// Draws every ring afresh on the next `update()`.
    pub fn reset(&mut self) {
        self.centre = [None; LEVELS];
    }

    pub fn group(
        &self,
        d: &Device,
        layout: &BindGroupLayout,
        frame: &Buffer,
        trails: &crate::trails::Trails,
        grooves: &crate::grooves::Grooves,
    ) -> BindGroup {
        let views = [&self.base, &self.material].map(|t| t.create_view(&Default::default()));
        let [near, mid, archive] = trails.views();
        let mut items = vec![frame.as_entire_binding()];
        items.extend(views.iter().map(BindingResource::TextureView));
        items.push(BindingResource::TextureView(&near));
        items.push(BindingResource::TextureView(&archive));
        items.push(BindingResource::TextureView(&grooves.view));
        items.push(BindingResource::Sampler(&grooves.sampler));
        items.push(BindingResource::TextureView(&self.grains));
        items.push(BindingResource::TextureView(&mid));
        items.push(BindingResource::TextureView(&grooves.far));
        items.push(BindingResource::Sampler(&self.along));
        bind(d, layout, &items)
    }
    fn fill(&self, q: &Queue, hill: &dyn Terrain, l: usize, r: Rect, spacing: f64) {
        // Tree wells belong to the static surface. Query once per incoming
        // strip, and taper before the grid can no longer resolve the bowl.
        let bounds = hill.bounds();
        let mut wells = Vec::new();
        if l <= 4 {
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
            let mut ground = Vec::with_capacity(n);
            let mut weights = [Vec::new(), Vec::new()];
            for j in r.lo.y..r.hi.y {
                for i in r.lo.x..r.hi.x {
                    let x = i as f64 * spacing + 0.025;
                    let z = j as f64 * spacing + 0.025;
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
            }
            upload(q, &self.base, r, l, &ground);
            for k in 0..2 {
                upload(q, &self.material, r, l * 2 + k, &weights[k]);
            }
        });
    }
    pub fn update(
        &mut self,
        q: &Queue,
        hill: &dyn Terrain,
        view: View,
        skier: DVec3,
        medium: bool,
    ) -> [Vec4; LEVELS] {
        self.first = usize::from(medium);
        // The finest ring reaches 3 m. From behind it has to lie round the skis,
        // or snow drawn twice as coarse cuts across them. Seen from further off
        // it only leans that way, so that it never jumps.
        let ahead = view.eye + view.direction * 2.8;
        let centre = (ahead + (skier - ahead).clamp_length_max(6.)).xz();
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
            let fill = |r| self.fill(q, hill, l, r, spacing);
            if let Some(old) = self.centre[l] {
                rect.strips(Rect::square(old - N / 2, N), fill);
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
