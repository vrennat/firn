//! Prints of skis and poles. One map holds the 12.5 mm profile of every track
//! close to the viewer, and five coarser ones hold the same tracks as clean
//! lines further out. World coordinates wrap modulo the side of a map. Only
//! newly exposed texels are cleared, and the old tracks there printed again.
mod coverage;
use crate::{
    bands::{Band, Bands, LIMB, POLE, RUNNEL, aside, limb, single, wipes},
    poles::FIRST as POLES,
    render::*,
};
use firn_sim::snow::{BODY, SkiMark};
use glam::{DVec2, IVec2, Vec2, Vec3Swizzles, Vec4};
use wgpu::*;
const N: i32 = 3072;
/// Texels per metre of the profile, and of the lines from near to far.
const RATE: f64 = 80.;
const LINES: [f64; 5] = [40., 20., 10., 5., 2.5];
/// Maps move in steps of this many texels.
const STEP: i32 = 64;
/// Frames between two prints of the lines. They only show beyond the profile.
const PAUSE: u32 = 8;

type InstanceData = [Vec4; 5];

struct Map {
    coverage: coverage::Coverage,
    view: TextureView,
    texture: Texture,
    layer: u32,
    bytes: u32,
    rate: f64,
    pipeline: RenderPipeline,
    instances: Buffer,
    origin: Option<IVec2>,
    zeros: Vec<u8>,
    weather: f32,
    storm: crate::trails::Storm,
}

/// A rectangle of the world, X and Z.
type Area = (DVec2, DVec2);

impl Map {
    fn new(d: &Device, texture: Texture, layer: u32, rate: f64, entry: &str) -> Self {
        let max = BlendComponent {
            operation: BlendOperation::Max,
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
        };
        let target = ColorTargetState {
            format: texture.format(),
            blend: Some(BlendState {
                color: max,
                alpha: max,
            }),
            write_mask: ColorWrites::ALL,
        };
        let module = shader(d, include_str!("grooves.wgsl"));
        let vertex = VertexBufferLayout {
            array_stride: size_of::<InstanceData>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4],
        };
        let pipeline = pipeline(
            d,
            &module,
            None,
            "stamp",
            Some((entry, target)),
            &[Some(vertex)],
            None,
            1,
        );
        Self {
            coverage: coverage::Coverage::empty(),
            view: texture.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            }),
            bytes: texture.format().block_copy_size(None).unwrap_or(4),
            texture,
            layer,
            rate,
            pipeline,
            instances: buffer(d, 65536, BufferUsages::VERTEX),
            origin: None,
            zeros: vec![],
            weather: 0.,
            storm: Default::default(),
        }
    }
    fn side(&self) -> f32 {
        N as f32 / self.rate as f32
    }
    fn centre(&self) -> DVec2 {
        (self.origin.unwrap_or_default() + N / 2).as_dvec2() / self.rate
    }
    /// The window for the shader: its middle, its side and a texel.
    fn window(&self) -> Vec4 {
        let c = self.centre().as_vec2();
        Vec4::new(c.x, c.y, self.side(), 1. / self.rate as f32)
    }
    fn clear(&mut self, q: &Queue, axis: usize, mut start: i32, mut count: i32) {
        self.coverage.clear(axis, start, count);
        while count > 0 {
            let at = start.rem_euclid(N);
            let len = count.min(N - at);
            let mut point = [0, 0];
            point[axis] = at as u32;
            let mut size = [N as u32; 2];
            size[axis] = len as u32;
            let [width, height] = size;
            let bytes = (width * height * self.bytes) as usize;
            if self.zeros.len() < bytes {
                self.zeros.resize(bytes, 0);
            }
            q.write_texture(
                TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: point[0],
                        y: point[1],
                        z: self.layer,
                    },
                    ..self.texture.as_image_copy()
                },
                &self.zeros[..bytes],
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * self.bytes),
                    rows_per_image: None,
                },
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            start += len;
            count -= len;
        }
    }
    /// Moves the window to the viewer. Returns the ground that came into it,
    /// and whether the whole map has to be wiped.
    fn scroll(&mut self, q: &Queue, viewer: DVec2) -> (Vec<Area>, bool) {
        let step = f64::from(STEP);
        let centre = (viewer * self.rate / step).round().as_ivec2() * STEP;
        let origin = centre - N / 2;
        let area = |lo: IVec2, hi: IVec2| (lo.as_dvec2() / self.rate, hi.as_dvec2() / self.rate);
        let old = self.origin.replace(origin);
        let Some(old) = old.filter(|old| (origin - old).abs().max_element() < N) else {
            return (vec![area(origin, origin + N)], true);
        };
        let mut new = Vec::new();
        for axis in 0..2 {
            let moved = origin[axis] - old[axis];
            if moved == 0 {
                continue;
            }
            let (mut lo, mut hi) = (origin, origin + N);
            if moved > 0 {
                lo[axis] = old[axis] + N;
            } else {
                hi[axis] = old[axis];
            }
            new.push(area(lo, hi));
        }
        for axis in 0..2 {
            let start = old[axis].min(origin[axis]);
            self.clear(q, axis, start, (old[axis] - origin[axis]).abs());
        }
        (new, false)
    }
    /// The quads of a band, twice where it lies across the seam of the map.
    fn lay(&self, band: &Band, out: &mut Vec<InstanceData>) {
        let kind = match band.pressure {
            POLE => 1.,
            LIMB => 2.,
            RUNNEL => 3.,
            _ => 0.,
        };
        // Only old bands being reprinted can have lost relief since
        // the last refresh. A fresh slice always has its full depth.
        let left = if band.weather < self.weather {
            (band.weather - self.weather).exp()
        } else {
            1.
        };
        if left < 0.006 {
            return;
        }
        let side = self.side();
        let mid = DVec2::new(band.at[0].into(), band.at[1].into());
        let rel = (mid - self.centre()).as_vec2();
        let axis = Vec2::from(band.path);
        let width = band.half_width.max(0.009);
        if rel.abs().max_element() > side * 0.5 + axis.length() * 0.5 + width + 0.7 {
            return;
        }
        let normal = Vec2::new(axis.y, -axis.x).try_normalize();
        let normal = normal.unwrap_or(Vec2::X);
        let uv = (mid / f64::from(side)).as_vec2();
        let uv = uv - uv.floor();
        let span = (axis.length() * 0.5 + width + 0.65) / side;
        let offsets = |u: f32| {
            if u < span {
                1.
            } else if u > 1. - span {
                -1.
            } else {
                0.
            }
        };
        let (dx, dy) = (offsets(uv.x), offsets(uv.y));
        // Synthetic marks with default hardness 0 stand for firm snow, as in
        // `ContactProfile::default()`; real columns carry `0.06..1.0`.
        let hardness = if band.hardness > 0. {
            band.hardness
        } else {
            0.7
        };
        let cover = if kind == 0. && left < 1. && hardness < 0.57 {
            let soft = 1. - firn_sim::math::smoothstep(0.14, 0.57, hardness.into()) as f32;
            soft * self.storm.cover(self.weather - band.weather)
        } else {
            0.
        };
        let crosswind = self.storm.wind.dot(normal) * self.storm.blowing;
        for x in [0., dx].into_iter().take(1 + usize::from(dx != 0.)) {
            for y in [0., dy].into_iter().take(1 + usize::from(dy != 0.)) {
                out.push([
                    Vec4::new(uv.x + x, uv.y + y, axis.x, axis.y),
                    Vec4::new(normal.x, normal.y, width, side),
                    Vec4::new(band.depth[0], band.depth[1], band.skid, band.pressure),
                    Vec4::new(rel.x, rel.y, kind + (1. - left) * 0.25, hardness),
                    Vec4::new(band.at[0], band.at[1], crosswind, cover),
                ]);
            }
        }
    }
    fn print(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        data: &[InstanceData],
        wipe: bool,
        timer: Option<&crate::timing::Timer>,
    ) {
        if data.is_empty() && !wipe {
            return;
        }
        // A picture may lack lines, but nothing may ask for a buffer that is too big.
        let limit = g.device.limits().max_buffer_size as usize;
        let data = &data[..data.len().min(limit / size_of::<InstanceData>())];
        let bytes = bytemuck::cast_slice(data);
        if bytes.len() as u64 > self.instances.size() {
            let size = bytes.len().next_power_of_two().min(limit);
            self.instances = buffer(&g.device, size, BufferUsages::VERTEX);
        }
        if !bytes.is_empty() {
            g.queue.write_buffer(&self.instances, 0, bytes);
        }
        let load = if wipe {
            LoadOp::Clear(Color::TRANSPARENT)
        } else {
            LoadOp::Load
        };
        let mut p = enc.begin_render_pass(&RenderPassDescriptor {
            timestamp_writes: timer.and_then(|t| t.writes(4)),
            color_attachments: &[attachment(&self.view, None, load)],
            ..Default::default()
        });
        p.set_pipeline(&self.pipeline);
        p.set_vertex_buffer(0, self.instances.slice(..));
        p.draw(0..6, 0..data.len() as u32);
    }
}

pub struct Grooves {
    pub view: TextureView,
    /// The lines, one layer for each of [`LINES`].
    pub far: TextureView,
    pub sampler: Sampler,
    profile: Map,
    lines: [Map; LINES.len()],
    /// The newest bit of track of each tail and pole.
    last: [Option<SkiMark>; 4],
    /// Bands the lines still lack, and 60 Hz frame units since they were last printed.
    waiting: Vec<Band>,
    waited: f32,
    pub step_frames: f32,
    /// Lines that another player left, to be printed with the next marks.
    pub others: Vec<Band>,
}
impl Grooves {
    pub fn coverage(&self) -> [[[u32; 4]; 24]; 5] {
        self.lines.each_ref().map(|map| map.coverage.padded())
    }

    pub fn new(d: &Device) -> Self {
        let make = |label, layers, format| {
            let read = if cfg!(test) {
                TextureUsages::COPY_SRC
            } else {
                TextureUsages::empty()
            };
            let usage = TextureUsages::TEXTURE_BINDING
                | TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_DST
                | read;
            texture(d, label, N as u32, N as u32, layers, format, 1, usage)
        };
        let near = make("12.5 mm contact", 1, TextureFormat::Rgba8Unorm);
        let lines = make("ski lines", LINES.len() as u32, TextureFormat::R8Unorm);
        let sampler = d.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            view: near.create_view(&Default::default()),
            far: lines.create_view(&Default::default()),
            sampler,
            profile: Map::new(d, near, 0, RATE, "imprint"),
            lines: std::array::from_fn(|i| Map::new(d, lines.clone(), i as u32, LINES[i], "line")),
            last: [None; 4],
            waiting: vec![],
            waited: 0.0,
            step_frames: 1.0,
            others: vec![],
        }
    }
    /// A maximum-blended map can't lighten an old mark in place. Refresh
    /// one scale at a time, and only after a visible change in relief.
    pub fn weather(&mut self, now: f32) {
        for map in std::iter::once(&mut self.profile).chain(&mut self.lines) {
            if map.origin.is_none() {
                map.weather = now;
            } else if (now - map.weather).abs() >= 0.05 {
                map.weather = now;
                map.origin = None;
                break;
            }
        }
    }

    /// Forces the next `stamp()` to print every map afresh from the bands.
    pub fn reset(&mut self) {
        self.profile.origin = None;
        for map in &mut self.lines {
            map.origin = None;
        }
        self.last = [None; 4];
        self.waiting.clear();
    }
    /// The newest mark as a band, joined to the one before it. `None` if other
    /// marks show the same.
    fn fresh(&mut self, m: SkiMark) -> Option<Band> {
        if m.ski >= BODY {
            return Some(limb(&m));
        }
        let pen = usize::from(m.ski).min(3);
        let point = m.position.xz();
        let along = m.along.xz().normalize_or_zero();
        if wipes(&m) {
            return Some(single(&m, DVec2::ZERO));
        }
        let last = self.last[pen].replace(m);
        let delta = last.map_or(DVec2::ZERO, |prev| point - prev.position.xz());
        // Consecutive tail stamps can have gaps. Do not join a takeoff and a landing.
        let travel = delta.length();
        let joins = m.ski < POLES && travel < 0.06 && delta.dot(along) > 0.;
        let sweep = if joins { delta } else { DVec2::ZERO };
        // The whole ski wipes over what its tail leaves when it moves almost broadside.
        let slides = m.ski < POLES && (0.01..0.15).contains(&travel);
        (!slides || aside(delta, along) < 0.5).then(|| single(&m, sweep))
    }
    /// Prints new marks, and the old ones that came into view. Returns the
    /// windows of the maps for the shader, the finest first.
    pub fn stamp(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        viewer: DVec2,
        marks: Vec<SkiMark>,
        bands: &mut Bands,
        timer: Option<&crate::timing::Timer>,
    ) -> [Vec4; 1 + LINES.len()] {
        // A pass over previously cut snow can move a head without leaving a mark.
        let mut marks = marks;
        marks.retain(|m| m.ski < firn_sim::snow::SLUFF || m.length > 0.);
        for map in std::iter::once(&mut self.profile).chain(&mut self.lines) {
            if map.origin.is_none() {
                map.storm = bands.storm;
            }
        }
        let mut data = Vec::with_capacity(marks.len());
        let (areas, wipe) = self.profile.scroll(&g.queue, viewer);
        for (lo, hi) in areas {
            for band in bands.within(lo, hi) {
                self.profile.lay(band, &mut data);
            }
        }
        if wipe {
            for band in bands.unfinished() {
                self.profile.lay(&band, &mut data);
            }
        }
        // Restore only older bands above. A seek sends the whole track
        // at once. Drawing its compressed bands over the exact slices
        // would spread each band's deepest point across its full length.
        bands.add(&marks);
        let fresh = bands.fresh();
        if wipe {
            // A broad sideslip is different: each slice prints just
            // the edge. Keep its swept patch between slices. The wipe
            // falloff in freshPrint starts at 10 cm half-width.
            for band in &fresh {
                if band.skid == 1. && band.half_width > 0.10 && band.pressure >= 0. {
                    self.profile.lay(band, &mut data);
                }
            }
        }
        self.waiting.extend(fresh);
        for m in marks {
            if let Some(band) = self.fresh(m) {
                self.profile.lay(&band, &mut data);
            }
        }
        for mut band in std::mem::take(&mut self.others) {
            band.weather = self.profile.weather;
            self.profile.lay(&band, &mut data);
            self.waiting.push(band);
            bands.keep_other(band);
        }
        self.profile.print(g, enc, &data, wipe, timer);
        self.waited += self.step_frames;
        let due = self.waited >= PAUSE as f32;
        for map in &mut self.lines {
            let (areas, wipe) = map.scroll(&g.queue, viewer);
            data.clear();
            for (lo, hi) in areas {
                for band in bands.within(lo, hi) {
                    map.lay(band, &mut data);
                }
            }
            if due {
                for band in &self.waiting {
                    map.lay(band, &mut data);
                }
            }
            if wipe {
                map.coverage = coverage::Coverage::empty();
            }
            map.coverage.add(&data);
            map.print(g, enc, &data, wipe, None);
        }
        if due {
            self.waiting.clear();
            self.waited = 0.0;
        }
        let lines = &self.lines;
        std::array::from_fn(|i| match i {
            0 => self.profile.window(),
            _ => lines[i - 1].window(),
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use firn_sim::math::smoothstep;
    use glam::DVec3;
    const SIDE: f32 = N as f32 / RATE as f32;

    /// What `detail` in snow.wgsl makes of the polish of a texel.
    fn dark(texel: &[u8; 4]) -> f32 {
        0.76 * smoothstep(0.79, 0.97, f64::from(texel[2]) / 255.) as f32
    }

    /// 256 by 256 texels, 3.2 m on a side, from the origin of the world.
    fn square(g: &Gpu, map: &Grooves) -> Vec<[u8; 4]> {
        let mut e = g.device.create_command_encoder(&Default::default());
        let out = buffer(&g.device, 1 << 18, BufferUsages::MAP_READ);
        e.copy_texture_to_buffer(
            map.profile.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &out,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(1024),
                    rows_per_image: None,
                },
            },
            Extent3d {
                width: 256,
                height: 256,
                depth_or_array_layers: 1,
            },
        );
        g.queue.submit([e.finish()]);
        out.map_async(MapMode::Read, .., |r| r.unwrap());
        g.device.poll(PollType::wait_indefinitely()).unwrap();
        bytemuck::cast_slice(&out.get_mapped_range(..).unwrap()).to_vec()
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn an_old_fall_mark_loses_relief_even_without_camera_motion() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        let mut bands = Bands::default();
        let mark = SkiMark {
            ski: BODY,
            position: DVec3::new(1.6, 0., 1.6),
            along: DVec3::Z,
            across: DVec3::X,
            half_width: 0.18,
            length: 0.45,
            depth: [0.006; 2],
            ..Default::default()
        };
        let mut depth = |weather, marks| {
            let mut e = g.device.create_command_encoder(&Default::default());
            map.weather(weather);
            map.stamp(&g, &mut e, DVec2::ZERO, marks, &mut bands, None);
            g.queue.submit([e.finish()]);
            square(&g, &map)
                .iter()
                .map(|t| f32::from(t[0]).powi(2))
                .sum::<f32>()
        };
        let fresh = depth(0., vec![mark]);
        let old = depth(1.55, vec![]);
        assert!(
            fresh > 0. && (0.19..0.24).contains(&(old / fresh)),
            "{old} / {fresh}"
        );
        assert_eq!(fresh, depth(0., vec![]));
    }

    /// Playtest: "a weird visual glitch in the snow on a slow stop". A thin bar
    /// for every place the ski had been.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_slow_side_slide_leaves_an_even_patch_with_soft_edges() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        for speed in [0.3, 0.5, 1., 1.6, 3.] {
            let mut map = Grooves::new(&g.device);
            let mut bands = Bands::default();
            // Across the slope, sliding down along Z from 0.6 to 2.6 m. The
            // ski chatters, so its slices come and go and differ in depth.
            let mark = |s: f64, z: f64, length: f64, depth: f64| SkiMark {
                weather: 0.,
                position: DVec3::new(1.6 + s, 0., z),
                along: DVec3::X,
                across: DVec3::NEG_Z,
                half_width: 0.058,
                length: length as f32,
                depth: [depth as f32, -0.045],
                slip: -speed as f32,
                pressure: 3_000.,
                hardness: 0.7,
                ski: 1,
            };
            let mut marks = Vec::new();
            for i in 0..60 {
                let z = 0.6 + f64::from(i) * 0.034;
                marks.push(mark(-0.5, z - 0.01, 0.02, 0.004));
                let shake = f64::from((i * 7) % 5) * 0.001;
                let contact = if i % 4 == 1 { 0.576 } else { 0.96 };
                marks.push(mark(0., z, contact, 0.002 + shake));
            }
            let mut look = |marks| {
                let mut e = g.device.create_command_encoder(&Default::default());
                map.stamp(&g, &mut e, DVec2::ZERO, marks, &mut bands, None);
                g.queue.submit([e.finish()]);
                let shot = square(&g, &map);
                map.reset();
                shot
            };
            // As it is made, and as it is printed again from the bands.
            for (when, shot) in [("new", look(marks)), ("old", look(vec![]))] {
                let at = |x: usize, z: usize| dark(&shot[z * 256 + x]);
                for x in [100, 112, 128, 141, 156] {
                    let down: Vec<_> = (60..190).map(|z| at(x, z)).collect();
                    let most = down.iter().copied().fold(0., f32::max);
                    let least = down.iter().copied().fold(1., f32::min);
                    assert!(
                        least > 0.15 && most - least < 0.25 * most,
                        "{speed} m/s, {when}, {x}: {least} to {most}"
                    );
                }
                for z in [80, 97, 120, 151] {
                    let step = (0..255).map(|x| (at(x + 1, z) - at(x, z)).abs());
                    let step = step.fold(0., f32::max);
                    let most = at(128, z);
                    assert!(
                        step < 0.45 * most,
                        "{speed} m/s, {when}, {z}: {step} of {most}"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_weather_refresh_keeps_the_unfinished_end_of_a_track() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        for sideways in [false, true] {
            for close in [false, true] {
                let mut bands = Bands::default();
                map.reset();
                let mut print = |weather, range: std::ops::Range<i32>| {
                    let mut marks = Vec::new();
                    for i in range {
                        let mark = SkiMark {
                            position: DVec3::new(1.6, 0., 0.5 + f64::from(i) * 0.025),
                            along: if sideways { DVec3::X } else { DVec3::Z },
                            across: if sideways { DVec3::NEG_Z } else { DVec3::X },
                            half_width: 0.06,
                            length: 0.025,
                            depth: [0.035; 2],
                            pressure: 3000.,
                            hardness: 0.05,
                            weather,
                            ..Default::default()
                        };
                        if sideways {
                            // The tail lies behind a short contact at the boot.
                            marks.push(SkiMark {
                                position: mark.position - mark.along * 0.5,
                                ..mark
                            });
                            marks.push(SkiMark {
                                length: 0.16,
                                ..mark
                            });
                        } else {
                            marks.push(mark);
                        }
                    }
                    map.weather(weather);
                    let mut e = g.device.create_command_encoder(&Default::default());
                    map.stamp(&g, &mut e, DVec2::ZERO, marks, &mut bands, None);
                    g.queue.submit([e.finish()]);
                    square(&g, &map)
                };
                let end = if sideways { 5 } else { 19 };
                let before = print(0., 0..end);
                let after = print(0.06, end..end + i32::from(close));
                // The slide already archived its first tail. Only the
                // last sample, when present, finishes the pending stroke.
                assert_eq!(bands.len(), usize::from(sideways) + usize::from(close));
                // Sample the old cut, upstream of the new mark. Depth
                // is square-root encoded, so 0.06 weather leaves 97%.
                let at = (40 + end as usize - 2) * 256 + 128;
                let (old, new) = (before[at][0], after[at][0]);
                assert!(old > 50);
                assert!(
                    f32::from(new) >= 0.94 * f32::from(old),
                    "sideways={sideways}, close={close}, {old} -> {new}"
                );
            }
        }
    }

    // A replay seek sends the complete cut with the first frame. It should
    // leave the same profile as playing through it on an already open map.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_diagonal_track_matches_when_seeking_or_playing_through() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        let along = DVec3::new(0.14, -0.62, 0.77).normalize();
        let across = DVec3::Y.cross(along).normalize();
        let marks: Vec<_> = (0..100)
            .map(|i| {
                let t = f64::from(i) / 100.;
                let depth = 0.005 + 0.03 * t as f32;
                SkiMark {
                    position: DVec3::new(1., 0., 0.2) + along * (3.4 * t),
                    along,
                    across,
                    half_width: 0.063,
                    length: 0.034,
                    depth: [depth - 0.025, depth],
                    slip: -1.,
                    pressure: 20. + 300. * t as f32,
                    hardness: 0.045,
                    ..Default::default()
                }
            })
            .collect();
        let mut render = |seek: bool| {
            map.reset();
            let mut bands = Bands::default();
            let mut stamp = |batch| {
                let mut e = g.device.create_command_encoder(&Default::default());
                map.stamp(&g, &mut e, DVec2::ZERO, batch, &mut bands, None);
                g.queue.submit([e.finish()]);
            };
            if seek {
                stamp(marks.clone());
            } else {
                stamp(vec![]);
                for frame in marks.chunks(4) {
                    stamp(frame.to_vec());
                }
            }
            square(&g, &map)
        };
        let played = render(false);
        let sought = render(true);
        assert!(played.iter().any(|t| t[0] > 40));
        let changed = played.iter().zip(&sought).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 0, "a seek changed {changed} imprint texels");
    }

    // A rolling tail can still be below the original surface as the ski
    // unloads. The shallow furrow is not a fresh, fully pressed edge.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_ski_that_unweights_loses_its_dark_line_and_raised_lip() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        for side in [-1., 1.] {
            let mut bands = Bands::default();
            let mut marks = (0..120)
                .chain([400])
                .map(|i| {
                    let z = 0.1 + f64::from(i) * 0.025;
                    let share = (z - 1.6).abs().min(1.);
                    SkiMark {
                        weather: 0.,
                        position: DVec3::new(1.60, 0., z),
                        along: DVec3::Z,
                        across: DVec3::X * side,
                        half_width: 0.06,
                        length: 0.025,
                        depth: [0.004, -0.027],
                        slip: 0.3,
                        pressure: (10. + 2250. * share) as f32,
                        hardness: 0.68,
                        ski: 0,
                    }
                })
                .collect();
            for pass in ["fresh", "revisited"] {
                let mut e = g.device.create_command_encoder(&Default::default());
                map.stamp(
                    &g,
                    &mut e,
                    DVec2::ZERO,
                    std::mem::take(&mut marks),
                    &mut bands,
                    None,
                );
                g.queue.submit([e.finish()]);
                let shot = square(&g, &map);
                map.reset();
                let contrast = |start: usize| {
                    let rows = shot.as_chunks::<256>().0.iter().skip(start).take(12);
                    rows.flatten().map(dark).sum::<f32>() / 12.
                };
                let a = contrast(36);
                let b = contrast(122);
                let c = contrast(208);
                eprintln!("{pass} {side}: {a:.2} {b:.2} {c:.2}");
                assert!(
                    a.min(c) > 0.8 && b < 0.18 * a.min(c),
                    "{pass} {side}: {a} {b} {c}"
                );
                let rim = |start| {
                    shot.as_chunks::<256>()
                        .0
                        .iter()
                        .skip(start)
                        .take(12)
                        .flatten()
                        .map(|s| s[1])
                        .max()
                        .unwrap()
                };
                assert!(rim(122) < rim(36));
            }
        }
    }

    /// The same carve, skid and flat ski on groomed snow and on ice.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn ice_takes_a_thin_faint_scratch_where_groomed_snow_takes_a_groove() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        // Both edges as deep as a hard turn on ice gets them, and the slip.
        let kinds = [
            ([0.008, -0.03], 0.2),
            ([0.008, -0.03], 3.),
            ([0.002, 0.002], 0.),
        ];
        for (kind, (depth, slip)) in ["carve", "skid", "flat"].into_iter().zip(kinds) {
            let [snow, ice] = [0.7, 1.].map(|hardness| {
                // A little off the grid, so that the line crosses its texels.
                let along = DVec3::new(0.05, 0., 1.).normalize();
                let marks = (0..110).map(|i| SkiMark {
                    weather: 0.,
                    position: DVec3::new(1.5, 0., 0.2) + along * f64::from(i) * 0.026,
                    along,
                    across: DVec3::Y.cross(along),
                    half_width: 0.063,
                    length: 0.026,
                    depth,
                    slip,
                    pressure: 2_000.,
                    hardness,
                    ski: 0,
                });
                let mut e = g.device.create_command_encoder(&Default::default());
                let marks = marks.collect();
                map.stamp(&g, &mut e, DVec2::ZERO, marks, &mut Bands::default(), None);
                g.queue.submit([e.finish()]);
                let shot = square(&g, &map);
                map.reset();
                shot
            });
            // Over 2 m: the darkness across the track, and the deepest texel, m.
            let sums = |shot: &[[u8; 4]]| -> Vec<f32> {
                let rows = shot.chunks(256).skip(40).take(160);
                rows.map(|row| row.iter().map(dark).sum()).collect()
            };
            let deepest = |shot: &[[u8; 4]]| {
                let most = shot.iter().map(|t| t[0]).max().unwrap();
                (f32::from(most) / 255.).powi(2) * 0.38
            };
            let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
            let (was, now) = (sums(&snow), sums(&ice));
            let share = mean(&now) / mean(&was);
            assert!((0.05..0.5).contains(&share), "{kind}: {share} as dark");
            assert!(deepest(&ice) < 0.0015, "{kind}: {} m deep", deepest(&ice));
            // Faint, but still a line and no row of dots.
            let least = now.iter().copied().fold(f32::MAX, f32::min);
            assert!(least > 0.5 * mean(&now), "{kind}: {now:?}");
        }
    }

    /// A hip slides along Z and leaves a mark every 12 cm.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_sliding_body_scuffs_firm_snow_and_dusts_ice_and_leaves_powder_to_the_cells() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let slide = |hardness, depth| {
            let mut map = Grooves::new(&g.device);
            let mut bands = Bands::default();
            let marks = (0..20).map(|i| SkiMark {
                position: DVec3::new(1.6, 0., 0.3 + 0.12 * f64::from(i)),
                along: DVec3::Z,
                across: DVec3::X,
                half_width: 0.09,
                length: 0.12,
                depth: [depth; 2],
                slip: 8.,
                hardness,
                ski: BODY,
                ..Default::default()
            });
            let mut e = g.device.create_command_encoder(&Default::default());
            map.stamp(&g, &mut e, DVec2::ZERO, marks.collect(), &mut bands, None);
            g.queue.submit([e.finish()]);
            let new = square(&g, &map);
            // Skied past again, from the store alone.
            map.reset();
            let mut e = g.device.create_command_encoder(&Default::default());
            map.stamp(&g, &mut e, DVec2::ZERO, vec![], &mut bands, None);
            g.queue.submit([e.finish()]);
            assert!(new == square(&g, &map));
            new
        };
        let [firm, ice, soft] = [(0.7, 0.003), (1., 0.003), (0.1, 0.25)].map(|(h, d)| slide(h, d));
        // The mean over 1.6 m of the slide, from 1.2 m left of it to 1.2 m right.
        let mean = |shot: &[[u8; 4]], of: &dyn Fn(&[u8; 4]) -> f32, x: std::ops::Range<usize>| {
            let rows = shot.chunks(256).skip(50).take(128);
            let sum: f32 = rows.flat_map(|row| &row[x.clone()]).map(of).sum();
            sum / (128 * x.len()) as f32
        };
        let deep = |t: &[u8; 4]| (f32::from(t[0]) / 255.).powi(2) * 0.38;
        let loose = |t: &[u8; 4]| f32::from(t[1]) / 255.;
        let (middle, beside, away) = (123..134, 138..146, 160..256);
        let [scuffed, scratched] = [&firm, &ice].map(|s| mean(s, &dark, middle.clone()));
        assert!((0.08..0.35).contains(&scuffed), "{scuffed}");
        assert!(scratched > 0.01 && scratched < 0.6 * scuffed, "{scratched}");
        let [firm_deep, ice_deep] = [&firm, &ice].map(|s| mean(s, &deep, middle.clone()));
        assert!((0.001..0.004).contains(&firm_deep), "{firm_deep}");
        assert!(ice_deep < 0.0008, "{ice_deep}");
        // Crumbs lie on firm snow. The dust on ice is white and flat.
        let [crumbs, bumps] = [&firm, &ice].map(|s| mean(s, &loose, middle.clone()));
        assert!(crumbs > 0.02 && bumps < 0.25 * crumbs, "{crumbs} {bumps}");
        let white = |t: &[u8; 4]| f32::from(u8::from((51..200).contains(&t[2])));
        let [none, dust] = [&firm, &ice].map(|s| mean(s, &white, middle.clone()));
        assert!(none == 0. && (0.1..0.9).contains(&dust), "{none} {dust}");
        // In powder nothing but lumps beside the trough.
        assert_eq!(mean(&soft, &dark, 0..256), 0.);
        assert_eq!(mean(&soft, &deep, 0..256), 0.);
        assert!(mean(&soft, &loose, beside) > 0.03);
        for shot in [&firm, &ice, &soft] {
            assert_eq!(mean(shot, &loose, away.clone()), 0.);
        }
    }

    /// A ski runs along Z and rolls from its left edge to its right one, flat
    /// in the middle of the square.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_ski_that_changes_edges_leaves_a_faint_band_between_the_two_lines() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        let mut bands = Bands::default();
        // After 3 m it jumps, which ends the last line.
        let marks = (0..110)
            .chain([400])
            .map(|i| {
                let z = 0.2 + f64::from(i) * 0.026;
                let side = 0.063 * 0.2 * (1.6 - z);
                SkiMark {
                    weather: 0.,
                    position: DVec3::new(1.6, 0., z),
                    along: DVec3::Z,
                    across: DVec3::X,
                    half_width: 0.063,
                    length: 0.026,
                    depth: [0.013 + side, 0.013 - side].map(|d| d as f32),
                    slip: 0.2,
                    pressure: 2_000.,
                    hardness: 0.7,
                    ski: 0,
                }
            })
            .collect();
        let mut look = |marks| {
            let mut e = g.device.create_command_encoder(&Default::default());
            map.stamp(&g, &mut e, DVec2::ZERO, marks, &mut bands, None);
            g.queue.submit([e.finish()]);
            let shot = square(&g, &map);
            map.reset();
            shot
        };
        for (when, shot) in [("new", look(marks)), ("old", look(vec![]))] {
            let row =
                |z: usize| -> Vec<f32> { (0..256).map(|x| dark(&shot[z * 256 + x])).collect() };
            // How dark each row is, and where the middle of that is.
            let sums: Vec<_> = (30..226)
                .map(|z| {
                    let row = row(z);
                    let sum: f32 = row.iter().sum();
                    let moment: f32 = row.iter().zip(0u16..).map(|(v, x)| v * f32::from(x)).sum();
                    (sum, moment / sum)
                })
                .collect();
            let most = sums.iter().map(|s| s.0).fold(0., f32::max);
            for (z, pair) in sums.windows(2).enumerate() {
                let [(sum, at), (_, next)] = [pair[0], pair[1]];
                assert!(sum > 0.4 * most, "{when}, {z}: {sum} of {most}");
                assert!((next - at).abs() < 1.5, "{when}, {z}: {at} to {next}");
            }
            let moved = (sums[0].1 - sums[195].1).abs();
            assert!(moved > 8., "{when}: the edges are {moved} apart");
            let (flat, edge) = (row(128), row(30));
            let line = edge.iter().copied().fold(0., f32::max);
            let base = &flat[125..132];
            assert!(
                base.iter().all(|v| (0.15..0.6).contains(&(v / line))),
                "{when}: {base:?} beside a line of {line}"
            );
        }
    }

    // A hard roll under load, 25 mm between prints. Only the low edge is
    // buried on either side of neutral. The other edge is ABOVE the groomer.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn loaded_edge_transfer_keeps_one_continuous_pressure_patch() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&g.device);
        for direction in [-1., 1.] {
            let mut bands = Bands::default();
            let mut marks: Vec<_> = (0..114)
                .chain([400])
                .map(|i| {
                    let z = 0.2 + f64::from(i) * 0.025;
                    let change = direction * (z as f32 - 1.59) * 0.021;
                    SkiMark {
                        weather: 0.,
                        position: DVec3::new(1.6, 0., z),
                        along: DVec3::Z,
                        across: DVec3::X,
                        half_width: 0.063,
                        length: 0.025,
                        depth: [0.0016 + change.min(0.), 0.0016 - change.max(0.)],
                        slip: 0.23,
                        pressure: 3400.,
                        hardness: 0.69,
                        ski: 0,
                    }
                })
                .collect();
            for pass in ["fresh", "revisited"] {
                let mut e = g.device.create_command_encoder(&Default::default());
                map.stamp(
                    &g,
                    &mut e,
                    DVec2::ZERO,
                    std::mem::take(&mut marks),
                    &mut bands,
                    None,
                );
                g.queue.submit([e.finish()]);
                let shot = square(&g, &map);
                map.reset();
                let mut groups = vec![];
                let mut faintest = 1f32;
                for row in &shot.as_chunks::<256>().0[28..228] {
                    let ink: Vec<_> = row.iter().map(dark).collect();
                    let peak = ink.iter().copied().fold(0., f32::max);
                    let total = ink.iter().sum::<f32>();
                    let centre = ink
                        .iter()
                        .zip(0u16..)
                        .map(|(v, x)| v * f32::from(x))
                        .sum::<f32>()
                        / total;
                    faintest = faintest.min(peak);
                    groups.push(centre);
                }
                let jump = groups
                    .windows(2)
                    .map(|p| (p[1] - p[0]).abs())
                    .fold(0., f32::max);
                let span = direction * (groups[groups.len() - 1] - groups[0]);
                eprintln!(
                    "{pass} {direction} travel {span:.2}, step {jump:.2} texels, minimum contrast {faintest:.3}"
                );
                assert!(span > 8. && jump < 1.0 && faintest > 0.22);
            }
        }
    }

    // The test uses both ends of the same texture row, crossing the
    // toroidal seam at world X = 0. Read only those two small intervals.
    fn cross_section(g: &Gpu, map: &Grooves) -> Vec<[u8; 4]> {
        let mut e = g.device.create_command_encoder(&Default::default());
        let out = buffer(&g.device, 256, BufferUsages::MAP_READ);
        for (offset, x) in [(0, N as u32 - 32), (128, 0)] {
            e.copy_texture_to_buffer(
                TexelCopyTextureInfo {
                    origin: Origin3d { x, y: 0, z: 0 },
                    ..map.profile.texture.as_image_copy()
                },
                TexelCopyBufferInfo {
                    buffer: &out,
                    layout: TexelCopyBufferLayout {
                        offset,
                        ..Default::default()
                    },
                },
                Extent3d {
                    width: 32,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
        }
        g.queue.submit([e.finish()]);
        out.map_async(MapMode::Read, .., |r| r.unwrap());
        g.device.poll(PollType::wait_indefinitely()).unwrap();
        bytemuck::cast_slice(&out.get_mapped_range(..).unwrap()).to_vec()
    }
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn edge_stays_continuous_across_texel_phases_and_wrap() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&gpu.device);
        let along = DVec3::new(1., 0., 0.14).normalize();
        let across = DVec3::Y.cross(along);
        // The half-metre cross section straddles both wrap boundaries.
        for phase in 0..8 {
            let z = f64::from(phase) * f64::from(SIDE) + (0.5 + phase as f64 / 8.) / RATE;
            let marks = (-20..=20)
                .map(|j| SkiMark {
                    position: DVec3::Z * z + along * (f64::from(j) * 0.023) - across * 0.05,
                    along,
                    across,
                    half_width: 0.05,
                    length: 0.023,
                    depth: [0.003, -0.02],
                    pressure: 50_000.,
                    ..Default::default()
                })
                .collect();
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            map.stamp(
                &gpu,
                &mut encoder,
                DVec2::Y * z,
                marks,
                &mut Bands::default(),
                None,
            );
            gpu.queue.submit([encoder.finish()]);
            let row = cross_section(&gpu, &map);
            let dark: Vec<_> = row
                .iter()
                .enumerate()
                .filter(|(_, p)| p[2] > 210)
                .map(|(i, _)| i)
                .collect();
            assert!(
                dark.len() >= 14 && dark.windows(2).all(|w| w[1] == w[0] + 1),
                "{dark:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn carved_skidded_and_deep_tracks_wrap_and_scroll() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&gpu.device);
        let mut bands = Bands::default();
        let mut stamp = |centre: DVec3, marks| {
            let mut e = gpu.device.create_command_encoder(&Default::default());
            map.stamp(&gpu, &mut e, centre.xz(), marks, &mut bands, None);
            gpu.queue.submit([e.finish()]);
            cross_section(&gpu, &map)
        };
        let mut mark = SkiMark {
            along: DVec3::Z,
            across: DVec3::X,
            half_width: 0.05,
            length: 0.04,
            depth: [0.012, -0.002],
            pressure: 60_000.,
            ..Default::default()
        };
        let carve = stamp(DVec3::ZERO, vec![mark]);
        let width = |row: &[[u8; 4]]| row.iter().filter(|p| p[0] > 10).count();
        assert!((1..=4).contains(&width(&carve)));
        assert_eq!(width(&carve[..32]), 0);
        assert_eq!(stamp(DVec3::X * 0.47, vec![]), carve);
        assert_eq!(width(&stamp(DVec3::X * 20., vec![])), 0);
        mark.slip = 2.;
        let skid = stamp(DVec3::ZERO, vec![mark]);
        assert!(width(&skid) > width(&carve) * 3);
        assert!(skid[31][2] > 200 && skid[32][2] > 200);
        stamp(DVec3::Z * 48., vec![]);
        mark.depth = [0.17, 0.09];
        mark.slip = 0.;
        let powder = stamp(DVec3::ZERO, vec![mark]);
        assert!(powder[33][0] > powder[30][0] && powder[30][0] > 100);
        // The displaced bank is already in the physical snow surface. The
        // fine map should add a few millimetres at the edge, not a second bank.
        let rim_mm = powder[40..]
            .iter()
            .map(|p| f32::from(p[1]) * (27. / 255.))
            .fold(0_f32, f32::max);
        assert!((2.75..=3.6).contains(&rim_mm), "powder lip {rim_mm} mm");
        assert!(powder[32][0] > powder[37][0] && powder[37][0] > powder[40][0]);
    }

    /// Slices of a carve through the origin, about 9 degrees off the grid.
    fn carve() -> Vec<SkiMark> {
        let along = DVec3::new(0.15, 0., 1.).normalize();
        let slice = |i: i32| SkiMark {
            position: along * (f64::from(i) * 0.023),
            along,
            across: DVec3::Y.cross(along),
            half_width: 0.05,
            length: 0.023,
            depth: [0.004, 0.001],
            pressure: 9_000.,
            ..Default::default()
        };
        (-900..900).map(slice).collect()
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn an_old_track_is_as_sharp_as_a_new_one_when_the_skier_comes_back() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&gpu.device);
        let mut bands = Bands::default();
        let mut stamp = |map: &mut Grooves, x: f64, marks| {
            let mut e = gpu.device.create_command_encoder(&Default::default());
            map.stamp(&gpu, &mut e, DVec2::X * x, marks, &mut bands, None);
            gpu.queue.submit([e.finish()]);
            cross_section(&gpu, map)
        };
        let new = stamp(&mut map, 0., carve());
        assert!(new.iter().any(|p| p[2] > 200), "{new:?}");
        let same = |old: Vec<[u8; 4]>| {
            for (a, b) in new.iter().zip(&old) {
                let off = (0..4).map(|i| a[i].abs_diff(b[i])).max();
                assert!(off < Some(40), "{new:?}\n{old:?}");
            }
        };
        // Back after a restart far away, and after a slow walk out and in.
        assert!(stamp(&mut map, 300., vec![]).iter().all(|p| p[2] == 0));
        same(stamp(&mut map, 0., vec![]));
        for x in [9., 18., 27., 18., 9.] {
            stamp(&mut map, x, vec![]);
        }
        same(stamp(&mut map, 0., vec![]));
        // And on a map that never saw it.
        map.reset();
        same(stamp(&mut map, 0., vec![]));
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_thin_line_gets_fainter_on_coarser_maps_and_never_dotted() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&gpu.device);
        let mut bands = Bands::default();
        for i in 0..=PAUSE {
            let marks = if i == 0 { carve() } else { vec![] };
            let mut e = gpu.device.create_command_encoder(&Default::default());
            map.stamp(&gpu, &mut e, DVec2::ZERO, marks, &mut bands, None);
            gpu.queue.submit([e.finish()]);
        }
        let mut widths = vec![];
        for (layer, rate) in LINES.iter().enumerate() {
            // From the origin on, where the line leans to larger X.
            let out = buffer(&gpu.device, 256 * 32, BufferUsages::MAP_READ);
            let mut e = gpu.device.create_command_encoder(&Default::default());
            e.copy_texture_to_buffer(
                TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: 0,
                        y: 8,
                        z: layer as u32,
                    },
                    ..map.lines[layer].texture.as_image_copy()
                },
                TexelCopyBufferInfo {
                    buffer: &out,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: None,
                    },
                },
                Extent3d {
                    width: 256,
                    height: 32,
                    depth_or_array_layers: 1,
                },
            );
            gpu.queue.submit([e.finish()]);
            out.map_async(MapMode::Read, .., |r| r.unwrap());
            gpu.device.poll(PollType::wait_indefinitely()).unwrap();
            let bytes = out.get_mapped_range(..).unwrap();
            let rows: Vec<f64> = bytes
                .chunks(256)
                .map(|row| row.iter().map(|v| f64::from(*v)).sum::<f64>() / 255. / rate)
                .collect();
            let mean = rows.iter().sum::<f64>() / rows.len() as f64;
            for row in &rows {
                assert!((row / mean - 1.).abs() < 0.3, "layer {layer}: {rows:?}");
            }
            widths.push(mean);
        }
        // The same amount of dark at every size of texel, and enough to see
        // however lightly the ski ran.
        assert!(widths[0] > 0.015, "{widths:?}");
        for w in &widths {
            assert!((w / widths[0] - 1.).abs() < 0.25, "{widths:?}");
        }
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn received_bands_fit_the_device_on_redraw() {
        use crate::cuts::Cut;
        use firn_sim::{ski::SkiPreset, test_hill::TestHill};

        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut maps = Grooves::new(&gpu.device);
        maps.profile.origin = Some(IVec2::splat(N / 2));

        let hill = TestHill::default();
        let cut = |x: i32, heading: u16| {
            let mut bytes = vec![3u8];
            for _ in 0..2 {
                bytes.extend(x.to_le_bytes());
                bytes.extend(38_400i32.to_le_bytes());
                bytes.extend(heading.to_le_bytes());
                for _ in 0..7 {
                    bytes.extend(100i16.to_le_bytes());
                }
                bytes.extend([0, 1, 1]);
            }
            let mut c = Cut::take(&mut &bytes[..]).unwrap();
            c.hold(&hill);
            c
        };

        let a = cut(38_350, 0);
        let b = cut(38_450, 16_384);
        let mut bands = Bands::default();
        let mut previous = a;

        for i in 1..50_000 {
            let next = if i % 2 == 1 { b } else { a };
            for strip in next.since(Some(previous), SkiPreset::Powder) {
                for band in strip.bands() {
                    bands.keep_other(band);
                }
            }
            previous = next;
        }

        let mut sample = Vec::new();
        let mut instances = 0usize;
        for band in bands.within(DVec2::splat(20.), DVec2::splat(56.)) {
            sample.clear();
            maps.profile.lay(band, &mut sample);
            instances += sample.len();
        }

        let bytes = instances * std::mem::size_of::<InstanceData>();
        let requested = bytes.next_power_of_two() as u64;
        let limit = gpu.device.limits().max_buffer_size;

        assert!(requested <= limit, "{requested} exceeds {limit}");
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_powder_profile_catches_spindrift_below_the_upwind_lip_across_wrap() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut map = Grooves::new(&gpu.device);
        let mut section = |wind: f64, hardness| {
            let mut bands = Bands::default();
            let setup = firn_sim::sim::Setup {
                wind: DVec3::X * wind,
                ..Default::default()
            };
            bands.storm = crate::trails::Storm::new(setup, 40.);
            let marks = (-8..=8)
                .map(|i| SkiMark {
                    position: DVec3::Z * (f64::from(i) * 0.025),
                    along: DVec3::Z,
                    across: DVec3::X,
                    half_width: 0.06,
                    length: 0.025,
                    depth: [0.08; 2],
                    pressure: 3200.,
                    hardness,
                    ..Default::default()
                })
                .collect();
            map.reset();
            map.weather(0.36);
            let mut e = gpu.device.create_command_encoder(&Default::default());
            map.stamp(&gpu, &mut e, DVec2::ZERO, marks, &mut bands, None);
            gpu.queue.submit([e.finish()]);
            cross_section(&gpu, &map)
        };
        let east = section(15., 0.08);
        let west = section(-15., 0.08);
        assert!(east[28][0] < west[28][0] && west[35][0] < east[35][0]);
        assert_eq!(section(15., 0.70), section(-15., 0.70));
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn float_depth_soft_snow_presses_a_full_channel_with_both_rims() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let stamp_kind = |hardness: f32| {
            let mut map = Grooves::new(&gpu.device);
            let mut bands = Bands::default();
            let marks = (-8..=8)
                .map(|j| SkiMark {
                    position: DVec3::Z * (f64::from(j) * 0.025),
                    along: DVec3::Z,
                    across: DVec3::X,
                    half_width: 0.058,
                    length: 0.025,
                    depth: [0.023, 0.019],
                    pressure: 2_400.,
                    hardness,
                    ski: 0,
                    ..Default::default()
                })
                .collect();
            let mut e = gpu.device.create_command_encoder(&Default::default());
            map.stamp(&gpu, &mut e, DVec2::ZERO, marks, &mut bands, None);
            gpu.queue.submit([e.finish()]);
            cross_section(&gpu, &map)
        };
        let firm = stamp_kind(0.70);
        let powder = stamp_kind(0.08);
        let pressed = |row: &[[u8; 4]]| row.iter().filter(|p| p[0] > 40).count();
        assert!(
            pressed(&powder) >= 10 && pressed(&powder) > pressed(&firm) * 2,
            "powder {} vs firm {}",
            pressed(&powder),
            pressed(&firm)
        );
        let left_rim = powder[18..26].iter().map(|p| p[1]).max().unwrap_or(0);
        let right_rim = powder[38..46].iter().map(|p| p[1]).max().unwrap_or(0);
        let firm_left_rim = firm[18..26].iter().map(|p| p[1]).max().unwrap_or(0);
        assert!(
            left_rim >= 4 && right_rim >= 4 && firm_left_rim == 0,
            "bilateral float rims: left {left_rim}, right {right_rim}, firm left {firm_left_rim}"
        );
    }
}
