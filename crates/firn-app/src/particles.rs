//! Thrown, blown and falling snow on the graphics card. Compute passes place
//! every piece from the age of its parcel, so a still needs no warm-up frames,
//! find out how the spray shades itself, and put its puffs in order. The puffs
//! are drawn soft, far to near, over the world and the solid grains, and into
//! the near shadow map as well. What others hide or what would only fill the
//! lens is left out, for the cost is in the pixels painted over and over.
mod powder;
mod sluff;

use crate::{
    camera::View,
    light::*,
    post::HDR,
    render::*,
    settings::Settings,
    spray::{self, Burst, FRAME_LIMIT, SIDE, Seed, SprayLooks},
};
use firn_sim::{
    air::Air,
    math::{Pose, smoothstep},
    snapshot::{RagdollBone, SKI_NODES, SkiSnap, SkierMode, Snapshot},
    snow::{SkiMark, Sluff, Spray, Thrown},
    terrain::Terrain,
};
use glam::{DVec2, DVec3, Vec3, Vec4};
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
const DEPTH_SLICES: usize = 256;
/// Alpha of the picture behind solid spray, below 0. `post.wgsl` knows it too.
const VEIL: f64 = 7.;

const SOURCES: usize = 440;
const DRIFT_QUADS: u32 = 8;
const LOADS: usize = 96;
/// Shared vertices keep the surface sampling cost below one query per
/// triangle. The shader reads this grid with a stride of FRONT_SIDE + 1.
const FRONT_SIDE: u16 = 32;
const FRONT: u32 = 6 * FRONT_SIDE as u32 * FRONT_SIDE as u32;

fn wave_indices() -> Vec<u16> {
    let mut indices = Vec::with_capacity(FRONT as usize);
    for row in 0..FRONT_SIDE {
        for col in 0..FRONT_SIDE {
            let a = row * (FRONT_SIDE + 1) + col;
            let b = a + FRONT_SIDE + 1;
            indices.extend([a, a + 1, b + 1, a, b + 1, b]);
        }
    }
    indices
}

/// Threshold in m/s and the share of fines the wind can lift. The blended
/// surface has no layer bond, so use its hardness as a proxy (weather/wind.rs).
/// On a crest even a light wind can tease out a few unbonded crystals.
fn loose(snow: firn_sim::snow::SurfaceDesc, exposure: f32) -> (f32, f32) {
    use firn_sim::snow::SurfaceKind::*;
    if snow.wetness > 0.02 || snow.depth <= 0. {
        return (0., 0.);
    }
    let fresh = snow.weight(Powder) + snow.weight(Hoar);
    let crest = exposure.max(0.);
    let threshold = (4.5 + 8.5 * snow.hardness - 3. * crest).max(1.6);
    let packed = snow.weight(WindPack) * 0.18 + snow.weight(Groomed) * 0.065;
    let cold = (0.6 - snow.temperature * 0.08).clamp(0., 1.);
    (
        (threshold + (1. - fresh) * 4.).max(1.6),
        (fresh + packed) * cold,
    )
}

pub struct Particles {
    falling: RenderPipeline,
    shaken: RenderPipeline,
    loads: u32,
    rollers: RenderPipeline,
    front: RenderPipeline,
    front_shadow: RenderPipeline,
    tumble: RenderPipeline,
    fronts: u32,
    wake: sluff::Wake,
    drift: RenderPipeline,
    sources: Buffer,
    streams: u32,
    rocks: Vec<(DVec3, f64)>,
    /// How far the wind has carried the falling snow, m, to the east and south.
    pub blown: DVec2,
    /// How large its flakes are, 1 in a storm.
    pub flake: f32,
    pub looks: SprayLooks,
    pub splash: crate::splash::Splash,
    seeds: Buffer,
    indirect: Buffer,
    /// Corners of the two triangles that every piece is drawn as.
    square: Buffer,
    wave: Buffer,
    grid: Buffer,
    bins: Buffer,
    #[cfg(test)]
    pieces: [Buffer; 3],
    params: Buffer,
    /// Places the pieces, lights the puffs, and sorts them in two steps.
    steps: [ComputePipeline; 4],
    #[cfg(not(target_arch = "wasm32"))]
    photo_order: ComputePipeline,
    inputs: BindGroup,
    empty: BindGroup,
    drawn: BindGroup,
    puff: RenderPipeline,
    powder: powder::Powder,
    cloud: RenderPipeline,
    shadow: RenderPipeline,
    grain: RenderPipeline,
    z_layout: BindGroupLayout,
    cached_z_id: u64,
    cached_z: Option<BindGroup>,
    cursor: usize,
    count: usize,
    /// Time of the last landing drawn, so a paused frame does not repeat it.
    landed: f64,
    /// When the fall began whose snow is flying, and when its last snow was thrown.
    fall: [f64; 2],
}

/// Who throws the snow, and where they are in it.
#[derive(Clone, Copy, Debug)]
pub struct Subject {
    pub hip: DVec3,
    pub velocity: DVec3,
    pub skis: [SkiPlace; 2],
}

/// Where a ski is, so that no grain is drawn coming up through it.
#[derive(Clone, Copy, Debug, Default)]
pub struct SkiPlace {
    pub pose: Pose,
    /// Half the length, and how far the ends turn up, m.
    pub half: f64,
    pub rise: f64,
}

impl SkiPlace {
    fn of(ski: &SkiSnap) -> Self {
        let ends = [ski.nodes[0], ski.nodes[SKI_NODES - 1]];
        Self {
            pose: ski.pose,
            half: ends.iter().map(|n| n.s.abs()).fold(0., f64::max),
            rise: ends.iter().map(|n| n.height).fold(0., f64::max),
        }
    }
}

impl Subject {
    pub fn of(s: &Snapshot) -> Self {
        let skis = [0, 1].map(|i| SkiPlace::of(&s.skis[i]));
        if s.mode == SkierMode::Crashed {
            return Self {
                hip: s.ragdoll[RagdollBone::Pelvis as usize].p,
                velocity: s.velocity,
                skis,
            };
        }
        Self {
            hip: s.com - DVec3::Y * 0.2,
            velocity: s.velocity,
            skis,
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
            40,
            BufferUsages::INDIRECT | BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let square = buffer(d, 12, BufferUsages::INDEX);
        g.queue
            .write_buffer(&square, 0, bytemuck::cast_slice(&[0u16, 1, 2, 2, 1, 3]));
        let wave = buffer(d, FRONT as usize * size_of::<u16>(), BufferUsages::INDEX);
        g.queue
            .write_buffer(&wave, 0, bytemuck::cast_slice(&wave_indices()));
        let params = buffer(d, 19 * size_of::<Vec4>(), BufferUsages::UNIFORM);
        let cells = CELLS.iter().product::<usize>();
        let grid = buffer(d, 32 + 4 * cells, BufferUsages::STORAGE);
        let bins = buffer(d, DEPTH_SLICES * size_of::<u32>(), BufferUsages::STORAGE);
        let order = buffer(d, PUFFS * 4, BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let stored = |read_only| BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let shared = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("snow transport"),
            entries: &std::array::from_fn::<_, 9, _>(|i| BindGroupLayoutEntry {
                binding: i as u32,
                visibility: ShaderStages::COMPUTE,
                ty: match i {
                    0 => uniform(),
                    _ => stored(i == 1),
                },
                count: None,
            }),
        });
        let transport = shader(
            d,
            concat!(
                include_str!("spawn.wgsl"),
                include_str!("particles/transport.wgsl")
            ),
        );
        let powder = powder::Powder::new(d, &shared, &transport);
        let compute = |entry: &str| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&stages(d, &[&shared])),
                module: &transport,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let steps = ["spawn", "shade", "sum", "sort"].map(compute);
        let inputs = bind(
            d,
            &shared,
            &[
                &params,
                &seeds,
                &puffs,
                &grains,
                &indirect,
                &grid,
                &bins,
                &order,
                &powder.kicks,
            ]
            .map(|b| b.as_entire_binding()),
        );
        let picture = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        };
        let sources = buffer(
            d,
            (1 + 3 * (SOURCES + LOADS) + sluff::ROLLS * 2) * size_of::<Vec4>(),
            BufferUsages::STORAGE,
        );
        let resources = layout(
            d,
            &[
                stored(true),
                stored(true),
                stored(true),
                stored(true),
                picture,
                BindingType::Sampler(SamplerBindingType::Filtering),
                stored(true),
                stored(true),
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D3,
                    multisampled: false,
                },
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
                sources.as_entire_binding(),
                powder.kicks.as_entire_binding(),
                BindingResource::TextureView(&powder.lit),
            ],
        );
        let module = shader(
            d,
            concat!(
                include_str!("light.wgsl"),
                include_str!("particles.wgsl"),
                include_str!("particles/cloud.wgsl")
            ),
        );
        let z_layout = layout(
            d,
            &[BindingType::Texture {
                sample_type: TextureSampleType::Depth,
                view_dimension: TextureViewDimension::D2,
                multisampled: true,
            }],
        );
        let lit = stages(d, &[scene, &light.layout, &resources]);
        let soft_lit = stages(d, &[scene, &light.layout, &resources, &z_layout]);
        // The shadow map cannot be read while it is drawn.
        let dummy = layout(d, &[]);
        let unlit = stages(d, &[scene, &dummy, &resources]);
        let make = |vs, fs, layout, state: ColorTargetState, depth, samples| {
            pipeline(
                d,
                &module,
                Some(layout),
                vs,
                Some((fs, state)),
                &[],
                depth,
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
            blown: Default::default(),
            flake: 1.,
            looks: Default::default(),
            splash: Default::default(),
            sources,
            streams: 0,
            rocks: Vec::new(),
            fronts: 0,
            wake: Default::default(),
            falling: make("falling", "falling_paint", &soft_lit, soft.clone(), None, 1),
            shaken: make("shaken", "shaken_paint", &soft_lit, soft.clone(), None, 1),
            loads: 0,
            rollers: make(
                "roller",
                "roller_paint",
                &lit,
                HDR.into(),
                Some((CompareFunction::GreaterEqual, true)),
                4,
            ),
            front: make(
                "front",
                "front_paint",
                &lit,
                HDR.into(),
                Some((CompareFunction::GreaterEqual, true)),
                4,
            ),
            front_shadow: pipeline(
                d,
                &module,
                Some(&unlit),
                "front_shadow",
                None,
                &[],
                Some((CompareFunction::GreaterEqual, true)),
                1,
            ),
            tumble: make("tumble", "tumble_paint", &soft_lit, soft.clone(), None, 1),
            drift: make("drift", "drift_paint", &soft_lit, soft.clone(), None, 1),
            powder,
            cloud: make("cloud", "cloud_paint", &soft_lit, soft.clone(), None, 1),
            puff: make("puff", "puff_paint", &soft_lit, soft, None, 1),
            shadow: make(
                "puff_shadow",
                "mask",
                &unlit,
                HDR.into(),
                Some((CompareFunction::GreaterEqual, true)),
                1,
            ),
            grain: make(
                "grain",
                "grain_paint",
                &lit,
                HDR.into(),
                Some((CompareFunction::GreaterEqual, true)),
                4,
            ),
            z_layout,
            cached_z_id: 0,
            cached_z: None,
            drawn,
            #[cfg(test)]
            pieces: [puffs, grains, order],
            seeds,
            indirect,
            square,
            wave,
            grid,
            bins,
            params,
            empty: bind(d, &dummy, &[]),
            steps,
            #[cfg(not(target_arch = "wasm32"))]
            photo_order: compute("orderStill"),
            inputs,
            cursor: 0,
            count: 0,
            landed: f64::NEG_INFINITY,
            fall: [f64::NEG_INFINITY; 2],
        }
    }

    pub fn clear(&mut self) {
        self.powder.clear();
        self.splash.clear();
        self.wake = Default::default();
        self.fronts = 0;
        self.count = 0;
        self.cursor = 0;
        self.landed = f64::NEG_INFINITY;
        self.fall = [f64::NEG_INFINITY; 2];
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
            let mut bursts = spray::gather(items, FRAME_LIMIT);
            for b in bursts.iter_mut().filter(|b| b.impact) {
                // A body that slides throws snow all the time. After a pause it hits anew.
                // Within a frame the throws are not in order.
                if !(-0.1..0.5).contains(&(b.time - self.fall[1])) {
                    self.fall[0] = b.time;
                }
                self.fall[1] = b.time.max(self.fall[0]);
                b.fresh = 1. - smoothstep(0.25, 0.5, b.time - self.fall[0]);
            }
            self.push(q, hill, &bursts);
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

    /// The splash of a fall into water, and the wake behind the body.
    pub fn splash(&mut self, q: &Queue, hill: &dyn Terrain, s: &Snapshot) {
        let bursts = self.splash.follow(s);
        self.push(q, hill, &bursts);
    }

    pub fn push(&mut self, q: &Queue, hill: &dyn Terrain, bursts: &[Burst]) {
        let start = bursts.len().saturating_sub(CAP);
        let data: Vec<Seed> = bursts[start..]
            .iter()
            .filter_map(|b| b.seed(&self.looks, hill))
            .collect();
        if data.is_empty() {
            return;
        }
        self.powder.thrown(&data);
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

    /// Loose snow at world-locked places across three nested scales around the
    /// eye, from near saltation snakes out to far ridge and slope sheets. The
    /// shader gates every stream by the shared travelling gusts and cross-fades
    /// the scales by vertex distance so nothing pops in at a fixed radius.
    pub fn drift(
        &mut self,
        q: &Queue,
        hill: &crate::ride::Hill,
        eye: DVec3,
        wind: DVec3,
        cfg: &Settings,
    ) {
        let mut data = [Vec4::ZERO; 1 + SOURCES * 3];
        self.streams = fill_drift_sources(&mut self.rocks, hill, eye, wind, cfg, &mut data);
        if self.streams > 0 {
            q.write_buffer(
                &self.sources,
                0,
                bytemuck::cast_slice(&data[..1 + self.streams as usize * 3]),
            );
        }
    }

    /// Just the loads still in the air, immediately before the sluff
    /// fingers. The GPU splits them into lumps and windblown fines.
    pub fn falling(
        &mut self,
        q: &Queue,
        eye: DVec3,
        events: &[crate::branches::Release],
        time: f64,
    ) {
        self.loads = 0;
        let mut data = Vec::new();
        for e in events.iter().rev() {
            let age = time - e.time;
            if age > 4. {
                break;
            }
            if age > e.flight + 0.67 || e.place.distance_squared(eye) > 65. * 65. {
                continue;
            }
            let seed = (e.place.x * 15. + e.place.z * 31.).rem_euclid(177.);
            data.push([
                (e.at(age.min(e.flight)) - eye)
                    .as_vec3()
                    .extend(e.mass as f32),
                e.wind.as_vec3().extend(age as f32),
                Vec4::new(e.flight as f32, e.height as f32, seed as f32, 0.),
            ]);
            if data.len() == LOADS {
                break;
            }
        }
        if !data.is_empty() {
            self.loads = data.len() as u32;
            let offset = 1 + 3 * (SOURCES + LOADS - data.len());
            q.write_buffer(
                &self.sources,
                (offset * size_of::<Vec4>()) as u64,
                bytemuck::cast_slice(&data),
            );
        }
    }

    /// The solid front, its shadow and the trailing powder read the same
    /// heads. The tiles hold the cut and the fallen debris, even on replay.
    pub fn sluff<'a>(
        &mut self,
        q: &Queue,
        eye: DVec3,
        slide: &Sluff,
        hill: &dyn Terrain,
        s: &Snapshot,
        marks: impl Iterator<Item = (&'a SkiMark, f32)>,
        reset: bool,
    ) {
        if reset {
            self.wake = Default::default();
        }
        let sliding = slide.mass() > 0.;
        let data = if sliding {
            self.wake.release(slide, s, eye, marks)
        } else if s.mode == SkierMode::Crashed {
            self.wake = Default::default();
            self.fronts = 0;
            return;
        } else {
            self.wake.fronts(hill, eye, s.time, marks)
        };
        let count = if sliding {
            firn_sim::snow::FINGERS
        } else {
            data.len()
        };
        self.fronts = data[..count]
            .iter()
            .rposition(|f| f[0].w > 0.)
            .map_or(0, |i| i as u32 + 1);
        if self.fronts == 0 {
            return;
        }
        q.write_buffer(
            &self.sources,
            ((1 + 3 * (SOURCES + LOADS)) * size_of::<Vec4>()) as u64,
            bytemuck::cast_slice(&data),
        );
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
        air: Air,
        subject: Subject,
        hill: &dyn Terrain,
        timer: Option<&crate::timing::Timer>,
    ) {
        let share = c.particles.clamp(0.2, 1.) * if c.medium { 0.4 } else { 1. };
        let copies = ((COPIES as f32 * share).round() as usize).max(4);
        let weather = WEATHER as f32 * share;
        let flakes = (weather * c.snowfall.clamp(0., 1.)) as usize;
        let count = self.count * copies + flakes;
        let wind = air.mean.as_vec3();
        let waves = air
            .waves(view.eye, time)
            .map(|wave| Vec4::from_array(wave.map(|v| v as f32)));
        let from_eye = |p: DVec3| (p - view.eye).as_vec3();
        let [a, b] = subject.skis.map(|ski| {
            [
                from_eye(ski.pose.p).extend(ski.half as f32),
                ski.pose.forward().as_vec3().extend(ski.rise as f32),
                ski.pose.left().as_vec3().extend(0.),
            ]
        });
        let data = [
            view.eye.as_vec3().extend(time as f32),
            Vec4::new(
                self.count as f32,
                copies as f32,
                flakes as f32,
                count as f32,
            ),
            Vec4::new(
                self.flake,
                air.gusts as f32,
                c.plume,
                air.swell(time) as f32,
            ),
            Vec4::new(wind.x, wind.z, self.blown.x as f32, self.blown.y as f32),
            from_eye(subject.hip).extend(1.),
            sun.extend(0.),
            view.direction.as_vec3().extend(c.snowfall),
            subject.velocity.as_vec3().extend(0.),
            waves[0],
            waves[1],
            waves[2],
            waves[3],
            a[0],
            a[1],
            a[2],
            b[0],
            b[1],
            b[2],
        ];
        g.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&data));
        g.queue.write_buffer(
            &self.indirect,
            0,
            bytemuck::cast_slice(&[6u32, 0, 0, 0, 0, 6, 0, 0, 0, 0]),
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
        let powder = self.powder.active(c, time);
        let header = [
            from_eye(DVec3::new(x, y, z)).extend(CELL as f32),
            Vec4::new(
                lean[0] as f32,
                lean[1] as f32,
                f32::from(powder),
                f32::from(!c.medium && !c.low),
            ),
        ];
        g.queue
            .write_buffer(&self.grid, 0, bytemuck::cast_slice(&header));
        if powder {
            enc.clear_buffer(&self.powder.kicks, 0, None);
        }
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
        if powder {
            self.powder.transport(&mut pass);
        }
    }

    /// Resolve ties left by the parallel scatter before blending a saved photo.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn order_still(&self, enc: &mut CommandEncoder) {
        if self.count == 0 {
            return;
        }
        let mut pass = enc.begin_compute_pass(&ComputePassDescriptor::default());
        pass.set_bind_group(0, &self.inputs, &[]);
        pass.set_pipeline(&self.photo_order);
        pass.dispatch_workgroups(DEPTH_SLICES as u32, 1, 1);
    }

    /// Shadows of the body of the spray, into the near cascade.
    pub fn cast(&self, pass: &mut RenderPass, scene: &BindGroup) {
        pass.set_pipeline(&self.shadow);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &self.empty, &[]);
        pass.set_bind_group(2, &self.drawn, &[]);
        pass.set_index_buffer(self.square.slice(..), IndexFormat::Uint16);
        pass.draw_indexed_indirect(&self.indirect, 0);
    }

    /// A slide can get well past the near cascade before coming to rest.
    pub fn cast_slide(&self, pass: &mut RenderPass, scene: &BindGroup) {
        if self.fronts > 0 {
            pass.set_pipeline(&self.front_shadow);
            pass.set_bind_group(0, scene, &[]);
            pass.set_bind_group(1, &self.empty, &[]);
            pass.set_bind_group(2, &self.drawn, &[]);
            pass.set_index_buffer(self.wave.slice(..), IndexFormat::Uint16);
            pass.draw_indexed(0..FRONT, 0, 0..self.fronts);
        }
    }

    /// Solid grains and clods in the 4× MSAA forward pass.
    pub fn draw_grains(&self, pass: &mut RenderPass, scene: &BindGroup, light: &Light) {
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &light.group, &[]);
        pass.set_bind_group(2, &self.drawn, &[]);
        pass.set_index_buffer(self.square.slice(..), IndexFormat::Uint16);
        pass.set_pipeline(&self.grain);
        pass.draw_indexed_indirect(&self.indirect, 20);
        if self.fronts > 0 {
            pass.set_pipeline(&self.rollers);
            pass.draw_indexed(0..6, 0, 0..self.fronts * 144);
            pass.set_pipeline(&self.front);
            pass.set_index_buffer(self.wave.slice(..), IndexFormat::Uint16);
            pass.draw_indexed(0..FRONT, 0, 0..self.fronts);
        }
    }

    /// Soft spray puffs in a 1× post-resolve pass with 4-sample MSAA soft-particle depth fading.
    pub fn draw_puffs(
        &mut self,
        d: &Device,
        pass: &mut RenderPass,
        t: &crate::post::Targets,
        scene: &BindGroup,
        light: &Light,
    ) {
        if self.cached_z_id != t.id {
            self.cached_z = Some(bind(
                d,
                &self.z_layout,
                &[BindingResource::TextureView(&t.depth)],
            ));
            self.cached_z_id = t.id;
        }
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &light.group, &[]);
        pass.set_bind_group(2, &self.drawn, &[]);
        pass.set_bind_group(3, self.cached_z.as_ref().unwrap(), &[]);
        pass.set_blend_constant(Color {
            a: -VEIL,
            ..Color::TRANSPARENT
        });
        pass.set_index_buffer(self.square.slice(..), IndexFormat::Uint16);
        if self.streams > 0 {
            pass.set_pipeline(&self.drift);
            pass.draw_indexed(0..6, 0, 0..self.streams * DRIFT_QUADS);
        }
        if self.loads > 0 {
            pass.set_pipeline(&self.falling);
            pass.draw_indexed(0..6, 0, 0..self.loads * 24);
            pass.set_pipeline(&self.shaken);
            pass.draw_indexed(0..6, 0, 0..self.loads * 3);
        }
        if self.fronts > 0 {
            pass.set_pipeline(&self.tumble);
            pass.draw_indexed(0..6, 0, 0..self.fronts * 32);
        }
        // The four corners collapse off screen when there is no powder.
        pass.set_pipeline(&self.cloud);
        pass.draw_indexed(0..6, 0, 0..1);
        pass.set_pipeline(&self.puff);
        pass.draw_indexed_indirect(&self.indirect, 0);
    }
}

fn fill_drift_sources(
    rocks: &mut Vec<(DVec3, f64)>,
    hill: &crate::ride::Hill,
    eye: DVec3,
    wind: DVec3,
    cfg: &Settings,
    data: &mut [Vec4; 1 + SOURCES * 3],
) -> u32 {
    if wind.length_squared() < 2.6 * 2.6 || cfg.spindrift <= 0. {
        return 0;
    }
    let bearing = ((-wind.x).atan2(wind.z) / std::f64::consts::FRAC_PI_4).round() as i32 & 7;
    let along = wind.normalize();
    rocks.clear();
    hill.obstacles(eye.x, eye.z, 46., &mut |o| {
        if o.kind == firn_sim::terrain::ObstacleKind::Rock && o.radius > 0.38 {
            rocks.push(((o.position - eye).with_y(0.), o.radius));
        }
    });
    data[0] = Vec4::W * cfg.spindrift;
    // World-locked grids of increasingly long streams. Each entry gives
    // the cell size, source radius and upwind shift, in metres.
    let tiers: [(f64, f64, f64); 3] = if cfg.medium {
        [(5., 33., 6.), (15., 88., 12.), (34., 190., 22.)]
    } else {
        [(4.2, 37., 7.), (12.5, 102., 15.), (28., 236., 26.)]
    };
    let mut streams = 0u32;
    'tiers: for (tier, (step, outer, upwind)) in tiers.into_iter().enumerate() {
        // Cover the whole disc even when the grid centre rounds away from a source.
        let radius = (outer / step).ceil() as i32;
        let center_x = eye.x - along.x * upwind;
        let center_z = eye.z - along.z * upwind;
        let gx0 = (center_x / step).round() as i32;
        let gz0 = (center_z / step).round() as i32;
        for j in -radius..=radius {
            for i in -radius..=radius {
                if streams as usize >= SOURCES {
                    break 'tiers;
                }
                let gx = gx0 + i;
                let gz = gz0 + j;
                let seed_key = ((gx as u64).wrapping_mul(0x9e37_79b9))
                    ^ ((gz as u64).wrapping_mul(0x85eb_ca6b))
                    ^ ((tier as u64).wrapping_mul(0xc2b2_ae35));
                let mut rng = firn_sim::math::Pcg32::new(seed_key, (tier as u64) * 17 + 3);
                let x = (gx as f64 + rng.range(-0.46, 0.46)) * step;
                let z = (gz as f64 + rng.range(-0.46, 0.46)) * step;
                let margin = outer - (x - center_x).hypot(z - center_z);
                if margin <= 0. {
                    continue;
                }
                let rel_y = hill.height(x, z) - eye.y;
                // Sparse world-locked thinning leaves natural gaps between saltation
                // snakes while keeping ridge crests and rock wakes well-fed.
                let chance = rng.unit();
                let (relief, canopy, rock_share, cliff) =
                    hill.world().map_or((0., 0., 0., false), |w| {
                        let site = w.land(x, z);
                        let exp = f32::from(site.exposure[bearing as usize]) / 127.;
                        // `exposure` is negative on any downwind-facing slope; local
                        // curvature distinguishes convex ribs/ridges from sheltered hollows.
                        let rel = (-site.curvature * 3.2 + 0.45 * exp.max(0.)).clamp(-1., 1.);
                        (rel, site.tree_density, site.rock, site.slope > 0.82)
                    });
                // Bare rock and cliff faces have no loose snow to lift.
                if canopy >= 0.75 || rock_share >= 0.28 || cliff {
                    continue;
                }
                let keep = 0.50 + 0.26 * relief.max(0.) - 0.24 * (-relief).max(0.);
                if chance > f64::from(keep.clamp(0.18, 0.82)) {
                    continue;
                }
                let (threshold, raw_supply) = loose(hill.appearance(x, z), relief);
                let supply = raw_supply * (1. - rock_share * 3.5).clamp(0., 1.);
                if supply <= 0. {
                    continue;
                }
                let at = 1 + streams as usize * 3;
                data[at] = Vec4::new((x - eye.x) as f32, (z - eye.z) as f32, threshold, supply);
                // A long strand can still cross the view when its source leaves
                // the disc. Taper all its links together over the last cell.
                let open =
                    smoothstep(0., step, margin) * (1. - smoothstep(0.08, 0.75, canopy.into()));
                data[at + 1] = Vec4::new(relief, rng.unit() as f32, rel_y as f32, open as f32);
                // Closest boulder along near streams. Pack the scale tier in w.
                let mut rock_vec = Vec4::new(0., 0., 0., tier as f32);
                if tier == 0 {
                    let start = DVec3::new(x - eye.x, 0., z - eye.z);
                    let mut closest = 1.6;
                    for &(rock, r) in rocks.iter() {
                        let to = rock - start;
                        let off = (to - along * to.dot(along).clamp(-1., 15.)).length() - r;
                        if off < closest {
                            closest = off;
                            rock_vec = Vec4::new(rock.x as f32, rock.z as f32, r as f32, 0.);
                        }
                    }
                }
                data[at + 2] = rock_vec;
                streams += 1;
            }
        }
    }
    streams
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

    #[test]
    fn only_dry_fines_feed_the_drift() {
        use firn_sim::snow::{SurfaceDesc, SurfaceKind::*};
        let mut cold = SurfaceDesc::of(Powder);
        cold.hardness = 0.05;
        assert!(loose(cold, 1.).0 < loose(cold, 0.).0);
        assert!(loose(cold, 0.).1 > 10. * loose(SurfaceDesc::of(Groomed), 0.).1);
        for kind in [Rock, Ice, Crust, Wet] {
            assert_eq!(loose(SurfaceDesc::of(kind), 1.).1, 0.);
        }
        cold.wetness = 0.25;
        assert_eq!(loose(cold, 1.).1, 0.);
    }

    #[test]
    fn world_locked_drift_spans_all_three_scales() {
        let hill = crate::ride::Hill::Fixture(TestHill::default().into());
        let wind = DVec3::new(3., 0., 13.);
        let cfg = Settings {
            medium: false,
            ..Settings::default()
        };
        let eye_a = DVec3::new(Lane::Powder.centre(), 0., 300.);
        let eye_b = eye_a + DVec3::new(0.9, -0.4, 1.3);
        let mut rocks = Vec::new();
        let mut data_a = [Vec4::ZERO; 1 + SOURCES * 3];
        let mut data_b = [Vec4::ZERO; 1 + SOURCES * 3];
        let n_a = fill_drift_sources(&mut rocks, &hill, eye_a, wind, &cfg, &mut data_a);
        let n_b = fill_drift_sources(&mut rocks, &hill, eye_b, wind, &cfg, &mut data_b);
        assert!(n_a > 45 && (n_a as usize) <= SOURCES);
        assert!(n_b > 45);

        let mut tiers_seen = [false; 3];
        let mut max_dist = 0.0_f32;
        let mut world_a = Vec::new();
        for k in 0..n_a as usize {
            let rel = data_a[1 + k * 3];
            let tier = data_a[1 + k * 3 + 2].w.round() as usize;
            tiers_seen[tier] = true;
            max_dist = max_dist.max(rel.x.hypot(rel.y));
            if tier == 0 && rel.x.hypot(rel.y) < 18. {
                world_a.push((
                    eye_a.x as f32 + rel.x,
                    eye_a.z as f32 + rel.y,
                    data_a[1 + k * 3 + 1].y,
                ));
            }
        }
        assert_eq!(
            tiers_seen,
            [true, true, true],
            "all three drift scales populate"
        );
        assert!(
            max_dist > 160.,
            "far drift reaches well beyond old 33 m ring: {max_dist}"
        );

        let world_b: Vec<_> = (0..n_b as usize)
            .map(|k| {
                let rel = data_b[1 + k * 3];
                (
                    eye_b.x as f32 + rel.x,
                    eye_b.z as f32 + rel.y,
                    data_b[1 + k * 3 + 1].y,
                )
            })
            .collect();
        for &(wx, wz, seed) in &world_a {
            let stayed = world_b.iter().any(|&(bx, bz, bseed)| {
                (wx - bx).hypot(wz - bz) < 2e-3 && (seed - bseed).abs() < 1e-6
            });
            assert!(
                stayed,
                "near source at ({wx}, {wz}) slid or popped when eye moved"
            );
        }

        // Follow one near strand to the edge of its source disc (37 m
        // radius, centred 7 m upwind). Its links should fade before culling.
        let (x, z, _) = world_a[0];
        let source = DVec3::new(x.into(), 0., z.into());
        let mut weight = |distance: f64| {
            let eye = source + wind.normalize() * (distance + 7.);
            let n = fill_drift_sources(&mut rocks, &hill, eye, wind, &cfg, &mut data_a);
            data_a[1..1 + n as usize * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .find_map(|s| {
                    let p = eye + DVec3::new(s[0].x.into(), 0., s[0].y.into());
                    (s[2].w == 0. && p.distance(source) < 0.001).then_some(s[1].w)
                })
        };
        assert_eq!(weight(32.), Some(1.));
        assert!((weight(34.9).unwrap() - 0.5).abs() < 0.001);
        assert!(weight(36.9).unwrap() < 0.002);
        assert!(weight(37.1).is_none());

        assert_eq!(
            fill_drift_sources(&mut rocks, &hill, eye_a, DVec3::X * 1.5, &cfg, &mut data_a),
            0
        );
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn calm_blue_skies_clear_the_previous_streams() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut particles = Renderer::new(&g, TextureFormat::Rgba8UnormSrgb).particles;
        let hill = crate::ride::Hill::Fixture(TestHill::default().into());
        let p = DVec3::new(Lane::Powder.centre(), 0., 200.);
        let presets = firn_sim::weather::presets();
        for (preset, expected) in [(2, true), (0, false)] {
            particles.drift(
                &g.queue,
                &hill,
                p,
                Air::of(&presets[preset]).mean,
                &Settings::default(),
            );
            assert_eq!(particles.streams > 0, expected);
        }
    }

    /// What the graphics card made of a throw at `at`, seen from `eye`.
    struct Placed {
        eye: DVec3,
        ahead: Vec3,
        /// Place and radius, thickness and age, half its length and sky, facing and sun.
        puffs: Vec<[Vec4; 4]>,
        grains: Vec<Vec3>,
        /// Puffs in the order they are drawn.
        order: Vec<u32>,
    }

    impl Placed {
        /// The puffs that the camera draws. The others are buried behind them.
        fn drawn(&self) -> impl Iterator<Item = &[Vec4; 4]> {
            self.puffs.iter().filter(|p| p[3].w >= 0.)
        }

        /// Snow within `r` of a point, as seen from the camera.
        fn over(&self, point: DVec3, r: f32) -> f32 {
            let back = (point - self.eye).as_vec3();
            (self.drawn())
                .filter(|p| {
                    let q = p[0].truncate();
                    let near = q.dot(back.normalize());
                    near > 0. && (q * back.length() / near).distance(back) < r
                })
                .map(|p| p[1].x)
                .sum()
        }

        /// Height of each puff above the snow, and how much of the picture it covers.
        fn body(&self, hill: &TestHill) -> Vec<(f64, f64)> {
            (self.puffs.iter())
                .map(|p| (self.height(p[0].truncate(), hill), f64::from(cover(p))))
                .collect()
        }

        fn height(&self, p: Vec3, hill: &TestHill) -> f64 {
            let q = self.eye + p.as_dvec3();
            q.y - hill.height(q.x, q.z)
        }

        /// Height that nine tenths of the body stay below.
        fn top(&self, hill: &TestHill) -> f64 {
            let mut body = self.body(hill);
            body.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut left = 0.9 * body.iter().map(|b| b.1).sum::<f64>();
            let top = body.iter().find(|b| {
                left -= b.1;
                left <= 0.
            });
            top.map_or(0., |b| b.0)
        }
    }

    /// Optical depth of a puff times its area.
    fn cover(p: &[Vec4; 4]) -> f32 {
        let r = p[0].w;
        3.1 * p[1].x * r * (r + p[2].truncate().length())
    }

    /// What a ski throws.
    #[derive(Clone, Copy)]
    struct Throw {
        velocity: DVec3,
        mass: f64,
        steps: usize,
    }

    /// 70 ms of a hard stop, up and to the side.
    const STOP: Throw = Throw {
        velocity: DVec3::new(4.5, 2.5, 1.),
        mass: 0.3,
        steps: 5,
    };

    /// Throws in steps of 14 ms, the last of them at time 0.
    fn throw(g: &Gpu, p: &mut Particles, hill: &TestHill, at: DVec3, what: Throw) {
        let edge = [at + DVec3::Z * 0.4, at - DVec3::Z * 0.4];
        let throw = |i: usize| {
            let parcel = Parcel {
                position: at,
                velocity: what.velocity,
                mass: what.mass,
                density: 120.,
                age: 0.,
            };
            let thrown = Thrown {
                parcel,
                edge,
                previous_edge: edge,
                span: 0.014,
            };
            (i as f64 * -0.014, thrown)
        };
        p.clear();
        p.emit_timed(
            &g.queue,
            hill,
            (0..what.steps)
                .rev()
                .map(throw)
                .collect::<Vec<_>>()
                .into_iter(),
        );
    }

    /// Snow `age` seconds after a ski threw it at `at`, with a skier whose hip
    /// is at `hip`.
    fn placed(g: &Gpu, p: &Particles, hill: &TestHill, at: DVec3, age: f64, hip: DVec3) -> Placed {
        let subject = Subject {
            hip,
            velocity: DVec3::ZERO,
            skis: Default::default(),
        };
        let eye = at + DVec3::new(0., 2., -4.);
        seen(g, p, hill, [eye, at], age, subject)
    }

    /// The same from an `eye` that looks at a point.
    fn seen(
        g: &Gpu,
        p: &Particles,
        hill: &TestHill,
        [eye, at]: [DVec3; 2],
        age: f64,
        subject: Subject,
    ) -> Placed {
        let air = Air {
            mean: DVec3::X * 2.,
            ..Air::default()
        };
        in_air(g, p, hill, [eye, at], age, subject, air)
    }

    fn in_air(
        g: &Gpu,
        p: &Particles,
        hill: &TestHill,
        [eye, at]: [DVec3; 2],
        age: f64,
        subject: Subject,
        air: Air,
    ) -> Placed {
        let cfg = Settings {
            snowfall: 0.,
            storm: 0.,
            spindrift: 0.,
            medium: false,
            particles: 1.,
            ..Settings::default()
        };
        placed_with(g, p, hill, [eye, at], age, subject, air, cfg)
    }

    fn placed_with(
        g: &Gpu,
        p: &Particles,
        hill: &TestHill,
        [eye, at]: [DVec3; 2],
        age: f64,
        subject: Subject,
        air: Air,
        cfg: Settings,
    ) -> Placed {
        let view = View {
            eye,
            direction: (at - eye).normalize(),
            ..Default::default()
        };
        let mut enc = g.device.create_command_encoder(&Default::default());
        p.place(
            g,
            &mut enc,
            &view,
            age,
            sun(),
            &cfg,
            air,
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
                .take(draws[6] as usize)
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn still_spray_keeps_its_order_across_opposite_scatter_orders() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        p.count = 1;
        let write = |b: &Buffer, bytes: &[u8]| gpu.queue.write_buffer(b, 0, bytes);
        let mut cfg = [Vec4::ZERO; 13];
        cfg[7] = Vec4::Z;
        write(&p.params, bytemuck::cast_slice(&cfg));
        // Two disjoint depth slices with empty bins between them. The
        // second pair shares a centre but has different optical depth.
        let mut bins = [5u32; DEPTH_SLICES];
        bins[..3].fill(3);
        write(&p.bins, bytemuck::cast_slice(&bins));
        let mut puffs = [[Vec4::ZERO; 4]; 5];
        for (puff, z) in puffs.iter_mut().zip([4., 4.02, 4.01, 2., 2.]) {
            puff[0].z = z;
        }
        puffs[4][1].x = 0.5;
        write(&p.pieces[0], bytemuck::cast_slice(&puffs));
        for scattered in [[0u32, 1, 2, 3, 4], [2, 1, 0, 4, 3]] {
            write(&p.pieces[2], bytemuck::cast_slice(&scattered));
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            p.order_still(&mut enc);
            let out = buffer(&gpu.device, size_of_val(&scattered), BufferUsages::MAP_READ);
            enc.copy_buffer_to_buffer(&p.pieces[2], 0, &out, 0, out.size());
            gpu.queue.submit([enc.finish()]);
            out.map_async(MapMode::Read, .., |r| r.unwrap());
            gpu.device.poll(PollType::wait_indefinitely()).unwrap();
            let ordered = out.get_mapped_range(..).unwrap();
            assert_eq!(bytemuck::cast_slice::<_, u32>(&ordered), &[1, 2, 0, 4, 3]);
        }
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn snowfall_keeps_its_place_when_a_ski_throws_spray() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let at = DVec3::new(20., hill.height(20., 200.), 200.);
        let flakes = |p: &Particles| {
            // Three reductions from full detail give an odd 27 copies
            // per parcel. Compare at the same instant after the spray dies.
            let cfg = Settings {
                snowfall: 1.,
                medium: false,
                particles: 0.75_f32.powi(3),
                ..Settings::default()
            };
            let mut grains = placed_with(
                &gpu,
                p,
                &hill,
                [at + DVec3::Y * 2., at],
                10.,
                Subject::of(&Snapshot::default()),
                Air::default(),
                cfg,
            )
            .grains;
            grains.sort_by(|a, b| {
                a.x.total_cmp(&b.x)
                    .then(a.y.total_cmp(&b.y))
                    .then(a.z.total_cmp(&b.z))
            });
            grains
        };
        let clear = flakes(&p);
        assert!(clear.len() > 1000);
        let near = clear.iter().filter(|p| p.length() < 3.).count();
        eprintln!("{near} of {} flakes within three metres", clear.len());
        assert!(near * 10 > clear.len());
        throw(&gpu, &mut p, &hill, at, Throw { steps: 1, ..STOP });
        assert_eq!(p.count, 1);
        let after = flakes(&p);
        assert_eq!(clear.len(), after.len());
        assert!(clear == after, "the same flakes moved to a different layer");
    }

    #[test]
    fn crosswind_lifts_the_spray_from_a_dry_edge() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut particles = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut measure = |lane: Lane| {
            let x = lane.centre();
            let at = DVec3::new(x, hill.height(x, 200.) + 0.2, 200.);
            throw(&gpu, &mut particles, &hill, at, STOP);
            let eye = at + DVec3::new(0., 2., -9.);
            let hip = at - DVec3::X * 4.;
            let subject = Subject {
                hip,
                velocity: DVec3::ZERO,
                skis: Default::default(),
            };
            [-10., 0., 10.].map(|speed| {
                let wind = Air {
                    mean: DVec3::X * speed,
                    ..Air::default()
                };
                let shot = in_air(&gpu, &particles, &hill, [eye, at], 0.18, subject, wind);
                assert!(!shot.puffs.is_empty());
                let x = shot.puffs.iter().map(|p| p[0].x).sum::<f32>() / shot.puffs.len() as f32;
                let top = shot.top(&hill);
                println!("{lane:?}, {speed} m/s crosswind, centre {x:.3} m, top {top:.3} m");
                (x, top)
            })
        };
        let dry = measure(Lane::Groomed);
        let ice = measure(Lane::Ice);
        let [left, still, right] = dry;
        assert!(left.1.min(right.1) > still.1 + 0.06, "{dry:?}, ice {ice:?}");
        assert!(
            left.0 < still.0 - 0.14 && right.0 > still.0 + 0.14,
            "{dry:?}"
        );
        // Ice chips drift, but a crosswind should not loft them like loose snow.
        for (_, top) in [ice[0], ice[2]] {
            assert!((top - ice[1].1).abs() < 0.04, "{ice:?}");
        }
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn powder_keeps_the_gust_it_was_thrown_into() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let x = Lane::Powder.centre();
        let at = DVec3::new(x, hill.height(x, 200.) + 0.2, 200.);
        throw(&gpu, &mut p, &hill, at, Throw { steps: 1, ..STOP });
        let age = 0.48;
        let air = (0..128)
            .map(|seed| Air {
                mean: DVec3::X * 15.,
                gusts: 0.7,
                change: 0.,
                seed,
            })
            .find(|a| a.at(at, 0.).distance(a.at(at, age)) > 5.)
            .unwrap();
        let eye = at + DVec3::new(0., 2., -9.);
        let hip = at - DVec3::X * 4.;
        let subject = Subject {
            hip,
            velocity: DVec3::ZERO,
            skis: Default::default(),
        };
        let centre = |wind| {
            let shot = in_air(&gpu, &p, &hill, [eye, at], age, subject, wind);
            assert!(shot.grains.len() > 10);
            shot.grains.iter().copied().sum::<Vec3>() / shot.grains.len() as f32
        };
        let steady = |mean| Air {
            mean,
            ..Air::default()
        };
        let launch = centre(steady(air.at(at, 0.)));
        let later = centre(steady(air.at(at, age)));
        let actual = centre(air);
        assert!(launch.distance(later) > 0.1);
        assert!(
            actual.distance(launch) < 0.04,
            "{actual} vs {launch} and {later}"
        );
    }

    /// The volume is built from timestamps and fixed-point contributions.
    /// A seek, including a different offset in the throw ring, gets exactly
    /// the same half-float light and density as the first frame.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn powder_volume_is_lit_settles_and_rebuilds_on_seek() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let x = Lane::Powder.centre();
        let at = DVec3::new(x, hill.height(x, 200.) + 0.02, 200.);
        let hip = at - DVec3::X * 2.;
        let read = |p: &Particles, age| {
            placed(&gpu, p, &hill, at, age, hip);
            let field = &p.powder.volume;
            let size = field.size();
            let bytes = CELLS.iter().product::<usize>() * 8;
            let out = buffer(&gpu.device, bytes, BufferUsages::MAP_READ);
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(
                field.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &out,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size.width * 8),
                        rows_per_image: Some(size.height),
                    },
                },
                size,
            );
            gpu.queue.submit([enc.finish()]);
            out.map_async(MapMode::Read, .., |r| r.unwrap());
            gpu.device.poll(PollType::wait_indefinitely()).unwrap();
            bytemuck::cast_slice::<u8, [u16; 4]>(&out.get_mapped_range(..).unwrap()).to_vec()
        };
        throw(&gpu, &mut p, &hill, at, STOP);
        let cloud = read(&p, 0.18);
        // Positive finite half floats sort in their unsigned bit order.
        let occupied: Vec<_> = cloud.iter().filter(|v| v[0] != 0).collect();
        assert!(occupied.len() > 24, "{} powder cells", occupied.len());
        assert!(
            occupied
                .iter()
                .all(|v| v[0] < 0x7c00 && v[1] > 0 && v[2] > 0)
        );
        assert!(occupied.iter().any(|v| v[0] > v[1] && v[0] > v[2]));
        assert!(read(&p, 0.98).iter().all(|v| v[0] == 0));
        assert!(!p.powder.active(&Settings::default(), 1.1));
        // A longer history shifts the same live throws along the ring.
        throw(
            &gpu,
            &mut p,
            &hill,
            at,
            Throw {
                steps: STOP.steps + 1,
                ..STOP
            },
        );
        // Expire just the added throw by moving its launch time back.
        gpu.queue
            .write_buffer(&p.seeds, 12, bytemuck::bytes_of(&-10.0_f32));
        assert!(cloud == read(&p, 0.18), "the wake changed on a seek");
        p.clear();
        assert!(!p.powder.active(&Settings::default(), 0.));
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
            throw(&gpu, &mut p, &hill, at, Throw { mass, ..STOP });
            // Beside the spray, so that all of it is drawn.
            let hip = at - DVec3::X * 3.;
            // What covers the picture above 25 cm, body and grains, and the top of the body.
            let tall = |age: f64| {
                let seen = placed(&gpu, &p, &hill, at, age, hip);
                let high = |h: f64| h > 0.25;
                let body: f64 = (seen.body(&hill).iter())
                    .filter(|b| high(b.0))
                    .map(|b| b.1)
                    .sum();
                let grains = (seen.grains.iter())
                    .filter(|p| high(seen.height(**p, &hill)))
                    .count();
                let top = seen.top(&hill);
                println!(
                    "{lane:?} {age} s: {} puffs, {} grains, high {body:.3} m² and {grains}, top {top:.2} m",
                    seen.puffs.len(),
                    seen.grains.len()
                );
                (body, grains, top)
            };
            let (body, grains, _) = tall(0.2);
            assert!(body > 0.005 && grains > 40, "{lane:?} throws a sheet");
            let mut before = (body, grains);
            for age in [0.5, 0.7, 0.9, 1.1] {
                let (body, grains, _) = tall(age);
                assert!(
                    body <= before.0 && grains <= before.1,
                    "{lane:?} rises again at {age} s"
                );
                before = (body, grains);
            }
            // Fading out in the air is smoke. A little of the finest snow may.
            let (late, _, _) = tall(0.9);
            let (still, few, _) = tall(1.3);
            assert!(
                late < 0.15 * body && still < 0.08 * body && few * 12 <= grains,
                "{lane:?}: {late} and {still} of {body} m² and {few} of {grains} grains hang"
            );
        }
    }

    /// Playtest: "too dense and too stuck to a single edge". It is packed right at the ski only, one
    /// sees the slope through the rest, it comes from under the whole ski, some of it rolls over
    /// the ski, and all of it stays behind.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn powder_is_a_veil_that_leaves_the_ski() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        // A turn at 47 km/h.
        let ski = 13.;
        let what = Throw {
            velocity: DVec3::new(3.5, 3., 0.38 * ski),
            mass: 0.09,
            steps: 5,
        };
        throw(&gpu, &mut p, &hill, at, what);
        let away = at - DVec3::X * 3.;
        let look = |age: f64| {
            let seen = placed(&gpu, &p, &hill, at, age, away);
            let all = seen.puffs.iter().map(cover).sum::<f32>();
            let middle = |f: &dyn Fn(Vec3) -> f32| {
                let sum = seen.puffs.iter().map(|p| cover(p) * f(p[0].truncate()));
                sum.sum::<f32>() / all
            };
            let from = (at - seen.eye).as_vec3();
            let place = Vec3::new(middle(&|q| q.x), middle(&|q| q.y), middle(&|q| q.z));
            let wide = middle(&|q| (q.x - place.x).powi(2)).sqrt();
            let still = middle(&|q| f32::from(q.x < from.x + 0.1));
            let over = seen.over(seen.eye + place.as_dvec3(), 0.2);
            println!(
                "{age} s: {over:.2} thick, {:.2} m on, {wide:.2} m wide, {still:.2} over the ski",
                place.z - from.z
            );
            (over, f64::from(place.z - from.z), wide, still)
        };
        let (young, _, start, _) = look(0.);
        let (old, on, wide, over) = look(0.25);
        assert!(young > 2., "{young}: nothing to see at the ski");
        assert!(old < 1., "{old}: the slope is hidden");
        assert!(start > 0.04, "all from one line: {start} m");
        assert!(wide > 2.5 * start, "it does not spread");
        assert!((0.08..0.6).contains(&over), "{over} rolls over the ski");
        assert!(on < 0.4 * ski * 0.25, "it rides along: {on} m");
    }

    /// From the helmet one looks down on the top sheets.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn no_grain_comes_up_through_a_ski() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z);
        let n = hill.surface(at.x, at.z).normal();
        let along = DVec3::X.cross(n).normalize();
        let span = 0.014;
        for slip in [0., 1.5, 4.] {
            // Both skis throw to the left, the right one towards the other.
            let velocity = along * 25. + DVec3::X * slip;
            let skis = [0.15, -0.15].map(|x| SkiPlace {
                pose: Pose {
                    p: at + DVec3::X * x,
                    q: glam::DQuat::from_mat3(&glam::DMat3::from_cols(DVec3::X, n, along)),
                },
                half: 0.89,
                rise: 0.,
            });
            let thrown = (-20..=0).flat_map(|i| {
                skis.map(|ski| {
                    let time = f64::from(i) * span;
                    let rim = ski.pose.p + velocity * time + DVec3::X * 0.06 + n * 0.018;
                    let edge = [rim + along * 0.8, rim - along * 0.8];
                    let parcel = Parcel {
                        position: rim,
                        velocity: along * 9.5 + DVec3::X * (1.3 + 0.82 * slip) + n * 1.2,
                        mass: 0.05,
                        density: 300.,
                        age: 0.,
                    };
                    let previous_edge = edge.map(|q| q - velocity * span);
                    let thrown = Thrown {
                        parcel,
                        edge,
                        previous_edge,
                        span,
                    };
                    (time, thrown)
                })
            });
            p.clear();
            p.emit_timed(&gpu.queue, &hill, thrown.collect::<Vec<_>>().into_iter());
            let subject = Subject {
                hip: at - DVec3::X * 3.,
                velocity,
                skis,
            };
            let eye = at + DVec3::new(0., 2., -4.);
            let seen = seen(&gpu, &p, &hill, [eye, at], 0., subject);
            let mut over = [0; 2];
            let mut beside = 0;
            for grain in &seen.grains {
                let q = seen.eye + Vec3::new(grain[0], grain[1], grain[2]).as_dvec3() - at;
                // Just above the top sheets.
                if q.dot(along).abs() > 0.8 || q.dot(n) > 0.05 {
                    continue;
                }
                let on = skis.map(|ski| (q.x - (ski.pose.p.x - at.x)).abs() < 0.05);
                over[0] += usize::from(on[0]);
                over[1] += usize::from(on[1]);
                beside += usize::from(!on[0] && !on[1]);
            }
            println!("slip {slip} m/s: {over:?} over the skis, {beside} beside them");
            assert!(over[0] + over[1] <= beside / 20, "at {slip} m/s");
            assert!(beside > 20, "{beside} at {slip} m/s");
        }
    }

    /// Three things a ski does in deep snow, with the speeds and the snow that the simulation has
    /// for them in the player's run of 24 December: running straight, a gentle turn and a slash. All
    /// of them threw the same hedge.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_slash_throws_a_tall_sheet_and_a_gentle_turn_a_low_one() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        let mut look = |aside: f64, up: f64, mass: f64| {
            let velocity = DVec3::new(aside, up, 4.);
            let steps = 15;
            let what = Throw {
                velocity,
                mass,
                steps,
            };
            throw(&gpu, &mut p, &hill, at, what);
            let seen = [0.1, 0.2, 0.3, 0.4]
                .map(|age| placed(&gpu, &p, &hill, at, age, at - DVec3::X * 3.));
            let top = seen.iter().map(|s| s.top(&hill)).fold(0., f64::max);
            let body = seen[0].body(&hill).iter().map(|b| b.1).sum::<f64>();
            println!("aside {aside} m/s, {mass} kg: {top:.2} m high, {body:.3} m²");
            (top, body)
        };
        let straight = look(1.3, 2.4, 0.009);
        let gentle = look(2.6, 2.7, 0.025);
        let slash = look(4.7, 4.2, 0.16);
        assert!(straight.1 > 0. && straight.1 < 0.1 * slash.1);
        assert!(gentle.1 < 0.5 * slash.1 && gentle.1 > 2. * straight.1);
        assert!(
            slash.0 > 2. * gentle.0 && slash.0 > 0.8,
            "{slash:?} {gentle:?}"
        );

        // At speed the shovel can carry a full load even on a straight
        // ski. Keep that wake near the boots until the ski slides sideways.
        let n = hill.surface(at.x, at.z).normal();
        let run = DVec3::X.cross(n).normalize() * 33.;
        let edge = [at + run * 0.008, at];
        let mut wake = |slip| {
            let shovel = Thrown {
                parcel: Parcel {
                    position: at,
                    velocity: run * 0.95 + n * 4.5 + DVec3::X * 3.,
                    mass: 0.03,
                    density: 100.,
                    age: 0.,
                },
                edge,
                previous_edge: edge.map(|q| q - (run + DVec3::X * slip) * 0.014),
                span: 0.014,
            };
            p.clear();
            p.emit_timed(&gpu.queue, &hill, std::iter::once((0., shovel)));
            let seen = placed(&gpu, &p, &hill, at, 0.10, at - DVec3::X * 3.);
            assert!(!seen.puffs.is_empty());
            seen.top(&hill)
        };
        let (tracking, skidding) = (wake(1.5), wake(6.));
        println!("fast shovel: {tracking:.3} m straight, {skidding:.3} m sliding");
        assert!(tracking < 0.25 && skidding > tracking + 0.1);
    }

    /// Nothing showed that the snow was thrown: it was round tufts of wool.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn snow_flies_in_fingers_along_its_way() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        throw(&gpu, &mut p, &hill, at, STOP);
        let seen = placed(&gpu, &p, &hill, at, 0.2, at - DVec3::X * 3.);
        let way = STOP.velocity.as_vec3().normalize();
        let (mut all, mut drawn_out) = (0., 0.);
        for p in &seen.puffs {
            let half = p[2].truncate();
            all += cover(p);
            if half.length() > 0.5 * p[0].w && half.normalize().dot(way) > 0.6 {
                drawn_out += cover(p);
            }
        }
        let share = drawn_out / all;
        println!("{share:.2} of the snow is drawn out along its way");
        assert!(share > 0.5, "{share}");
    }

    /// Slow snow hardly draws itself out, and the puffs of one finger on one spot were a row of
    /// white balls behind the pole and round the shins.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn slow_snow_is_no_ball_of_wool() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        let slow = Throw {
            velocity: DVec3::new(1., 0.8, 0.),
            mass: 0.1,
            steps: 1,
        };
        throw(&gpu, &mut p, &hill, at, slow);
        let puffs = placed(&gpu, &p, &hill, at, 0.05, at - DVec3::X * 3.).puffs;
        // Those with two others less than half their radius away.
        let near = |a: &Vec4, b: &Vec4| a.truncate().distance(b.truncate()) < 0.5 * a.w;
        let stacked = (puffs.iter())
            .filter(|a| puffs.iter().filter(|b| near(&a[0], &b[0])).count() > 2)
            .count();
        println!("{stacked} of {} puffs in stacks", puffs.len());
        assert!(puffs.len() > 4, "{} puffs", puffs.len());
        assert!(stacked * 4 < puffs.len(), "{stacked} of {}", puffs.len());
    }

    /// The end of the spray is a little fine snow that hangs for a second. It must never be the
    /// smoke that the player disliked, nor lie over the skier.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn the_last_of_the_powder_is_a_veil_that_one_sees_through() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        throw(&gpu, &mut p, &hill, at, Throw { steps: 40, ..STOP });
        let late = placed(&gpu, &p, &hill, at, 1., at - DVec3::X * 3.);
        let hanging: Vec<_> = (late.puffs.iter())
            .map(|p| p[0].truncate())
            .filter(|p| late.height(*p, &hill) > 0.3)
            .collect();
        assert!(hanging.len() > 2, "{} puffs hang", hanging.len());
        let (spot, most) = (hanging.iter())
            .map(|p| (*p, late.over(late.eye + p.as_dvec3(), 0.3)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        println!("{} puffs hang, {most:.2} thick at most", hanging.len());
        assert!(most < 0.6, "{most} is a cloud");
        // The same with the skier behind the thickest of it.
        let back = late.eye + spot.as_dvec3() * 1.25;
        let hip = back - DVec3::Y * 0.5;
        let over = placed(&gpu, &p, &hill, at, 1., hip).over(back, 0.3);
        assert!(over < 0.3 * most, "{over} of {most} over the skier");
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
        throw(&gpu, &mut p, &hill, at, Throw { steps: 40, ..STOP });
        let aside = placed(&gpu, &p, &hill, at, 0.1, at - DVec3::X * 3.);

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
        let mut lit: Vec<[f32; 2]> = (aside.drawn())
            .map(|p| [p[0].truncate().dot(sun()), p[3].w])
            .collect();
        lit.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let third = lit.len() / 3;
        let light = |part: &[[f32; 2]]| part.iter().map(|p| p[1]).sum::<f32>() / part.len() as f32;
        let (shaded, sunny) = (light(&lit[..third]), light(&lit[2 * third..]));
        println!("sun on the near third {sunny:.2}, on the far third {shaded:.2}");
        assert!(sunny > 1.1 * shaded, "{sunny:.2} against {shaded:.2}");

        // The same snow with the skier right behind it.
        let mut middle = Vec3::ZERO;
        for p in &aside.puffs {
            middle += p[0].truncate() / aside.puffs.len() as f32;
        }
        let hip = aside.eye + middle.as_dvec3() * 1.25 - DVec3::Y * 0.5;
        let covered = placed(&gpu, &p, &hill, at, 0.1, hip);
        let back = hip + DVec3::Y * 0.5;
        let (shown, hidden) = (covered.over(back, 0.2), aside.over(back, 0.2));
        println!("snow over the back {shown:.2}, without a skier there {hidden:.2}");
        assert!(hidden > 0.5 && shown < 0.25 * hidden, "{shown} of {hidden}");
    }

    /// A fall in powder hid the skier in the snow that he threw up himself.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_fallen_skier_shows_through_the_snow() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        throw(&gpu, &mut p, &hill, at, Throw { steps: 40, ..STOP });
        // He lies across the view behind the snow. The centre of mass, which stands for a skier
        // on his feet, says little about where that is.
        let hip = at + DVec3::new(0.8, 0.4, 1.);
        let mut s = Snapshot {
            mode: SkierMode::Crashed,
            com: hip + DVec3::new(0., 0.5, 0.5),
            ..Default::default()
        };
        s.ragdoll[RagdollBone::Pelvis as usize].p = hip;
        s.ragdoll[RagdollBone::Head as usize].p = hip + DVec3::X * 0.7;
        let eye = at + DVec3::new(0., 2., -4.);
        let from = |s: &Snapshot| seen(&gpu, &p, &hill, [eye, at], 0.05, Subject::of(s));
        let lying = from(&s);
        s.com.x -= 6.;
        s.mode = SkierMode::Skiing;
        let away = from(&s);
        for (part, spot) in [("hip", 0.), ("chest", 0.35), ("head", 0.7)] {
            let spot = hip + DVec3::X * spot;
            // As wide as arms and legs reach.
            let (shown, hidden) = (lying.over(spot, 0.4), away.over(spot, 0.4));
            println!("snow over the {part} {shown:.2}, without a skier there {hidden:.2}");
            assert!(
                hidden > 0.3 && shown < 0.1 * hidden,
                "{part}: {shown} of {hidden}"
            );
        }
    }

    /// Thick snow near the camera more than doubled the time for a picture: it was
    /// painted over many times with puffs that others then hid.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn thick_snow_is_not_painted_over_and_over() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let hill = TestHill::default();
        let mut p = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).particles;
        let mut at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        at.y = hill.height(at.x, at.z) + 0.02;
        throw(&gpu, &mut p, &hill, at, Throw { steps: 40, ..STOP });
        let nobody = Subject {
            hip: at - DVec3::X * 3.,
            velocity: DVec3::ZERO,
            skis: Default::default(),
        };
        let eye = at + DVec3::new(0., 2., -4.);
        let far = seen(&gpu, &p, &hill, [eye, at], 0.1, nobody);
        let middle = far.puffs.iter().map(|p| p[0].truncate()).sum::<Vec3>();
        let body = eye + (middle / far.puffs.len() as f32).as_dvec3();
        let look = |back: f64| {
            let eye = body + DVec3::new(0., 0.4, -back);
            let all = seen(&gpu, &p, &hill, [eye, body], 0.1, nobody);
            // Puffs over each point of the picture, on average over 20 degrees round its middle.
            let round = 0.18f32;
            let layers = (all.drawn())
                .map(|p| {
                    let q = p[0].truncate();
                    let deep = q.dot(all.ahead);
                    let wide = p[0].w / deep;
                    let long = p[2].truncate().reject_from(all.ahead).length() / deep;
                    let off = (q / deep).distance(all.ahead);
                    if off < round {
                        wide * (wide + long) / round.powi(2)
                    } else {
                        0.
                    }
                })
                .sum::<f32>();
            let over = all.over(body, 0.15);
            println!(
                "from {back} m: {layers:.1} layers, {} of {} puffs drawn, {over:.1} over the middle",
                all.drawn().count(),
                all.puffs.len()
            );
            assert!(over > 0.15, "the snow is gone from {back} m");
            layers
        };
        let (near, far) = (look(2.), look(4.));
        // 10 and 25 now. The body that the player called too dense had 23 and 52, and without its limits
        // near the lens and for buried snow 155 and 113.
        assert!(near < 30., "{near:.0} layers from 2 m");
        assert!(far < 40., "{far:.0} layers from 4 m");
    }
}
