//! Thrown, blown and falling snow on the graphics card. Compute passes place
//! every piece from the age of its parcel, so a still needs no warm-up frames,
//! find out how the spray shades itself, and put its puffs in order. The puffs
//! are drawn soft, far to near, over the world and the solid grains, and into
//! the near shadow map as well.
use crate::{
    camera::View,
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
use glam::{DVec3, Vec3, Vec4};
use wgpu::*;

/// Throws kept, and pieces drawn for each.
const CAP: usize = 1024;
const COPIES: usize = 64;
const WEATHER: usize = 8192;
/// Room for the soft puffs, which only some of the pieces are.
const PUFFS: usize = 16384;
const PUFF: usize = 64;
const FLAKE: usize = 48;
/// Cells that tell how thick the spray is, across, up and along, as in the
/// shaders, and the side of one, m.
const CELLS: [usize; 3] = [64, 32, 64];
const CELL: f64 = 0.15;
const BINS: u64 = 256 * 4;
/// Alpha of the picture behind solid spray, below 0. `post.wgsl` knows it too.
const VEIL: f64 = 7.;

pub struct Particles {
    pub looks: SprayLooks,
    seeds: Buffer,
    indirect: Buffer,
    grid: Buffer,
    bins: Buffer,
    #[cfg(test)]
    pieces: [Buffer; 3],
    params: Buffer,
    /// Places the pieces, lights the puffs, and sorts them in two steps.
    steps: [ComputePipeline; 4],
    inputs: BindGroup,
    empty: BindGroup,
    drawn: BindGroup,
    puff: RenderPipeline,
    shadow: RenderPipeline,
    grain: RenderPipeline,
    cursor: usize,
    count: usize,
    /// Time of the last landing drawn, so a paused frame does not repeat it.
    landed: f64,
}

/// Who throws the snow, for its light and to keep them in sight.
#[derive(Clone, Copy, Debug)]
pub struct Subject {
    pub hip: DVec3,
    pub head: DVec3,
    pub velocity: DVec3,
}

impl Subject {
    pub fn of(s: &Snapshot) -> Self {
        Self {
            hip: s.com - DVec3::Y * 0.1,
            head: s.com + DVec3::Y * 0.7,
            velocity: s.velocity,
        }
    }
}

impl Particles {
    pub fn new(g: &Gpu, scene: &BindGroupLayout, light: &Light) -> Self {
        let d = &g.device;
        let seeds = buffer(d, CAP * size_of::<Seed>(), BufferUsages::STORAGE);
        let puffs = buffer(
            d,
            PUFFS * PUFF,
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
        let params = buffer(d, 128, BufferUsages::UNIFORM);
        let cells = CELLS.iter().product::<usize>();
        let grid = buffer(d, 32 + 4 * cells, BufferUsages::STORAGE);
        let bins = buffer(d, BINS as usize, BufferUsages::STORAGE);
        let order = buffer(d, PUFFS * 4, BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let stored = |read_only| BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let shared = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("snow transport"),
            entries: &std::array::from_fn::<_, 8, _>(|i| BindGroupLayoutEntry {
                binding: i as u32,
                visibility: ShaderStages::COMPUTE,
                ty: match i {
                    0 => uniform(),
                    _ => stored(i == 1),
                },
                count: None,
            }),
        });
        let transport = shader(d, include_str!("spawn.wgsl"));
        let steps = ["spawn", "shade", "sum", "sort"].map(|entry| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&stages(d, &[&shared])),
                module: &transport,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let inputs = bind(
            d,
            &shared,
            &[
                &params, &seeds, &puffs, &grains, &indirect, &grid, &bins, &order,
            ]
            .map(|b| b.as_entire_binding()),
        );
        let picture = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        };
        let resources = layout(
            d,
            &[
                stored(true),
                stored(true),
                stored(true),
                stored(true),
                picture,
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
        let drawn = bind(
            d,
            &resources,
            &[
                puffs.as_entire_binding(),
                grains.as_entire_binding(),
                order.as_entire_binding(),
                grid.as_entire_binding(),
                BindingResource::TextureView(&crumbs),
                BindingResource::Sampler(&sampler),
            ],
        );
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("particles.wgsl")),
        );
        let lit = stages(d, &[scene, &light.layout, &resources]);
        // The shadow map cannot be read while it is drawn.
        let dummy = layout(d, &[]);
        let unlit = stages(d, &[scene, &dummy, &resources]);
        let make = |vs, fs, layout, state: ColorTargetState, solid, samples| {
            pipeline(
                d,
                &module,
                Some(layout),
                vs,
                Some((fs, state)),
                &[],
                Some((CompareFunction::GreaterEqual, solid)),
                samples,
            )
        };
        // Alpha is 1 where the world stands still, for the motion blur, and 0 on
        // the skier. Below 0 it tells the finish how much spray is in front.
        let over = |src_factor| BlendComponent {
            src_factor,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        };
        let soft = ColorTargetState {
            blend: Some(BlendState {
                color: over(BlendFactor::One),
                alpha: over(BlendFactor::Constant),
            }),
            ..HDR.into()
        };
        Self {
            looks: Default::default(),
            puff: make("puff", "puff_paint", &lit, soft, false, 4),
            shadow: make("puff_shadow", "mask", &unlit, HDR.into(), true, 1),
            grain: make("grain", "grain_paint", &lit, HDR.into(), true, 4),
            drawn,
            #[cfg(test)]
            pieces: [puffs, grains, order],
            seeds,
            indirect,
            grid,
            bins,
            params,
            empty: bind(d, &dummy, &[]),
            steps,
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

    /// Places every piece for this frame and lights the spray of `subject`. Run
    /// before the shadow maps.
    pub fn place(
        &self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        view: &View,
        time: f64,
        sun: Vec3,
        c: &Settings,
        wind: DVec3,
        subject: Subject,
        hill: &dyn Terrain,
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
        let from_eye = |p: DVec3| (p - view.eye).as_vec3();
        let data = [
            view.eye.as_vec3().extend(time as f32),
            Vec4::new(
                self.count as f32,
                copies as f32,
                flakes as f32,
                count as f32,
            ),
            Vec4::new(0., 0., c.plume, 0.),
            Vec4::new(wind.x, wind.z, 0., 0.),
            from_eye(subject.hip).extend(1.),
            from_eye(subject.head).extend(0.),
            sun.extend(0.),
            view.direction.as_vec3().extend(0.),
        ];
        g.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&data));
        g.queue.write_buffer(
            &self.indirect,
            0,
            bytemuck::cast_slice(&[6u32, 0, 0, 0, 6, 0, 0, 0]),
        );
        // The snow trails behind the skier, so most cells do too. They keep to a
        // raster in the world, or the light would crawl over the spray.
        let middle = subject.hip - subject.velocity.normalize_or_zero() * 2.4;
        let half = CELLS.map(|n| n as f64 * CELL * 0.5);
        let raster = |v: f64| (v / CELL).floor() * CELL;
        let (x, z) = (raster(middle.x - half[0]), raster(middle.z - half[2]));
        let n = hill.surface(middle.x, middle.z).normal();
        let lean = [-n.x / n.y, -n.z / n.y].map(|s| s.clamp(-2., 2.));
        let y = hill.height(middle.x, middle.z)
            - lean[0] * (middle.x - x)
            - lean[1] * (middle.z - z)
            - 0.7;
        let header = [
            from_eye(DVec3::new(x, y, z)).extend(CELL as f32),
            Vec4::new(lean[0] as f32, lean[1] as f32, 0., 0.),
        ];
        g.queue
            .write_buffer(&self.grid, 0, bytemuck::cast_slice(&header));
        enc.clear_buffer(&self.grid, 32, None);
        enc.clear_buffer(&self.bins, 0, None);
        let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
            timestamp_writes: timer.and_then(|t| t.compute(6)),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.inputs, &[]);
        let puffs = if self.count > 0 { PUFFS } else { 0 };
        for (step, items) in self.steps.iter().zip([count, puffs, puffs.min(64), puffs]) {
            pass.set_pipeline(step);
            pass.dispatch_workgroups((items as u32).div_ceil(64), 1, 1);
        }
    }

    /// Shadows of the body of the spray, into the near cascade.
    pub fn cast(&self, pass: &mut RenderPass, scene: &BindGroup) {
        pass.set_pipeline(&self.shadow);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &self.empty, &[]);
        pass.set_bind_group(2, &self.drawn, &[]);
        pass.draw_indirect(&self.indirect, 0);
    }

    pub fn draw(&self, pass: &mut RenderPass, scene: &BindGroup, light: &Light) {
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &light.group, &[]);
        pass.set_bind_group(2, &self.drawn, &[]);
        pass.set_blend_constant(Color {
            a: -VEIL,
            ..Color::TRANSPARENT
        });
        for (pipe, at) in [(&self.grain, 16), (&self.puff, 0)] {
            pass.set_pipeline(pipe);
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
        label: Some("loose snow"),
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

    /// What the graphics card made of a throw at `at`, seen from `eye`.
    struct Placed {
        eye: DVec3,
        ahead: Vec3,
        /// Place and radius, thickness and age, way and sky, facing and sun.
        puffs: Vec<[Vec4; 4]>,
        grains: Vec<Vec3>,
        /// Puffs in the order they are drawn.
        order: Vec<u32>,
    }

    impl Placed {
        /// Heights of the puffs and of the grains above the snow.
        fn heights(&self, hill: &TestHill) -> [Vec<f64>; 2] {
            let over = |p: Vec3| {
                let q = self.eye + p.as_dvec3();
                q.y - hill.height(q.x, q.z)
            };
            [
                self.puffs.iter().map(|p| over(p[0].truncate())).collect(),
                self.grains.iter().map(|p| over(*p)).collect(),
            ]
        }
    }

    /// Throws 70 ms of a hard stop, up and to the side.
    fn throw(g: &Gpu, p: &mut Particles, hill: &TestHill, at: DVec3, mass: f64) {
        let edge = [at + DVec3::Z * 0.4, at - DVec3::Z * 0.4];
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
        p.clear();
        p.emit_timed(
            &g.queue,
            hill,
            (0..5).map(throw).collect::<Vec<_>>().into_iter(),
        );
    }

    /// Snow `age` seconds after a ski threw it at `at`, with a skier whose hip
    /// is at `hip`.
    fn placed(g: &Gpu, p: &Particles, hill: &TestHill, at: DVec3, age: f64, hip: DVec3) -> Placed {
        let cfg = Settings {
            snowfall: 0.,
            storm: 0.,
            spindrift: 0.,
            medium: false,
            particles: 1.,
            ..Settings::default()
        };
        let eye = at + DVec3::new(0., 2., -4.);
        let view = View {
            eye,
            direction: (at - eye).normalize(),
            ..Default::default()
        };
        let mut enc = g.device.create_command_encoder(&Default::default());
        let subject = Subject {
            hip,
            head: hip + DVec3::Y,
            velocity: DVec3::ZERO,
        };
        p.place(
            g,
            &mut enc,
            &view,
            age,
            sun(),
            &cfg,
            DVec3::X * 2.,
            subject,
            hill,
            None,
        );
        let sources = [&p.indirect, &p.pieces[0], &p.pieces[1], &p.pieces[2]];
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
        let puffs = draws[1] as usize;
        Placed {
            eye,
            ahead: view.direction.as_vec3(),
            puffs: read(&copies[1])
                .as_chunks::<PUFF>()
                .0
                .iter()
                .take(puffs)
                .map(|p| bytemuck::pod_read_unaligned(p))
                .collect(),
            grains: read(&copies[2])
                .as_chunks::<FLAKE>()
                .0
                .iter()
                .take(draws[5] as usize)
                .map(|f| bytemuck::pod_read_unaligned(&f[..12]))
                .collect(),
            order: read(&copies[3])
                .as_chunks::<4>()
                .0
                .iter()
                .take(puffs)
                .map(|i| u32::from_ne_bytes(*i))
                .collect(),
        }
    }

    fn sun() -> Vec3 {
        Vec3::new(0.6, 0.6, 0.5).normalize()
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
            throw(&gpu, &mut p, &hill, at, mass);
            // Beside the spray, so that all of it is drawn.
            let hip = at - DVec3::X * 3.;
            // Pieces above 25 cm, and the height that one in ten is above.
            let tall = |age: f64| {
                let [puffs, grains] = placed(&gpu, &p, &hill, at, age, hip).heights(&hill);
                let mut all = [&puffs[..], &grains].concat();
                all.sort_by(f64::total_cmp);
                let high = all.iter().filter(|h| **h > 0.25).count();
                let top = all.get(all.len() * 9 / 10).copied().unwrap_or(0.);
                println!(
                    "{lane:?} {age} s: {} puffs, {} grains, {high} high, top {top:.2} m",
                    puffs.len(),
                    grains.len()
                );
                (puffs.len(), high, top)
            };
            let (puffs, early, _) = tall(0.2);
            assert!(puffs > 15 && early > 40, "{lane:?} throws a sheet");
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

    /// The player called flat white flakes goofy. Powder is a body with a sunny and a
    /// shaded side, drawn from far to near, and thin where it covers the skier.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn powder_is_a_lit_body_that_lets_the_skier_show() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        throw(&gpu, &mut p, &hill, at, 0.3);
        let aside = placed(&gpu, &p, &hill, at, 0.25, at - DVec3::X * 3.);

        // From far to near, to the depth of a slice, and every puff once.
        let deep = |i: &u32| aside.puffs[*i as usize][0].truncate().dot(aside.ahead);
        let mut near = f32::MAX;
        for i in &aside.order {
            assert!(deep(i) < near * 1.03, "{} m after {near} m", deep(i));
            near = near.min(deep(i));
        }
        let mut each = aside.order.clone();
        each.sort_unstable();
        assert!(aside.puffs.len() > 100 && each.iter().copied().eq(0..each.len() as u32));

        // The third of the puffs next to the sun against the third behind them.
        let mut lit: Vec<[f32; 2]> = (aside.puffs.iter())
            .map(|p| [p[0].truncate().dot(sun()), p[3].w])
            .collect();
        lit.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let third = lit.len() / 3;
        let light = |part: &[[f32; 2]]| part.iter().map(|p| p[1]).sum::<f32>() / part.len() as f32;
        let (shaded, sunny) = (light(&lit[..third]), light(&lit[2 * third..]));
        println!("sun on the near third {sunny:.2}, on the far third {shaded:.2}");
        assert!(sunny > 1.25 * shaded, "{sunny:.2} against {shaded:.2}");

        // The same snow with the skier right behind it.
        let mut middle = Vec3::ZERO;
        for p in &aside.puffs {
            middle += p[0].truncate() / aside.puffs.len() as f32;
        }
        let hip = aside.eye + middle.as_dvec3() * 1.25 - DVec3::Y * 0.5;
        let covered = placed(&gpu, &p, &hill, at, 0.25, hip);
        let back = (hip + DVec3::Y * 0.5 - aside.eye).as_vec3();
        let cover = |all: &Placed| -> f32 {
            (all.puffs.iter())
                .filter(|p| {
                    let q = p[0].truncate();
                    (q * back.length() / q.dot(back.normalize())).distance(back) < 0.2
                })
                .map(|p| p[1].x)
                .sum()
        };
        let (shown, hidden) = (cover(&covered), cover(&aside));
        println!("snow over the back {shown:.2}, without a skier there {hidden:.2}");
        assert!(hidden > 2. && shown < 0.25 * hidden, "{shown} of {hidden}");
    }
}
