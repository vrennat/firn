//! A visual imprint, independent of the mechanical 5 cm cells. World
//! coordinates wrap modulo SIDE. Clear only newly exposed texels.
use crate::poles::FIRST as POLES;
use crate::render::*;
use firn_sim::snow::SkiMark;
use glam::{DVec3, IVec2, Vec3Swizzles, Vec4};
use wgpu::*;
const N: i32 = 3072;
const RATE: f64 = 80.;
const SIDE: f32 = N as f32 / RATE as f32;

pub struct Grooves {
    pub view: TextureView,
    pub sampler: Sampler,
    texture: Texture,
    pipeline: RenderPipeline,
    instances: Buffer,
    origin: Option<IVec2>,
    last: [Option<SkiMark>; 4],
    zeros: Vec<u8>,
}
impl Grooves {
    pub fn new(d: &Device) -> Self {
        let format = TextureFormat::Rgba8Unorm;
        let texture = texture(
            d,
            "12.5 mm contact",
            N as u32,
            N as u32,
            1,
            format,
            1,
            TextureUsages::TEXTURE_BINDING
                | TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_DST
                | if cfg!(test) {
                    TextureUsages::COPY_SRC
                } else {
                    TextureUsages::empty()
                },
        );
        let view = texture.create_view(&Default::default());
        let sampler = d.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        let max = BlendComponent {
            operation: BlendOperation::Max,
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
        };
        let target = ColorTargetState {
            format,
            blend: Some(BlendState {
                color: max,
                alpha: max,
            }),
            write_mask: ColorWrites::ALL,
        };
        let module = shader(d, include_str!("grooves.wgsl"));
        let vertex = VertexBufferLayout {
            array_stride: 64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4],
        };
        let pipeline = pipeline(
            d,
            &module,
            None,
            "stamp",
            Some(("imprint", target)),
            &[Some(vertex)],
            None,
            1,
        );
        Self {
            texture,
            view,
            sampler,
            pipeline,
            instances: buffer(d, 65536, BufferUsages::VERTEX),
            last: [None; 4],
            origin: None,
            zeros: vec![],
        }
    }
    /// Forces the next `stamp()` call to clear the entire toroidal groove map
    /// and break segment continuity with prior live or replay marks.
    pub fn reset(&mut self) {
        self.origin = None;
        self.last = [None; 4];
    }
    fn clear(&mut self, q: &Queue, axis: usize, mut start: i32, mut count: i32) {
        while count > 0 {
            let at = start.rem_euclid(N);
            let len = count.min(N - at);
            let mut point = [0, 0];
            point[axis] = at as u32;
            let mut size = [N as u32; 2];
            size[axis] = len as u32;
            let [width, height] = size;
            let bytes = (width * height * 4) as usize;
            if self.zeros.len() < bytes {
                self.zeros.resize(bytes, 0);
            }
            q.write_texture(
                TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: point[0],
                        y: point[1],
                        z: 0,
                    },
                    ..self.texture.as_image_copy()
                },
                &self.zeros[..bytes],
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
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
    pub fn stamp(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        skier: DVec3,
        marks: Vec<SkiMark>,
        timer: Option<&crate::timing::Timer>,
    ) -> Vec4 {
        let centre = (skier.xz() * RATE).round().as_ivec2();
        let origin = centre - N / 2;
        let reset = self
            .origin
            .is_none_or(|old| (origin - old).abs().max_element() >= N);
        if !reset && let Some(old) = self.origin {
            for axis in 0..2 {
                self.clear(
                    &g.queue,
                    axis,
                    old[axis].min(origin[axis]),
                    (old[axis] - origin[axis]).abs(),
                );
            }
        }
        self.origin = Some(origin);
        let mut data = Vec::with_capacity(marks.len());
        for m in marks {
            let slot = &mut self.last[usize::from(m.ski).min(3)];
            let last = slot.replace(m);
            let point = m.position.xz();
            let along = m.along.xz().normalize_or_zero();
            let delta = last.map_or(glam::DVec2::ZERO, |prev| point - prev.position.xz());
            // Consecutive tail stamps can have gaps. Do not join distant
            // slices, independent ski nodes or a takeoff and a landing.
            let travel = delta.length();
            let sweep = if m.ski < POLES && travel < 0.06 && delta.dot(along) > 0. {
                delta
            } else {
                glam::DVec2::ZERO
            };
            let start = point - sweep - along * m.length as f64 * 0.5;
            let end = point + along * m.length as f64 * 0.5;
            let mid = (start + end) * 0.5;
            let rel = (mid - centre.as_dvec2() / RATE).as_vec2();
            if rel.abs().max_element() > SIDE * 0.5 + 0.4 {
                continue;
            }
            let axis = (end - start).as_vec2();
            // Even at walking speed, a ski moving almost broadside
            // sweeps a band. A speed threshold alone leaves isolated
            // parallel cuts every time the solver emits a new slice.
            let lateral = delta.perp_dot(along).abs();
            let broadside = if m.ski < POLES && (0.01..0.06).contains(&travel) {
                (lateral / travel) as f32
            } else {
                0.
            };
            let slip = m.slip.abs().max(broadside * 1.25);
            let left = m.across.xz().as_vec2();
            let width = (left.length() * m.half_width).max(0.009);
            let normal = left.normalize_or_zero();
            let uv = (mid * RATE).as_vec2() / N as f32;
            let uv = uv - uv.floor();
            let span = (axis.length() * 0.5 + width + 0.25) / SIDE;
            let offsets = |u: f32| {
                if u < span {
                    1.
                } else if u > 1. - span {
                    -1.
                } else {
                    0.
                }
            };
            let dx = offsets(uv.x);
            let dy = offsets(uv.y);
            for x in [0., dx].into_iter().take(1 + usize::from(dx != 0.)) {
                for y in [0., dy].into_iter().take(1 + usize::from(dy != 0.)) {
                    data.push([
                        Vec4::new(uv.x + x, uv.y + y, axis.x, axis.y),
                        Vec4::new(normal.x, normal.y, width, SIDE),
                        Vec4::new(m.depth[0], m.depth[1], slip, m.pressure),
                        Vec4::new(rel.x, rel.y, f32::from(m.ski >= POLES), 0.),
                    ]);
                }
            }
        }
        if !data.is_empty() || reset {
            let bytes = bytemuck::cast_slice(&data);
            if bytes.len() as u64 > self.instances.size() {
                self.instances = buffer(
                    &g.device,
                    bytes.len().next_power_of_two(),
                    BufferUsages::VERTEX,
                );
            }
            if !bytes.is_empty() {
                g.queue.write_buffer(&self.instances, 0, bytes);
            }
            let mut p = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: timer.and_then(|t| t.writes(4)),
                color_attachments: &[attachment(
                    &self.view,
                    None,
                    if reset {
                        LoadOp::Clear(Color::TRANSPARENT)
                    } else {
                        LoadOp::Load
                    },
                )],
                ..Default::default()
            });
            p.set_pipeline(&self.pipeline);
            p.set_vertex_buffer(0, self.instances.slice(..));
            p.draw(0..6, 0..data.len() as u32);
        }
        Vec4::new(
            centre.x as f32 / RATE as f32,
            centre.y as f32 / RATE as f32,
            SIDE,
            1. / RATE as f32,
        )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    // The test uses both ends of the same texture row, crossing the
    // toroidal seam at world X = 0. Read only those two small intervals.
    fn cross_section(g: &Gpu, map: &Grooves) -> Vec<[u8; 4]> {
        let mut e = g.device.create_command_encoder(&Default::default());
        let out = buffer(&g.device, 256, BufferUsages::MAP_READ);
        for (offset, x) in [(0, N as u32 - 32), (128, 0)] {
            e.copy_texture_to_buffer(
                TexelCopyTextureInfo {
                    origin: Origin3d { x, y: 0, z: 0 },
                    ..map.texture.as_image_copy()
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
            map.stamp(&gpu, &mut encoder, DVec3::Z * z, marks, None);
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
        let mut stamp = |centre, marks| {
            let mut e = gpu.device.create_command_encoder(&Default::default());
            map.stamp(&gpu, &mut e, centre, marks, None);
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
        assert!(powder[40..].iter().any(|p| p[1] > 200));
        assert!(powder[32][0] > powder[37][0] && powder[37][0] > powder[40][0]);
    }
}
