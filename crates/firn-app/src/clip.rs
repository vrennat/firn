//! Static rings. Grid centres snap to even texels, so the hole in a
//! parent can occupy exactly four offsets. Only texture strips scroll.
//!
//! Where the view jumps, whole rings are new. Those around the places it is known to
//! jump to are worked out before. Of any other place the wide rings come at once, and
//! the ground close by gets finer over the next frames.
mod strips;
use crate::{
    camera::View,
    groundwork::{each, until},
    render::{bind, texture},
    ride::Hill,
    shell::now,
};
use firn_sim::snow::CELL;
use glam::{DVec2, DVec3, IVec2, Vec3Swizzles, Vec4};
use std::{ops::Range, sync::Arc};
use wgpu::{util::DeviceExt, *};

const N: i32 = 128;
const R: i32 = 60;
const LEVELS: usize = 10;
const STRIP: i32 = 12;
/// The finest ring that is there from the first frame of a view. Its cells are 1.6 m.
const COARSE: usize = 5;
/// Seconds of a frame for finer rings, and for places the view may cut to later.
const HOLD: [f64; 2] = [0.002, 0.001];
/// A view that goes on by more than this in each of two frames, m, flies. No skier does.
const FLIGHT: f64 = 3.;
/// A ring made for one place does for another too if it has this much of what is needed
/// there. The frame that cuts there works out the rest.
const SHARED: f64 = 0.94;

pub struct Clip {
    /// In play a frame does not wait for the fine rings of a view that is all new.
    /// Pictures of a single view do.
    pub live: bool,
    pub index: Buffer,
    rows: [Range<u32>; 5],
    strips: [Range<u32>; 5],
    rings: [usize; LEVELS],
    first: usize,
    centre: [Option<IVec2>; LEVELS],
    /// What the rings were last around, and whether the view went far to get there.
    middle: Option<DVec2>,
    far: bool,
    datum: [f64; LEVELS],
    /// Rings that wait for a cut.
    ready: Arc<Vec<Sheet>>,
    /// The same, worked out during play.
    more: Vec<Sheet>,
    begun: Option<Begun>,
    ahead: strips::Strips,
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
    /// How much of a whole ring is in both.
    fn common(self, b: Self) -> f64 {
        let both = self.intersect(b);
        let texels = (both.hi - both.lo).max(IVec2::ZERO).element_product();
        f64::from(texels) / f64::from(N * N)
    }
    /// Whether strips are enough to come from one to the other.
    fn close(self, b: Self) -> bool {
        self.common(b) >= 0.7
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
/// Part of a ring as the chip takes it.
pub struct Sheet {
    level: usize,
    rect: Rect,
    datum: f64,
    ground: Vec<[f32; 4]>,
    weights: [Vec<[u8; 4]>; 2],
}
/// One row of it.
type Row = Vec<([f32; 4], [[u8; 4]; 2])>;

impl Sheet {
    fn new(level: usize, rect: Rect, datum: f64, rows: Vec<Row>) -> Self {
        let all = || rows.iter().flatten();
        Self {
            level,
            rect,
            datum,
            ground: all().map(|t| t.0).collect(),
            weights: [0, 1].map(|k| all().map(|t| t.1[k]).collect()),
        }
    }
}

/// A ring whose first rows are done.
struct Begun {
    level: usize,
    rect: Rect,
    datum: f64,
    rows: Vec<Row>,
}

// Dynamic landings are drawn analytically. Baking them into some rows
// would double their height and leave seams on the next camera move.
fn bed(hill: &Hill, x: f64, z: f64) -> firn_sim::terrain::SurfacePoint {
    if let Hill::Descent(slope) = hill {
        return slope.bed(x, z);
    }
    if let Hill::Mountain(world) = hill
        && hill.bounds().contains(x, z)
    {
        return world.snow_bed(x, z);
    }
    crate::range::surface(&**hill, x, z)
}

impl Begun {
    fn new(hill: &Hill, level: usize, rect: Rect) -> Self {
        let middle = (rect.lo + rect.hi).as_dvec2() * 0.5 * spacing(level);
        Self {
            level,
            rect,
            datum: bed(hill, middle.x, middle.y).height.round(),
            rows: vec![],
        }
    }
    /// Goes on until `late`. Returns whether all of it is done.
    fn go_on(&mut self, hill: &Hill, late: f64) -> bool {
        let from = self.rows.len();
        let more = rows(hill, self.level, self.rect, self.datum, late, from);
        self.rows.extend(more);
        self.rows.len() == N as usize
    }
    fn done(self) -> Sheet {
        Sheet::new(self.level, self.rect, self.datum, self.rows)
    }
}

fn spacing(level: usize) -> f64 {
    CELL * (1 << level) as f64
}

/// The ring of a level around `middle`.
fn around(level: usize, middle: DVec2) -> Rect {
    let c = (middle - 0.025) / (spacing(level) * 2.);
    Rect::square(c.floor().as_ivec2() * 2 - N / 2, N)
}

/// The finest ring reaches 3 m. From behind it has to lie round the skis,
/// or snow drawn twice as coarse cuts across them. Seen from further off
/// it only leans that way, so that it never jumps.
pub fn middle(view: View, skier: DVec3) -> DVec2 {
    let ahead = view.eye + view.direction * 2.8;
    (ahead + (skier - ahead).clamp_length_max(6.)).xz()
}

/// All rings around each of the `places`.
pub fn sheets(hill: &Hill, places: &[DVec2]) -> Vec<Sheet> {
    let mut wanted: Vec<(usize, Rect)> = vec![];
    for (&place, level) in places.iter().flat_map(|p| (0..LEVELS).map(move |l| (p, l))) {
        let rect = around(level, place);
        let same = |w: &(usize, Rect)| w.0 == level && w.1.common(rect) > SHARED;
        if !wanted.iter().any(same) {
            wanted.push((level, rect));
        }
    }
    let whole = |(level, rect)| {
        let mut sheet = Begun::new(hill, level, rect);
        sheet.go_on(hill, f64::INFINITY);
        sheet.done()
    };
    wanted.into_iter().map(whole).collect()
}

// On a cliff the wide grid can lose the crest between two vertices.
// Estimate the loss from curvature in the four existing slope samples.
// Limit it to a fraction of the drop and never exceed a measured height.
fn crest_height(y: f64, sides: [f64; 4], spacing: f64) -> f64 {
    let high = sides.into_iter().fold(y, f64::max);
    let low = sides.into_iter().fold(y, f64::min);
    let steep = firn_sim::math::smoothstep(1.3 * spacing, 3. * spacing, high - low);
    let bend = y - 0.25 * sides.into_iter().sum::<f64>();
    let rise = (2. * bend).min(high - y).min((y - low) / 3.);
    y + steep * rise.clamp(0., 1.5 * spacing)
}

/// The rows of `rect` from number `from`, as many as can be begun before `late`.
fn rows(hill: &Hill, l: usize, rect: Rect, datum: f64, late: f64, from: usize) -> Vec<Row> {
    let spacing = spacing(l);
    // Tree wells belong to the static surface. Query once per incoming
    // strip, and taper before the grid can no longer resolve the bowl.
    let mut wells = Vec::new();
    if l <= 4 {
        let mid = (rect.lo + rect.hi).as_dvec2() * spacing * 0.5;
        let radius = (rect.hi - rect.lo).as_dvec2().length() * spacing * 0.5 + 2.;
        hill.obstacles(mid.x, mid.y, radius, &mut |o| {
            if o.kind == firn_sim::terrain::ObstacleKind::Tree && o.is_whole() {
                // As far down as the snow there is deep, but for what blew in.
                let radius = (o.height * 0.108).clamp(0.42, 1.8);
                let snow = hill.height(o.position.x, o.position.z) - o.position.y;
                let depth = (0.7 * snow).clamp(0., 0.6 * radius) * (1. - spacing / radius).max(0.);
                wells.push((DVec2::new(o.position.x, o.position.z), radius, depth));
            }
        });
    }
    let bounds = hill.bounds();
    let apron = hill.valley().is_some();
    // Curved walls have a mesh of their own.
    let walls = hill.shapes().map_or(&[][..], |s| &s.list);
    let row = |j: usize| -> Row {
        let z = (rect.lo.y + j as i32) as f64 * spacing + 0.025;
        let across = |w: &&(DVec2, f64, f64)| (z - w.0.y).abs() < w.1;
        let wells: Vec<_> = wells.iter().filter(across).copied().collect();
        let texel = |i: i32| {
            let x = i as f64 * spacing + 0.025;
            // Wide rings filter away small ridges. Outside the mountain
            // each gradient we used to discard took two more apron samples.
            let mut s = if l >= COARSE {
                let d = spacing * 0.42;
                let at = |x, z| {
                    if apron && !bounds.contains(x, z) {
                        crate::range::apron(&**hill, x, z)
                    } else {
                        bed(hill, x, z).height
                    }
                };
                let height = at(x, z);
                let sides = [at(x + d, z), at(x - d, z), at(x, z + d), at(x, z - d)];
                firn_sim::terrain::SurfacePoint {
                    height: if l <= COARSE + 1 {
                        crest_height(height, sides, spacing)
                    } else {
                        height
                    },
                    dhdx: (sides[0] - sides[1]) / (2. * d),
                    dhdz: (sides[2] - sides[3]) / (2. * d),
                }
            } else {
                bed(hill, x, z)
            };
            let under = walls.iter().find_map(|w| w.under(x, z, spacing * 1.5));
            s.height = under.unwrap_or(s.height);
            for &(center, radius, depth) in &wells {
                let offset = DVec2::new(x, z) - center;
                let u = 1. - offset.length_squared() / (radius * radius);
                if u > 0. {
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
            let ground = [
                (s.height - datum) as f32,
                s.dhdx as f32,
                s.dhdz as f32,
                a.grain_mm,
            ];
            let weigh =
                |k: usize| std::array::from_fn(|b| (a.weights[k * 4 + b] * 255. + 0.5) as u8);
            (ground, [0, 1].map(weigh))
        };
        (rect.lo.x..rect.hi.x).map(texel).collect()
    };
    let size = rect.hi - rect.lo;
    let range = from..size.y as usize;
    // Threads take longer to start than a narrow strip takes. Smoothed ground is slower.
    if size.element_product() < if l >= 5 { 300 } else { 1200 } {
        range.map(row).collect()
    } else if now() >= late {
        // The deadline has passed. Make the one row that guarantees
        // progress without spinning up a team of idle threads.
        range.take(1).map(row).collect()
    } else if late == f64::INFINITY {
        each(range, row)
    } else {
        until(late, range, row)
    }
}

// Four possible offsets of the hole, then the closed centre.
fn index_rings(indices: &mut Vec<u16>, width: i32) -> [Range<u32>; 5] {
    std::array::from_fn(|k| {
        let start = indices.len() as u32;
        let k = k as i32;
        let offset = IVec2::new(k % 2, k / 2);
        let hole = Rect::square(offset - R / 2, R);
        for left in (-R..R).step_by(width as usize) {
            for z in -R..R {
                for x in left..(left + width).min(R) {
                    let p = IVec2::new(x, z);
                    if k != 4 && p.cmpge(hole.lo).all() && p.cmplt(hole.hi).all() {
                        continue;
                    }
                    let i = ((z + R) * N + x + R) as u16;
                    let j = i + N as u16;
                    indices.extend([i, j, i + 1, i + 1, j, j + 1]);
                }
            }
        }
        start..indices.len() as u32
    })
}

impl Clip {
    pub fn new(g: &crate::render::Gpu) -> Self {
        let d = &g.device;
        let mut indices = vec![];
        let rows = index_rings(&mut indices, 2 * R);
        let strips = index_rings(&mut indices, STRIP);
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
            rows,
            strips,
            live: false,
            rings: [4; LEVELS],
            first: 0,
            ready: Default::default(),
            more: vec![],
            begun: None,
            ahead: Default::default(),
            centre: [None; LEVELS],
            middle: None,
            far: false,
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
        self.ahead = Default::default();
        self.middle = None;
        self.ready = Default::default();
        self.more.clear();
        self.begun = None;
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
    /// Gives the chip what it needs of `sheet`.
    fn put(&self, q: &Queue, sheet: &Sheet) {
        let wide = sheet.rect.hi.x - sheet.rect.lo.x;
        let send = |t: &Texture, r: Rect, layer: usize, data: &[u8], texel: i32| {
            let size = r.hi - r.lo;
            let skip = r.lo - sheet.rect.lo;
            q.write_texture(
                TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: r.lo.x.rem_euclid(N) as u32,
                        y: r.lo.y.rem_euclid(N) as u32,
                        z: layer as u32,
                    },
                    ..t.as_image_copy()
                },
                data,
                TexelCopyBufferLayout {
                    offset: ((skip.y * wide + skip.x) * texel) as u64,
                    bytes_per_row: Some((wide * texel) as u32),
                    rows_per_image: None,
                },
                Extent3d {
                    width: size.x as u32,
                    height: size.y as u32,
                    depth_or_array_layers: 1,
                },
            );
        };
        let l = sheet.level;
        sheet.rect.split(|r| {
            send(&self.base, r, l, bytemuck::cast_slice(&sheet.ground), 16);
            for (k, weights) in sheet.weights.iter().enumerate() {
                send(
                    &self.material,
                    r,
                    l * 2 + k,
                    bytemuck::cast_slice(weights),
                    4,
                );
            }
        });
    }

    /// Takes the rings that a hill brings along for the places the view will cut to.
    pub fn expect(&mut self, rings: Arc<Vec<Sheet>>) {
        self.ready = rings;
    }

    /// The best ring that was worked out before and is most of what `rect` needs.
    fn waiting(&self, level: usize, rect: Rect) -> Option<&Sheet> {
        let fits = |s: &&Sheet| s.level == level && s.rect.close(rect);
        let common = |s: &&Sheet| s.rect.common(rect);
        (self.ready.iter().chain(&self.more).filter(fits))
            .max_by(|a, b| common(a).total_cmp(&common(b)))
    }

    /// Goes on with a ring that is not needed yet, around a place the view may cut to.
    fn prepare(&mut self, hill: &Hill, place: DVec2, late: f64) {
        let missing = |&l: &usize| {
            let rect = around(l, place);
            let best = self.waiting(l, rect);
            best.is_none_or(|s| s.rect.common(rect) <= SHARED)
        };
        let level = (0..LEVELS).rev().find(missing);
        if let Some(level) = level
            && let Some(sheet) = self.make(hill, level, around(level, place), late)
        {
            // The last three places will do.
            if self.more.len() == 3 * LEVELS {
                self.more.remove(0);
            }
            self.more.push(sheet);
        }
    }

    /// Brings the rings to where the view is. It may cut to the place `next` later.
    pub fn update(
        &mut self,
        q: &Queue,
        hill: &Hill,
        view: View,
        skier: DVec3,
        medium: bool,
        next: Option<DVec2>,
    ) -> [Vec4; LEVELS] {
        let start = now();
        let centre = middle(view, skier);
        // Nobody sees the fine rings of a flight, and they would be new in every frame.
        let last = self.middle.replace(centre);
        let far = last.is_some_and(|last| last.distance(centre) > FLIGHT);
        let flies = std::mem::replace(&mut self.far, far) && far && self.live;
        // Particle lookups skip levels with a negative spacing. Keep any
        // unused texture and its centre intact until it is wanted again.
        let mut levels = [Vec4::new(1e9, 1e9, -1., 0.); LEVELS];
        // From the widest inward. A ring is only seen inside the next.
        self.first = LEVELS - 1;
        for l in (0..LEVELS).rev() {
            if flies && l < COARSE {
                break;
            }
            let rect = around(l, centre);
            let old = self.centre[l].map(|c| Rect::square(c - N / 2, N));
            let mut have = old.filter(|old| match self.live {
                true => rect.close(*old),
                false => rect.intersect(*old).valid(),
            });
            let there = have.map_or(0., |have| rect.common(have));
            // A frame of play has time for strips, but not for much of a ring. A ring that lies
            // ready costs less than even a strip of a wide one.
            if there < 1. {
                let better = |s: &&Sheet| s.rect.common(rect) > there;
                let made = match self.waiting(l, rect).filter(better) {
                    Some(_) => None,
                    None if have.is_some() => None,
                    None if !self.live || l >= COARSE => self.make(hill, l, rect, f64::INFINITY),
                    None => self.make(hill, l, rect, start + HOLD[0]),
                };
                let sheet = made.as_ref();
                if let Some(sheet) = sheet.or_else(|| self.waiting(l, rect).filter(better)) {
                    self.put(q, sheet);
                    have = Some(sheet.rect);
                    self.datum[l] = sheet.datum;
                }
            }
            let Some(have) = have else {
                break;
            };
            rect.strips(have, |r| {
                if let Some(sheet) = self.ahead.get(l, r, self.datum[l]) {
                    self.put(q, sheet);
                    return;
                }
                let rows = rows(hill, l, r, self.datum[l], f64::INFINITY, 0);
                self.put(q, &Sheet::new(l, r, self.datum[l], rows));
            });
            let c = rect.lo + N / 2;
            self.centre[l] = Some(c);
            self.first = l;
            levels[l] = Vec4::new(
                c.x as f32,
                c.y as f32,
                spacing(l) as f32,
                (self.datum[l] - view.eye.y) as f32,
            );
        }
        let whole = self.first == 0;
        self.first = self.first.max(usize::from(medium));
        for l in self.first + 1..LEVELS {
            let [inner, c] = [l - 1, l].map(|l| self.centre[l].unwrap());
            let offset = inner / 2 - c;
            self.rings[l] = (offset.x + 2 * offset.y) as usize;
        }
        let late = start + HOLD[1];
        if let Some(place) = next.filter(|_| self.live && whole && now() < late) {
            self.prepare(hill, place, late);
        }
        if whole
            && !far
            && hill.world().is_some()
            && let Some(last) = last
        {
            self.ahead.prepare(hill, centre, centre - last, &self.datum);
        }
        levels
    }

    /// The ring `rect` of a level, once all of it is done.
    fn make(&mut self, hill: &Hill, level: usize, rect: Rect, late: f64) -> Option<Sheet> {
        let same = |b: &Begun| b.level == level && b.rect.close(rect);
        let mut begun = match self.begun.take_if(|b| same(b)) {
            Some(begun) => begun,
            None => Begun::new(hill, level, rect),
        };
        if begun.go_on(hill, late) {
            return Some(begun.done());
        }
        self.begun = Some(begun);
        None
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
    // A full row spans 121 vertices. On the 5–40 cm grids, shorter rows
    // let the GPU reuse the previous row's expensive terrain samples.
    // Keep the distant draw order: changing it shifts the interpolation
    // of very thin faces on Metal, leaving occasional dark pixels.
    fn ranges(&self, level: usize) -> &[Range<u32>; 5] {
        if level < 4 { &self.strips } else { &self.rows }
    }
    pub fn rings(&self, mut draw: impl FnMut(Range<u32>, u32)) {
        for (l, &k) in self.rings.iter().enumerate().skip(self.first) {
            let k = if l == self.first { 4 } else { k };
            draw(self.ranges(l)[k].clone(), l as u32);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_steep_convex_lip_can_lift_a_coarse_vertex() {
        let height = |sides| crest_height(100., sides, 1.6);
        assert_eq!(height([105., 95., 103., 97.]), 100.); // plane
        assert_eq!(height([105., 99., 103., 98.]), 100.); // hollow
        assert_eq!(height([100.1, 99.4, 99.9, 99.8]), 100.); // rolling snow
        assert_eq!(height([99., 95., 92., 99.]), 100.); // already the crest
        let lip = height([101., 89., 99., 100.]);
        assert!(lip > 100. && lip <= 101.);
        assert!(height([110., 75., 80., 102.]) <= 102.4);
    }

    #[test]
    fn strips_keep_both_triangles_of_each_cell_outside_the_hole() {
        let mut indices = vec![];
        let rows = index_rings(&mut indices, 2 * R);
        let strips = index_rings(&mut indices, STRIP);
        for (k, range) in strips.into_iter().enumerate() {
            let span = range.start as usize..range.end as usize;
            let (cells, rest) = indices[span.clone()].as_chunks_mut::<6>();
            assert!(rest.is_empty());
            cells.sort_unstable();
            let row = &rows[k];
            let squares = if k == 4 { 4 } else { 3 };
            assert_eq!(span.len(), 6 * squares * (R * R) as usize);
            assert_eq!(indices[span], indices[row.start as usize..row.end as usize]);
        }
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_flight_keeps_a_closed_centre_and_returns_to_the_cached_rings() {
        let gpu = pollster::block_on(crate::render::Gpu::new(&Instance::default(), None));
        let hill = Hill::Fixture(Default::default());
        let mut clip = Clip::new(&gpu);
        clip.live = true;
        clip.expect(Arc::new(sheets(&hill, &[DVec2::ZERO])));
        for (x, first) in [(0., 0), (12., COARSE), (0., COARSE), (0., 0)] {
            let eye = DVec3::new(x, 5., 0.);
            let view = View {
                eye,
                ..Default::default()
            };
            let levels = clip.update(&gpu.queue, &hill, view, eye, false, None);
            assert!(clip.first <= first);
            if x == 0. {
                assert_eq!(clip.first, first);
            }
            for (l, level) in levels.iter().enumerate() {
                assert_eq!(level.z > 0., l >= clip.first);
            }
            let mut drawn = Vec::new();
            clip.rings(|indices, _| drawn.push(indices));
            assert_eq!(drawn.len(), LEVELS - clip.first);
            assert_eq!(drawn[0], clip.ranges(clip.first)[4]);
            for (i, r) in drawn.iter().enumerate().skip(1) {
                assert!(clip.ranges(clip.first + i)[..4].contains(r));
            }
        }
    }

    #[test]
    fn a_ring_made_in_slices_is_the_one_made_at_once() {
        let hill = Hill::Fixture(Default::default());
        let places = [
            DVec2::new(40., 60.),
            DVec2::new(40.5, 60.),
            DVec2::new(40., 90.),
        ];
        let whole = sheets(&hill, &places);
        // The second place is within every ring of the first, and the third in the wide ones.
        assert!(whole.len() > LEVELS && whole.len() < 2 * LEVELS);
        for sheet in whole.iter().filter(|s| [0, 4, 9].contains(&s.level)) {
            let mut begun = Begun::new(&hill, sheet.level, sheet.rect);
            // Even a slice that is late from the start gets on.
            let mut done = 0;
            while !begun.go_on(&hill, now()) {
                assert!(begun.rows.len() > done);
                done = begun.rows.len();
            }
            assert!(done > 0);
            let sliced = begun.done();
            assert_eq!(sliced.ground.len(), (N * N) as usize);
            assert!(sliced.ground == sheet.ground && sliced.weights == sheet.weights);
            assert_eq!(sliced.datum, sheet.datum);
        }
    }
}
