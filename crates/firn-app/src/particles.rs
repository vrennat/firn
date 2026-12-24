//! Thrown, blown and falling snow on the graphics card. A compute pass places
//! every piece from the age of its parcel, so a still needs no warm-up frames.
//! The pieces are then drawn with the rest of the world, solid and with depth,
//! and the larger ones into the near shadow map as well.
use crate::{
    light::*,
    post::HDR,
    render::*,
    settings::Settings,
    spray::{self, Burst, FRAME_LIMIT, SIDE, Seed, SprayLooks},
};
use firn_sim::{
    snapshot::Snapshot,
    snow::{Spray, Thrown},
    terrain::Terrain,
};
use glam::{DVec3, Vec4};
use wgpu::*;

/// Throws kept, and pieces drawn for each.
const CAP: usize = 1024;
const COPIES: usize = 48;
const WEATHER: usize = 8192;
/// Room for the larger pieces, which only some of the copies are.
const LUMPS: usize = 16384;
const FLAKE: usize = 48;

pub struct Particles {
    pub looks: SprayLooks,
    seeds: Buffer,
    indirect: Buffer,
    #[cfg(test)]
    flakes: [Buffer; 2],
    params: Buffer,
    compute: ComputePipeline,
    inputs: BindGroup,
    empty: BindGroup,
    lumps: BindGroup,
    grains: BindGroup,
    lump: RenderPipeline,
    shadow: RenderPipeline,
    grain: RenderPipeline,
    cursor: usize,
    count: usize,
    /// Time of the last landing drawn, so a paused frame does not repeat it.
    landed: f64,
}

impl Particles {
    pub fn new(g: &Gpu, scene: &BindGroupLayout, light: &Light) -> Self {
        let d = &g.device;
        let seeds = buffer(d, CAP * size_of::<Seed>(), BufferUsages::STORAGE);
        let lumps = buffer(
            d,
            LUMPS * FLAKE,
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let grains = buffer(
            d,
            (CAP * COPIES + WEATHER) * FLAKE,
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let indirect = buffer(
            d,
            32,
            BufferUsages::INDIRECT | BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let params = buffer(d, 64, BufferUsages::UNIFORM);
        let compute = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("snow transport"),
            layout: None,
            module: &shader(d, include_str!("spawn.wgsl")),
            entry_point: None,
            compilation_options: Default::default(),
            cache: None,
        });
        let inputs = bind(
            d,
            &compute.get_bind_group_layout(0),
            &[
                params.as_entire_binding(),
                seeds.as_entire_binding(),
                lumps.as_entire_binding(),
                grains.as_entire_binding(),
                indirect.as_entire_binding(),
            ],
        );
        let resources = layout(
            d,
            &[
                BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
            ],
        );
        let crumbs = crumb_texture(g);
        let sampler = d.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        let group = |flakes: &Buffer| {
            bind(
                d,
                &resources,
                &[
                    flakes.as_entire_binding(),
                    BindingResource::TextureView(&crumbs),
                    BindingResource::Sampler(&sampler),
                ],
            )
        };
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("particles.wgsl")),
        );
        let lit = stages(d, &[scene, &light.layout, &resources]);
        // The shadow map cannot be read while it is drawn.
        let dummy = layout(d, &[]);
        let unlit = stages(d, &[scene, &dummy, &resources]);
        let make = |vs, fs, layout, samples| {
            pipeline(
                d,
                &module,
                Some(layout),
                vs,
                Some((fs, HDR.into())),
                &[],
                Some((CompareFunction::GreaterEqual, true)),
                samples,
            )
        };
        Self {
            looks: Default::default(),
            lump: make("lump", "lump_paint", &lit, 4),
            shadow: make("lump_shadow", "mask", &unlit, 1),
            grain: make("grain", "grain_paint", &lit, 4),
            lumps: group(&lumps),
            grains: group(&grains),
            #[cfg(test)]
            flakes: [lumps, grains],
            seeds,
            indirect,
            params,
            empty: bind(d, &dummy, &[]),
            compute,
            inputs,
            cursor: 0,
            count: 0,
            landed: f64::NEG_INFINITY,
        }
    }

    pub fn clear(&mut self) {
        self.count = 0;
        self.cursor = 0;
        self.landed = f64::NEG_INFINITY;
    }

    pub fn emit(&mut self, q: &Queue, hill: &dyn Terrain, spray: &mut Spray, time: f64) {
        self.emit_timed(q, hill, spray.drain_timed(time));
    }

    pub fn emit_timed(
        &mut self,
        q: &Queue,
        hill: &dyn Terrain,
        items: impl ExactSizeIterator<Item = (f64, Thrown)>,
    ) {
        if items.len() > 0 {
            self.push(q, hill, &spray::gather(items, FRAME_LIMIT));
        }
    }

    /// The burst as the skis come down, once for each landing.
    pub fn land(&mut self, q: &Queue, hill: &dyn Terrain, s: &Snapshot) {
        if s.events.is_empty() || (self.landed..self.landed + 0.02).contains(&s.time) {
            return;
        }
        let bursts = spray::landing(s, &self.looks, hill);
        if !bursts.is_empty() {
            self.landed = s.time;
            self.push(q, hill, &bursts);
        }
    }

    fn push(&mut self, q: &Queue, hill: &dyn Terrain, bursts: &[Burst]) {
        let start = bursts.len().saturating_sub(CAP);
        let data: Vec<Seed> = bursts[start..]
            .iter()
            .map(|b| b.seed(&self.looks, hill))
            .collect();
        let split = data.len().min(CAP - self.cursor);
        let at = |i: usize| (i * size_of::<Seed>()) as u64;
        q.write_buffer(
            &self.seeds,
            at(self.cursor),
            bytemuck::cast_slice(&data[..split]),
        );
        if split < data.len() {
            q.write_buffer(&self.seeds, 0, bytemuck::cast_slice(&data[split..]));
        }
        self.cursor = (self.cursor + data.len()) % CAP;
        self.count = (self.count + data.len()).min(CAP);
    }

    /// Places every piece for this frame. Run before the shadow maps.
    pub fn place(
        &self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        eye: Vec4,
        c: &Settings,
        wind: DVec3,
        timer: Option<&crate::timing::Timer>,
    ) {
        let share = c.particles.clamp(0.2, 1.) * if c.medium { 0.4 } else { 1. };
        let copies = ((COPIES as f32 * share).round() as usize).max(4);
        let weather = WEATHER as f32 * share;
        let flakes = (weather * (c.snowfall + c.storm * 0.72).clamp(0., 1.)) as usize;
        let blown = (weather * (c.spindrift + c.storm * 0.45).clamp(0., 1.)) as usize;
        let blown = blown.min(WEATHER - flakes);
        let count = self.count * copies + flakes + blown;
        let wind = spray::breeze(wind, c.wind);
        let data = [
            eye,
            Vec4::new(
                self.count as f32,
                copies as f32,
                flakes as f32,
                count as f32,
            ),
            Vec4::new(0., 0., c.plume, 0.),
            Vec4::new(wind.x, wind.z, 0., 0.),
        ];
        g.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&data));
        g.queue.write_buffer(
            &self.indirect,
            0,
            bytemuck::cast_slice(&[6u32, 0, 0, 0, 6, 0, 0, 0]),
        );
        let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
            timestamp_writes: timer.and_then(|t| t.compute(6)),
            ..Default::default()
        });
        pass.set_pipeline(&self.compute);
        pass.set_bind_group(0, &self.inputs, &[]);
        pass.dispatch_workgroups((count as u32).div_ceil(64), 1, 1);
    }

    /// Shadows of the sheet and its clumps, into the near cascade.
    pub fn cast(&self, pass: &mut RenderPass, scene: &BindGroup) {
        pass.set_pipeline(&self.shadow);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &self.empty, &[]);
        pass.set_bind_group(2, &self.lumps, &[]);
        pass.draw_indirect(&self.indirect, 0);
    }

    pub fn draw(&self, pass: &mut RenderPass, scene: &BindGroup, light: &Light) {
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &light.group, &[]);
        for (pipe, group, at) in [
            (&self.lump, &self.lumps, 0),
            (&self.grain, &self.grains, 16),
        ] {
            pass.set_pipeline(pipe);
            pass.set_bind_group(2, group, &[]);
            pass.draw_indirect(&self.indirect, at);
        }
    }
}

fn crumb_texture(g: &Gpu) -> TextureView {
    let levels = spray::crumbs();
    let size = |level: usize| Extent3d {
        width: (SIDE >> level) as u32,
        height: (SIDE >> level) as u32,
        depth_or_array_layers: 1,
    };
    let texture = g.device.create_texture(&TextureDescriptor {
        label: Some("crumbled snow"),
        size: size(0),
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (i, level) in levels.iter().enumerate() {
        g.queue.write_texture(
            TexelCopyTextureInfo {
                mip_level: i as u32,
                ..texture.as_image_copy()
            },
            bytemuck::cast_slice(level),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * (SIDE >> i) as u32),
                rows_per_image: None,
            },
            size(i),
        );
    }
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::{
        snow::Parcel,
        test_hill::{Lane, TestHill},
    };

    /// Heights of the lumps and of the grains above the snow, `age` seconds
    /// after a ski threw them.
    fn heights(g: &Gpu, p: &Particles, hill: &TestHill, at: DVec3, age: f64) -> [Vec<f64>; 2] {
        let cfg = Settings {
            snowfall: 0.,
            storm: 0.,
            spindrift: 0.,
            medium: false,
            particles: 1.,
            ..Settings::default()
        };
        let eye = at + DVec3::new(0., 2., -4.);
        let mut enc = g.device.create_command_encoder(&Default::default());
        let clock = eye.as_vec3().extend(age as f32);
        p.place(g, &mut enc, clock, &cfg, DVec3::X * 2., None);
        let sources = [&p.indirect, &p.flakes[0], &p.flakes[1]];
        let copies = sources.map(|from| {
            let to = buffer(&g.device, from.size() as usize, BufferUsages::MAP_READ);
            enc.copy_buffer_to_buffer(from, 0, &to, 0, from.size());
            to
        });
        g.queue.submit([enc.finish()]);
        for copy in &copies {
            copy.map_async(MapMode::Read, .., |r| r.unwrap());
        }
        g.device.poll(PollType::wait_indefinitely()).unwrap();
        let read = |b: &Buffer| -> Vec<u8> { b.get_mapped_range(..).unwrap().to_vec() };
        let draws = read(&copies[0]);
        let draws: &[u32] = bytemuck::cast_slice(&draws);
        [1, 2].map(|i| {
            let bytes = read(&copies[i]);
            let flakes: &[[Vec4; 3]] = bytemuck::cast_slice(&bytes);
            flakes[..draws[i * 4 - 3] as usize]
                .iter()
                .map(|f| {
                    let q = eye + f[0].truncate().as_dvec3();
                    q.y - hill.height(q.x, q.z)
                })
                .collect()
        })
    }

    /// The player took the old trail for smoke: it hung in the air. Snow goes up
    /// once, comes down, and is on the ground within about a second.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn thrown_snow_comes_down_and_never_hangs() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb);
        let mut p = renderer.particles;
        for (lane, mass) in [(Lane::Powder, 0.3), (Lane::Groomed, 0.01)] {
            let mut at = DVec3::new(lane.centre(), 0., 200.);
            at.y = hill.height(at.x, at.z) + 0.02;
            let edge = [at + DVec3::Z * 0.4, at - DVec3::Z * 0.4];
            p.clear();
            // A hard stop: 14 ms of snow at a time, up and to the side.
            let throw = |i: u32| {
                let parcel = Parcel {
                    position: at,
                    velocity: DVec3::new(4.5, 2.5, 1.),
                    mass,
                    density: 120.,
                    age: 0.,
                };
                let thrown = Thrown {
                    parcel,
                    edge,
                    previous_edge: edge,
                    span: 0.014,
                };
                (f64::from(i) * 0.014 - 0.056, thrown)
            };
            p.emit_timed(
                &gpu.queue,
                &hill,
                (0..5).map(throw).collect::<Vec<_>>().into_iter(),
            );
            // Pieces above 25 cm, and the height that one in ten is above.
            let tall = |age: f64| {
                let [lumps, grains] = heights(&gpu, &p, &hill, at, age);
                let mut all = [&lumps[..], &grains].concat();
                all.sort_by(f64::total_cmp);
                let high = all.iter().filter(|h| **h > 0.25).count();
                let top = all.get(all.len() * 9 / 10).copied().unwrap_or(0.);
                println!(
                    "{lane:?} {age} s: {} lumps, {} grains, {high} high, top {top:.2} m",
                    lumps.len(),
                    grains.len()
                );
                (lumps.len(), high, top)
            };
            let (lumps, early, _) = tall(0.2);
            assert!(lumps > 15 && early > 40, "{lane:?} throws a sheet");
            let peak = tall(0.3).2.max(tall(0.4).2);
            let mut before = early;
            for age in [0.5, 0.7, 0.9, 1.1] {
                let (_, high, _) = tall(age);
                assert!(high <= before, "{lane:?} rises again at {age} s");
                before = high;
            }
            // What is still there has fallen. Fading out in the air is smoke.
            let top = tall(0.9).2;
            assert!(
                top < 0.5 * peak,
                "{lane:?} hangs at {top:.2} of {peak:.2} m"
            );
            let (_, high, _) = tall(1.3);
            assert!(
                high * 20 <= early,
                "{lane:?}: {high} of {early} pieces still hang"
            );
        }
    }
}
