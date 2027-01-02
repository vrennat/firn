mod contact;
mod corduroy;
mod crystals;
#[cfg(not(target_arch = "wasm32"))]
mod exposure;
mod water;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use exposure::Export;
mod photo;
pub(crate) mod prefs;

use crate::{camera::View, character::Bone, ride::Ride};
use firn_sim::{
    air::WAVES,
    math::smoothstep,
    snapshot::Snapshot,
    weather::{Now, outlook::SEA},
};
use wgpu::*;

#[derive(Clone)]
pub struct Gpu {
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
}
impl Gpu {
    pub fn initial_tier(&self) -> GraphicsTier {
        let info = self.adapter.get_info();
        GraphicsTier::for_device(info.backend, info.device_type)
    }

    pub async fn try_new(
        instance: &Instance,
        surface: Option<&Surface<'_>>,
    ) -> Result<Self, String> {
        let adapter = instance
            .request_adapter(&RequestAdapterOptions {
                // A PC can have a slow graphics chip beside the fast card.
                power_preference: if cfg!(any(target_os = "macos", target_arch = "wasm32")) {
                    PowerPreference::None
                } else {
                    PowerPreference::HighPerformance
                },
                compatible_surface: surface,
                ..Default::default()
            })
            .await
            .map_err(|e| no_card(format!("WebGPU adapter unavailable: {e}")))?;
        let (device, queue) = adapter
            .request_device(&DeviceDescriptor {
                required_features: if cfg!(target_arch = "wasm32") {
                    Features::empty()
                } else {
                    adapter.features() & Features::TIMESTAMP_QUERY
                },
                ..Default::default()
            })
            .await
            .map_err(|e| no_card(format!("WebGPU device request failed: {e}")))?;
        Ok(Self {
            adapter,
            device,
            queue,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn new(instance: &Instance, surface: Option<&Surface<'_>>) -> Self {
        (Self::try_new(instance, surface).await).unwrap_or_else(|why| panic!("{why}"))
    }
}
/// Says first what a player can do about it, and after an empty line what the library says.
pub fn no_card(why: String) -> String {
    if cfg!(any(target_os = "macos", target_arch = "wasm32")) {
        return why;
    }
    format!(
        "It needs a graphics card with a driver for Vulkan. \
        Install the newest driver for your card, then start Firn again.\n\n{why}"
    )
}
use crate::clip::Clip;
use crate::groundwork::{self, Groundwork};
use glam::{DVec3, Mat4, Vec2, Vec3Swizzles, Vec4};
pub fn texture(
    d: &Device,
    label: &str,
    width: u32,
    height: u32,
    layers: u32,
    format: TextureFormat,
    samples: u32,
    usage: TextureUsages,
) -> Texture {
    d.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        dimension: TextureDimension::D2,
        format,
        usage,
        mip_level_count: 1,
        sample_count: samples,
        view_formats: &[],
    })
}
pub fn buffer(d: &Device, size: usize, usage: BufferUsages) -> Buffer {
    d.create_buffer(&BufferDescriptor {
        label: None,
        size: size as u64,
        usage: usage | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
pub fn bind(d: &Device, layout: &BindGroupLayout, items: &[BindingResource]) -> BindGroup {
    let entries: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, b)| BindGroupEntry {
            binding: i as u32,
            resource: b.clone(),
        })
        .collect();
    d.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}
/// A shader as it is built. Every one can use the lens.
pub(crate) fn whole(source: &str) -> String {
    [include_str!("lens.wgsl"), source].concat()
}
pub fn shader(d: &Device, source: &str) -> ShaderModule {
    #[cfg(not(target_arch = "wasm32"))]
    crate::logbook::note_shader_made();
    d.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(whole(source).into()),
    })
}
pub fn pipeline(
    d: &Device,
    module: &ShaderModule,
    layout: Option<&PipelineLayout>,
    vs: &str,
    fs: Option<(&str, ColorTargetState)>,
    buffers: &[Option<VertexBufferLayout>],
    depth: Option<(CompareFunction, bool)>,
    count: u32,
) -> RenderPipeline {
    pipeline_culled(d, module, layout, vs, fs, buffers, depth, count, None)
}
pub fn pipeline_culled(
    d: &Device,
    module: &ShaderModule,
    layout: Option<&PipelineLayout>,
    vs: &str,
    fs: Option<(&str, ColorTargetState)>,
    buffers: &[Option<VertexBufferLayout>],
    depth: Option<(CompareFunction, bool)>,
    count: u32,
    cull_mode: Option<Face>,
) -> RenderPipeline {
    let targets = [fs.as_ref().map(|(_, state)| state.clone())];
    d.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(vs),
        layout,
        vertex: VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: PrimitiveState {
            cull_mode,
            ..Default::default()
        },
        multisample: MultisampleState {
            count,
            ..Default::default()
        },
        depth_stencil: depth.map(|(cmp, write)| DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: Some(write),
            depth_compare: Some(cmp),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        fragment: fs.map(|(entry, _)| FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: if entry.starts_with("mask") {
                &[]
            } else {
                &targets
            },
        }),
        multiview_mask: None,
        cache: None,
    })
}
pub fn attachment<'a>(
    view: &'a TextureView,
    resolve_target: Option<&'a TextureView>,
    load: LoadOp<Color>,
) -> Option<RenderPassColorAttachment<'a>> {
    Some(RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target,
        ops: Operations {
            load,
            store: if resolve_target.is_some() {
                StoreOp::Discard
            } else {
                StoreOp::Store
            },
        },
    })
}
/// Clears `target` to the night blue behind the menus that have no hill.
pub fn blank(gpu: &Gpu, target: &TextureView) {
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let night = Color {
        r: 0.002,
        g: 0.005,
        b: 0.016,
        a: 1.0,
    };
    drop(enc.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &[attachment(target, None, LoadOp::Clear(night))],
        ..Default::default()
    }));
    gpu.queue.submit([enc.finish()]);
}
pub fn depth_view(
    view: &TextureView,
    load: LoadOp<f32>,
) -> Option<RenderPassDepthStencilAttachment<'_>> {
    Some(RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(Operations {
            load,
            store: StoreOp::Store,
        }),
        stencil_ops: None,
    })
}
/// A point of the straight picture as `lens.wgsl` moves it.
fn on_picture(clip: Vec4, lens: Vec4) -> Vec4 {
    if clip.w <= 0. {
        return clip;
    }
    let at = crate::camera::lens::place((clip.truncate().truncate() / clip.w).as_dvec2(), lens);
    (at.as_vec2() * clip.w).extend(clip.z).extend(clip.w)
}
/// Centre of the skier in the picture, depth and metres per picture height
/// there. Use the same lens as the branches, even when looking off centre.
fn rider_sight(vp: Mat4, lens: Vec4, arm: DVec3) -> Vec4 {
    let clip = vp * arm.as_vec3().extend(1.);
    if clip.w <= 0.5 || clip.w >= 12. {
        return Vec4::ZERO;
    }
    let p = on_picture(clip, lens);
    Vec4::new(
        0.5 + 0.5 * p.x / p.w,
        0.5 - 0.5 * p.y / p.w,
        p.w,
        2. * p.w / vp.row(1).truncate().length(),
    )
}

/// The sun of the time of day, moved round to where the place has it.
fn turned([x, y, z]: [f32; 3], world: Option<&firn_world::World>) -> glam::Vec3 {
    let turn = world.map_or(0., |w| w.mountain().sun.to_radians() as f32);
    let (sin, cos) = turn.sin_cos();
    glam::Vec3::new(x * cos - z * sin, y, z * cos + x * sin)
}

/// Where the sun stands over a place: `sun` turned to its slopes.
pub fn sun_over(sun: [f32; 3], world: Option<&firn_world::World>) -> glam::Vec3 {
    (turned(sun, world).try_normalize())
        .filter(|v| v.y.abs() < 0.99999)
        .unwrap_or(glam::Vec3::new(0., 0.6, 0.8))
}

/// Light the runout through a switch turn, a shoulder check or a spin. Use
/// the downhill grade over several ski lengths so bumps can't shake the beam.
fn headlamp(s: &Snapshot, eye: glam::DVec3, hill: &dyn firn_sim::terrain::Terrain) -> (Vec4, Vec4) {
    use glam::DVec3;
    let origin = s.com + DVec3::Y * 0.58;
    let head = (origin - eye).as_vec3().extend(1.);
    let strength = ((42. - eye.distance(s.com)) / 16.).clamp(0., 1.);
    if strength == 0. || s.mode == firn_sim::snapshot::SkierMode::Crashed {
        return (head, Vec4::ZERO);
    }
    let travel = s.velocity.with_y(0.);
    let forward = s.upper.forward().with_y(0.).normalize_or(DVec3::Z);
    let dir = if travel.length_squared() < 1. {
        forward
    } else {
        travel.normalize()
    };
    let ahead = origin + dir * 18.;
    let slope = ((hill.height(ahead.x, ahead.z) - origin.y) / 18.).clamp(-1.5, 0.65);
    (
        head,
        dir.with_y(slope)
            .normalize()
            .as_vec3()
            .extend(strength as f32),
    )
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Frame {
    vp: Mat4,
    inverse: Mat4,
    eye: Vec4,
    sun: Vec4,
    levels: [Vec4; 10],
    lights: [Mat4; 3],
    baked: Vec4,
    direct: Vec4,
    ambient: Vec4,
    effects: Vec4,
    grooves: Vec4,
    relief: Vec4,
    lines: [Vec4; 5],
    groom: Vec4,
    passes: [Vec4; corduroy::CAPACITY],
    comb: [Vec4; 6],
    previous: Mat4,
    sky: [Vec4; 32],
    viewport: Vec4,
    ski_contacts: [contact::Channel; 2],
    lens: Vec4,
    look: Vec4,
    lamps: [Vec4; 16],
    head: Vec4,
    beam: Vec4,
    shot: Vec4,
    gusts: [Vec4; WAVES],
    air: Vec4,
    weather: Vec4,
    sea: Vec2,
    clip_centre: Vec2,
    moon_rim: [Vec4; 3],
    landing: Vec4,
    sight: Vec4,
    dye: [DyeLane; 4],
    line_tiles: [[[u32; 4]; 24]; 5],
    lamp_tiles: [[u32; 4]; 32],
    dye_bounds: Vec4,
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct DyeLane {
    bounds: Vec4,
    lips: [Vec4; 3],
    bands: [Vec4; 3],
}

// Camera-relative 12.5 m strips. The intersection of the three masks
// keeps the original nearest-first order and conservative sphere test.
fn lamp_tiles(lamps: &[Vec4; 16]) -> [[u32; 4]; 32] {
    let mut tiles = [[0; 4]; 32];
    let bin = |v: f32| ((v * 0.08 + 16.).clamp(0., 31.)) as usize;
    for (i, lamp) in lamps.iter().enumerate() {
        if lamp.w == 0. {
            break;
        }
        let reach = if lamp.w < 0. { 48. } else { 11. + 13. * lamp.w } + 0.01;
        for axis in 0..3 {
            for tile in &mut tiles[bin(lamp[axis] - reach)..=bin(lamp[axis] + reach)] {
                tile[axis] |= 1 << i;
            }
        }
    }
    tiles
}

fn dye_bounds(lanes: &[DyeLane; 4]) -> Vec4 {
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    for lane in lanes {
        if lane.bands[0].x > 0. {
            lo = lo.min(Vec2::new(lane.bounds.x, lane.bounds.y));
            hi = hi.max(Vec2::new(lane.bounds.z, lane.bounds.w));
        }
    }
    Vec4::new(lo.x, lo.y, hi.x, hi.y)
}

// The lips follow the same survey as the flags. Cache the local axes and
// the extent of each lane once, since lip() walks the approach.
fn jump_dye(world: Option<&firn_world::World>) -> [DyeLane; 4] {
    let mut dye = [DyeLane::default(); 4];
    let Some(world) = world else { return dye };
    let m = world.mountain();
    if m.id != "horseshoe" {
        return dye;
    }
    let lanes = [
        ("Big Air", [(16., 96.), (18., 136.), (20., 212.)]),
        ("Switchyard Small", [(5., 19.); 3]),
        ("Switchyard Medium", [(7., 26.); 3]),
        ("Switchyard Large", [(10., 44.); 3]),
    ];
    for (lane, (name, marks)) in dye.iter_mut().zip(lanes) {
        let jumps = m.jumps().iter().filter(|j| m.drops[j.line].name == name);
        let mut lo = Vec2::splat(f32::MAX);
        let mut hi = Vec2::splat(f32::MIN);
        for (i, (jump, (start, end))) in jumps.zip(marks).enumerate() {
            let ((x, z), (dx, dz)) = m.lip(jump);
            let centre = Vec2::new(x as f32, z as f32);
            let axis = Vec2::new(dx as f32, dz as f32);
            let width = jump.width as f32;
            let approach = if name == "Big Air" {
                0.
            } else {
                jump.ramp as f32
            };
            lane.lips[i] = Vec4::new(centre.x, centre.y, axis.x, axis.y);
            lane.bands[i] = Vec4::new(width, start, end, approach);
            let margin = axis.perp().abs() * width + Vec2::splat(2.);
            let a = centre - axis * approach;
            let b = centre + axis * end;
            lo = lo.min(a.min(b) - margin);
            hi = hi.max(a.max(b) + margin);
        }
        lane.bounds = Vec4::new(lo.x, lo.y, hi.x, hi.y);
    }
    dye
}

use crate::{light::*, post::*};
pub use prefs::{GraphicsTier, Hour, Prefs, Resolution, Settings, TimeOfDay};
#[cfg(not(target_arch = "wasm32"))]
mod still;
/// Everything that draws the snow underfoot.
const GROUND: &str = concat!(
    include_str!("light.wgsl"),
    include_str!("snow.wgsl"),
    include_str!("render/crystals.wgsl")
);
/// Seconds of a frame for lighting the ground anew at another hour. A browser has one core
/// for it, and most have a slower screen.
const RELIGHT: f64 = if cfg!(target_arch = "wasm32") {
    0.006
} else {
    0.0015
};
/// The widest shadow map as it was last drawn. It has a say from 51 m on, where the middle one
/// begins to fade, so it is good for a few frames.
#[derive(Clone, Copy)]
struct FarMap {
    light: Mat4,
    eye: DVec3,
    age: u32,
}
/// Frames that share it. The clock of the chip answers every fourth, sixth or eighth frame, or
/// twelfth if it misses one. With a common factor it would see this map in every answer or in
/// none for seconds, and the size of the picture would follow.
pub const SHARE: u32 = 5;

pub struct Renderer {
    pub(crate) afterglow: crate::rhythm::Show,
    #[cfg(not(target_arch = "wasm32"))]
    still: Option<still::Still>,
    #[cfg(not(target_arch = "wasm32"))]
    exposure: Option<exposure::Projection>,
    animator: crate::character::Animator,
    poles: crate::poles::Poles,
    /// Grips and tips from this pose, for sound after the scene is drawn.
    pub(crate) pole_shafts: Option<[[glam::DVec3; 2]; 2]>,
    pose: crate::mesh::SkinPose,
    pose_time: Option<f64>,
    pub timer: Option<crate::timing::Timer>,
    objects: crate::objects::Objects,
    pub skiers: crate::character::draw::Skiers,
    /// Skiers besides the player's own. Set before a frame; empty by default.
    pub others: Vec<crate::character::draw::Shown>,
    /// Stands in for the player's skier while the wardrobe is open.
    pub model: Option<crate::character::draw::Shown>,
    pub particles: crate::particles::Particles,
    terrain: RenderPipeline,
    ranges: crate::range::Range,
    scene: BindGroupLayout,
    water: Option<water::Water>,
    dye: [DyeLane; 4],
    /// The hill and the sun that the far ground and the walls were made for.
    made_for: Option<(u64, glam::Vec3)>,
    /// The hour that is shown, and the light of the next one while the ground is not
    /// ready for it.
    hour: crate::settings::Hour,
    coming: Option<groundwork::Light>,
    sky: RenderPipeline,
    caster: RenderPipeline,
    clip: Clip,
    crystals: crystals::Crystals,
    pipes: crate::pipes::Pipes,
    wall_tracks: crate::wall_tracks::WallTracks,
    trails: crate::trails::Trails,
    /// Which hill the snow mesh and the tracks were drawn for.
    ground: u64,
    grooves: crate::grooves::Grooves,
    frames: [Buffer; 4],
    groups: [BindGroup; 4],
    pub light: Light,
    pub cfg: Settings,
    post: Post,
    effects: Effects,
    history: Option<(Mat4, glam::DVec3, f64)>,
    /// Keep only the timestamp across a cut, to distinguish a new
    /// replay angle from a seek or a held frame.
    cut_from: Option<f64>,
    prepass: RenderPipeline,
    targets: Option<Targets>,
    pub fill_ms: f64,
    #[cfg(not(target_arch = "wasm32"))]
    pub stage_ms: [f32; 4],
    #[cfg(not(target_arch = "wasm32"))]
    pub ground_ms: [f32; 2],
    sky_lut: (f32, [Vec4; 32]),
    dof: [f32; 2],
    focus_picker: Option<ComputePipeline>,
    /// Nothing casts a shadow in the far map, and it was wiped.
    far_blank: bool,
    /// What the far map holds otherwise.
    far_map: Option<FarMap>,
}

/// So much murk hides the sun that nothing has a shadow. The end of `veiled` in light.wgsl.
const SHADOWLESS: f32 = 0.7;

impl Renderer {
    pub fn new(g: &Gpu, format: TextureFormat) -> Self {
        let d = &g.device;
        let module = shader(d, GROUND);
        let light = Light::new(d);
        let map = |view_dimension| BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        };
        let flat = map(TextureViewDimension::D2);
        let scene = crystals::scene_layout(
            d,
            &[
                uniform(),
                tex(true, false),
                tex(true, false),
                flat,
                flat,
                flat,
                BindingType::Sampler(SamplerBindingType::Filtering),
                map(TextureViewDimension::D2Array),
                flat,
                map(TextureViewDimension::D2Array),
                BindingType::Sampler(SamplerBindingType::Filtering),
            ],
        );
        let forward = stages(d, &[&scene, &light.layout]);
        let depth = stages(d, &[&scene]);
        let terrain = pipeline_culled(
            d,
            &module,
            Some(&forward),
            "land",
            Some(("snow", HDR.into())),
            &[],
            Some((CompareFunction::GreaterEqual, false)),
            4,
            Some(Face::Back),
        );
        let sky = pipeline(
            d,
            &module,
            Some(&forward),
            "dome",
            Some(("sky", HDR.into())),
            &[],
            Some((CompareFunction::GreaterEqual, false)),
            4,
        );
        let prepass = pipeline_culled(
            d,
            &module,
            Some(&depth),
            "land_depth",
            None,
            &[],
            Some((CompareFunction::Greater, true)),
            4,
            Some(Face::Back),
        );
        let caster = pipeline_culled(
            d,
            &module,
            Some(&depth),
            "land_cast",
            None,
            &[],
            Some((CompareFunction::Greater, true)),
            1,
            Some(Face::Back),
        );
        let frames = std::array::from_fn(|_| buffer(d, size_of::<Frame>(), BufferUsages::UNIFORM));
        let clip = Clip::new(g);
        let trails = crate::trails::Trails::new(d);
        let grooves = crate::grooves::Grooves::new(d);
        let groups = std::array::from_fn(|i| clip.group(d, &scene, &frames[i], &trails, &grooves));
        let mut animator = crate::character::Animator::new(&Default::default());
        animator.busy = false;
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            still: None,
            #[cfg(not(target_arch = "wasm32"))]
            exposure: None,
            afterglow: Default::default(),
            animator,
            poles: Default::default(),
            pole_shafts: None,
            pose: Default::default(),
            pose_time: None,
            timer: None,
            particles: crate::particles::Particles::new(g, &scene, &light),
            objects: crate::objects::Objects::new(g, &scene, &light),
            skiers: crate::character::draw::Skiers::new(g, &scene, &light),
            others: vec![],
            model: None,
            terrain,
            ranges: crate::range::Range::new(d, &forward, &depth),
            dye: [DyeLane::default(); 4],
            made_for: None,
            hour: Settings::default().hour(),
            coming: None,
            sky,
            caster,
            clip,
            crystals: crystals::Crystals::new(d, &module, &scene, &forward),
            pipes: crate::pipes::Pipes::new(d, &forward, &depth),
            wall_tracks: crate::wall_tracks::WallTracks::new(d, &forward),
            trails,
            ground: 0,
            grooves,
            frames,
            groups,
            cfg: Settings::default(),
            post: Post::new(d, format),
            effects: Effects::new(d, &scene, &light),
            scene,
            water: None,
            history: None,
            cut_from: None,
            light,
            prepass,
            targets: None,
            fill_ms: 0.,
            #[cfg(not(target_arch = "wasm32"))]
            stage_ms: [0.; 4],
            #[cfg(not(target_arch = "wasm32"))]
            ground_ms: [0.; 2],
            sky_lut: (f32::NAN, [Vec4::ZERO; 32]),
            dof: [0., 0.],
            focus_picker: None,
            far_blank: false,
            far_map: None,
        }
    }
    /// Forgets the last skier, so that the next starts with cloth at rest.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_skier(&mut self) {
        let look = self.animator.requested;
        let (air, worn) = (self.animator.air, self.animator.worn);
        let busy = self.animator.busy;
        self.animator = crate::character::Animator::new(&self.animator.tuning);
        self.animator.requested = look;
        (self.animator.air, self.animator.worn) = (air, worn);
        self.animator.busy = busy;
        self.pose_time = None;
    }

    /// The poles of the race courses as they lean now.
    pub fn stand(&mut self, poles: &[firn_world::course::poles::Pole]) {
        if self.objects.gates.poles.len() == poles.len() {
            self.objects.gates.poles.copy_from_slice(poles);
        }
    }

    /// The gates of an Expedition leg, of which the first `passed` are behind the skier.
    pub fn route_flags(&mut self, flags: &[[glam::DVec3; 2]], passed: usize) {
        let route = &mut self.objects.route;
        route.0.clear();
        route.0.extend_from_slice(flags);
        route.1 = passed;
    }

    /// Active finish portal state: Expedition override and crossed goal IDs.
    pub fn set_finishes(
        &mut self,
        expedition: Option<&firn_world::FinishGoal>,
        expedition_crossed: bool,
        crossed_ids: &[usize],
    ) {
        self.objects
            .finishes
            .sync_state(expedition, expedition_crossed, crossed_ids);
    }

    /// The same parties that ski the groomers in Mixed ride up in the cars.
    pub fn lift_passengers(&mut self, mode: crate::net::local::LocalSkiers) {
        self.objects.scenery.passengers = mode.has_traffic();
    }

    /// Dresses the player's skier.
    pub fn wear(&mut self, look: &crate::character::Look) {
        if self.animator.requested != *look {
            self.animator.requested = look.sanitized();
            self.pose_time = None;
        }
    }

    /// Whether seconds count, so that the player's skier has no time for a gesture.
    pub fn busy(&mut self, busy: bool) {
        self.animator.busy = busy;
    }

    /// How the player's skier moves.
    pub fn character_tuning(&mut self) -> &mut crate::character::CharacterTuning {
        &mut self.animator.tuning
    }

    /// The player's skier as last posed.
    pub fn own(&self) -> crate::character::draw::Shown {
        self.animator.shown(self.pose.clone(), 1., false)
    }

    /// From now on frames have to come in time, so what takes long may be seen a
    /// little later.
    pub fn in_play(&mut self) {
        self.clip.live = true;
        self.trails.budgeted = true;
    }

    fn size_targets(&mut self, g: &Gpu, size: [u32; 2]) {
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            #[cfg(not(target_arch = "wasm32"))]
            crate::logbook::note_texture_resized();
            self.targets = Some(Targets::new(&g.device, size));
        }
    }

    /// Send the static buffers and textures with the last loading picture.
    /// The first skiing frame can use them without waiting for a readback.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prepare_place(&mut self, g: &Gpu, ride: &mut Ride, full: [u32; 2]) {
        let start = crate::shell::now();
        self.size_targets(g, self.cfg.picture_size(full));
        self.place(g, ride, 0.);
        crate::logbook::prepared((crate::shell::now() - start) * 1e3);
    }

    /// Brings all that stands still to the chip. Returns the baked sun direction and night fraction.
    fn place(&mut self, g: &Gpu, ride: &mut Ride, time: f64) -> (glam::Vec3, f32) {
        let ground = ride.ground();
        let known = self.made_for.is_some_and(|(last, _)| last == ground);
        if !known {
            self.clip.reset();
            self.dye = jump_dye(ride.hill.world());
        }
        // The public clock changes light levels at the sample time but keeps
        // the shadow direction fixed. Never bake per-frame colour into terrain.
        let public = self
            .model
            .is_none()
            .then(|| ride.public_light(time))
            .flatten();
        let hour = public.map_or_else(|| self.cfg.hour(), |(hour, _)| hour);
        let sun = sun_over(hour.sun, ride.hill.world());
        let wind = ride.air().mean;
        let work =
            (ride.groundwork).get_or_insert_with(|| Groundwork::new(&ride.hill, sun, &[]).into());
        // In play the last hour stays until the ground is ready for this one. Then all of
        // the picture changes at once. A first picture and a still wait for it.
        let late = if known && self.clip.live {
            crate::shell::now() + RELIGHT
        } else {
            f64::INFINITY
        };
        let coming = self.coming.take().filter(|l| known && l.sun == sun);
        if work.sun != sun {
            let light = coming.unwrap_or_else(|| groundwork::Light::new(sun));
            self.coming = work.light(&ride.hill, light, late);
        }
        if work.sun == sun {
            self.hour = hour;
        }
        let made = (ground, work.sun);
        if self.made_for.replace(made) != Some(made) {
            self.far_map = None;
            if known {
                self.ranges.shine(&g.queue, &work.far);
                self.pipes.shine(&g.queue, &work.walls);
            } else {
                (self.ranges).take(g, &ride.hill, &work.far, &mut self.light);
                self.water = ride.hill.world().and_then(|world| {
                    water::Water::new(
                        &g.device,
                        &self.scene,
                        &self.light.layout,
                        world,
                        work.far.rows(),
                        wind,
                    )
                });
                self.pipes.take(&g.device, &work.walls);
                self.clip.expect(work.rings.clone());
            }
        }
        self.ranges
            .prepare_forest(&g.device, &ride.hill, !self.cfg.medium);
        self.objects.place_flags(ride);
        self.objects.rails.place(&g.device, ride);
        self.objects.gates.place(&g.device, ride);
        self.objects.finishes.place(&g.device, ride);
        self.objects.scenery.place(&g.device, ride);
        let night = public
            .filter(|_| made.1 == sun)
            .map_or(f32::from(self.hour.night), |(_, n)| n);
        (made.1, night)
    }

    pub fn camera_cut(&mut self) {
        if let Some((_, _, time)) = self.history.take() {
            self.cut_from = Some(time);
        }
        self.far_map = None;
    }

    /// Configures replay depth-of-field (`coc_scale == 0` disables it cleanly).
    pub fn set_dof(&mut self, focus_distance: f32, aperture: f32) {
        if focus_distance > 0.1 && aperture > 0.1 {
            // Larger f-stop number -> narrower blur; f/2.0 gives subtle cinematic bokeh.
            let coc_scale = (24.0 / aperture).clamp(0.0, 12.0);
            self.dof = [focus_distance, coc_scale];
        } else {
            self.dof = [0., 0.];
        }
    }

    /// Emits timestamped spray parcels (from live skiing or replay playback)
    /// into the GPU particle ring, optionally clearing prior seeds on a cut.
    pub fn emit_spray(
        &mut self,
        g: &Gpu,
        hill: &dyn firn_sim::terrain::Terrain,
        clear: bool,
        items: &[(f64, firn_sim::snow::Thrown)],
    ) {
        if clear {
            self.particles.clear();
        }
        self.particles
            .emit_timed(&g.queue, hill, items.iter().copied());
    }

    fn shafts(&self) -> [[glam::DVec3; 2]; 2] {
        let bones = self.animator.skeleton();
        [Bone::PoleL, Bone::PoleR].map(|pole| {
            let grip = bones.world_bone_position(pole, self.pose.origin, &self.pose.bones);
            let q = bones.world_bone_rotation(pole, &self.pose.bones);
            [grip, grip - q * glam::DVec3::Y * bones.pole_len]
        })
    }

    /// The wind for poses that are not drawn. Drawing takes that of the ride.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wind(&mut self, air: firn_sim::air::Air) {
        self.animator.air = air;
    }

    /// Whether poses that are not drawn are for a camera on the skier.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn worn(&mut self, worn: bool) {
        self.animator.worn = f64::from(worn);
    }

    pub(crate) fn ski_ends(&self) -> [[glam::Vec3; 2]; 2] {
        [0, 1].map(|i| [0, 6].map(|seg| self.part(Bone::ski_bone(i, seg)).as_vec3()))
    }

    /// Where a part of the drawn skier is in the world.
    pub fn part(&self, bone: crate::character::skeleton::Bone) -> glam::DVec3 {
        let bones = self.animator.skeleton();
        bones.world_bone_position(bone, self.pose.origin, &self.pose.bones)
    }
    /// Stands models on the hill drawn last in place of what is there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn show_models(&mut self, things: &[firn_world::scenery::Thing]) {
        self.objects.scenery.show(things);
    }
    pub fn animate(&mut self, s: &Snapshot, hill: &dyn firn_sim::terrain::Terrain) {
        let fitting = self.skiers.fitting(0);
        if self.pose_time == Some(s.time) && self.animator.fitting == fitting {
            return;
        }
        let dt = self
            .pose_time
            .replace(s.time)
            .map_or(1. / 60., |last| (s.time - last).clamp(0., 0.05));
        self.animator.fitting = fitting;
        self.pose = self.animator.on_hill(s, hill, dt);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn draw(
        &mut self,
        g: &Gpu,
        target: &TextureView,
        size: [u32; 2],
        ride: &mut Ride,
        s: &Snapshot,
        view: View,
    ) {
        self.draw_with_snow(g, target, size, ride, s, view, None, None);
    }

    pub fn draw_with_snow(
        &mut self,
        g: &Gpu,
        target: &TextureView,
        size: [u32; 2],
        ride: &mut Ride,
        s: &Snapshot,
        view: View,
        override_marks: Option<Vec<firn_sim::snow::SkiMark>>,
        override_tiles: Option<&mut firn_sim::snow::SnowTiles>,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        let stage_t0 = std::time::Instant::now();
        let full = size;
        let size = self.cfg.picture_size(full);
        let [w, h] = size;
        let mut enc = g.device.create_command_encoder(&Default::default());
        let air = ride.air();
        let swell = air.swell(s.time);
        // The wardrobe has clear daylight, whatever the weather outside.
        let weather = match self.model {
            Some(_) => Now::default(),
            None => ride.weather(s.time),
        };
        // The cloud in the valley hides the sun from who is in it. Its top still glows with
        // the hour, so the grey light comes on over the first two hundred metres down.
        let sea = ride.hill.world().map(|w| w.mountain().heights);
        let sea = sea.filter(|_| weather.sea > 0.);
        let sea = sea.map(|(low, high)| low + weather.sea * (high - low));
        let under = sea.map_or(0., |top| ((top + 25. - view.eye.y) / 210.).clamp(0., 1.));
        self.cfg.storm = weather.murk.max(0.92 * under * under * (3. - 2. * under)) as f32;
        self.cfg.snowfall = weather.snow as f32;
        let picture = self.cfg.picture();
        let moonlit = self.afterglow.moonlit();
        // Another hill, or new snow on this one: nothing drawn so far is right.
        let moved = std::mem::replace(&mut self.ground, ride.ground()) != ride.ground();
        if moved {
            self.particles.clear();
        }
        // A replay brings the marks of its run with it.
        let live = override_marks.is_none();
        let mut marks = override_marks.unwrap_or_else(|| ride.marks());
        // Newly drawn pole tips have no simulated contact times. Keep them
        // out of the timed batch so they cannot displace the ski timestamps.
        let timed_marks = marks.len();
        self.animator.air = ride.air();
        self.animator.worn = view.shot.worn;
        if self.model.is_none() || self.pose.bones.is_empty() {
            self.animate(s, &*ride.hill);
        }
        let view = view.nodded(self.animator.nod());
        if !live && let crate::ride::Hill::Descent(hill) = &ride.hill {
            self.afterglow.fit_replay(hill, s, self.ski_ends());
        }
        self.pole_shafts = self.animator.has_poles().then(|| self.shafts());
        let (mut dragged, sprayed) = if let Some(shafts) = self.pole_shafts {
            self.poles
                .follow(shafts.map(|[_, tip]| tip), s.time, &*ride.hill)
        } else {
            // No punctures or spray. On putting them back, do not join
            // the first touch to a tip from the previous outfit.
            self.poles = Default::default();
            (Vec::new(), Vec::new())
        };
        if live {
            if let Some(sim) = ride.sim() {
                for m in &mut dragged {
                    m.weather = sim.tiles.weather() as f32;
                }
            }
            ride.keep_marks(&dragged);
            marks.extend(dragged);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let stage_t1 = std::time::Instant::now();
        // Never integrate a pause, teleport or skipped stretch of a replay into one
        // shutter. Without a step the picture before does not count at all.
        let step = self.history.map(|(_, _, time)| s.time - time);
        // The shutter is open for a time, so a screen that shows twice as many pictures
        // shows the same blur and not half of it.
        let open = f64::from(self.cfg.motion_blur) * view.shot.shutter;
        let shutter = step.map_or(0., |dt| shutter_share(open, dt)) as f32;
        let (passes, nearby) = corduroy::passes(
            ride.hill.world().map(|w| w.mountain().as_ref()),
            view.eye.xz(),
        );
        let groom = Vec4::new(
            nearby,
            f32::from(ride.hill.world().is_some()),
            firn_sim::snow::CORDUROY_SPACING as f32,
            // Ribs and carved lines flicker by how far they go from one picture to the next.
            shutter,
        );
        let (sun, night) = self.place(g, ride, s.time);
        let hour = self.hour;
        let aspect = w as f32 / h as f32;
        #[cfg(not(target_arch = "wasm32"))]
        let aspect = self.exposure.as_ref().map_or(aspect, |e| e.aspect);
        let vp = view.matrix(aspect);
        let lens = view.lens(aspect);
        // The bent picture shows more than the straight one it is made from.
        let wide = crate::camera::lens::cover(lens).recip();
        let seen = Mat4::from_scale(glam::Vec3::new(wide, wide, 1.)) * vp;
        let wind = ride.wind(s.com, s.time);
        // Flakes cling together in still air, and wind breaks them up.
        self.particles.flake = 2.1 - 1.1 * smoothstep(2., 7., air.mean.length()) as f32;
        self.particles.drift(
            &g.queue,
            &ride.hill,
            view.eye,
            if self.model.is_some() {
                DVec3::ZERO
            } else {
                air.mean
            },
            &self.cfg,
        );
        let ground = ride.ground();
        // Their tracks are not part of a replay.
        self.grooves.others = if live { ride.take_bands() } else { vec![] };
        self.objects.brush(s, ride.hill.world());
        let glass = ride.canopy.glass(s.time);
        let loads = ride.canopy.through(s.time);
        self.particles.falling(&g.queue, view.eye, loads, s.time);
        self.trails.fallen(loads, s.time, moved);
        self.objects.scenery.groomer = ride
            .hill
            .world()
            .and_then(|w| w.working_groomer(view.eye.x, view.eye.z, 800., s.time));
        self.objects.update(
            g,
            view.eye,
            view.direction,
            sun,
            seen,
            &*ride.hill,
            self.pose.origin,
            self.animator
                .nearby_trees()
                .map(|tree| tree.map(|o| (o, self.part(Bone::Spine3)))),
            s.velocity,
            &ride.canopy,
            &air,
            s.time,
        );
        self.ranges.look(view.eye, seen);
        let mut shore = self.water.as_mut().and_then(|water| {
            let bank = water.look(view.eye, seen);
            // Keep the underwater view tied to an actual basin. A dry valley
            // may sit lower than the adjacent lake.
            ride.hill
                .water(view.eye.x, view.eye.z)
                .map(|w| (w.level - view.eye.y) as f32)
                .or_else(|| bank.filter(|level| *level < -0.55))
        });
        // From far off, the view returns to the skier. Else it may cut to
        // the marker.
        let away = view.eye.distance(s.com) > 30.;
        let next = away.then_some(s.com.xz());
        let next = next.or(ride.pin().map(|p| glam::DVec2::new(p.x, p.z)));
        let snow_setup = ride.sim().map(|sim| sim.setup);
        let print_times = std::mem::take(&mut ride.replay_prints);
        let (whole_hill, live_tiles, spray) = ride.snow();
        let hill = &**whole_hill;
        let replaying = override_tiles.is_some();
        let tiles = override_tiles.unwrap_or(live_tiles);
        self.particles.emit(&g.queue, hill, spray, s.time);
        self.particles
            .emit_timed(&g.queue, hill, sprayed.into_iter());
        self.particles.land(&g.queue, hill, s);
        self.particles.splash(&g.queue, hill, s);
        let cloud = self.objects.finishes.dive(g, hill, s, live);
        self.particles.push(&g.queue, hill, &cloud);
        if let Some(water) = &mut self.water {
            let bath = (s.mode == firn_sim::snapshot::SkierMode::Crashed)
                .then(|| hill.water(s.com.x, s.com.z))
                .flatten()
                .filter(|w| (s.com.y - w.level).abs() < 1.65);
            let immersed = !picture.low && bath.is_some() && view.shot.worn == 0.;
            if let Some(w) = bath {
                shore = Some((w.level - view.eye.y) as f32);
            }
            water.ripple(
                &g.queue,
                self.particles.splash.rings(view.eye, s.time),
                immersed,
            );
        }
        let own = self.model.take().unwrap_or_else(|| self.own());
        let near_shadow = if own.on_plinth { 4.8 } else { 11. };
        let shown = std::iter::once(&own).chain(&self.others);
        self.skiers.worn = view.shot.worn > 0.;
        self.skiers
            .place(g, view.eye, seen, sun, size[1] as f32, shown);
        self.pipes.look(view);
        let frame_units = self.history.map_or(1.0, |(_, _, last)| {
            ((s.time - last).clamp(0., 0.05) * 60.0) as f32
        });
        self.trails.step_frames = frame_units;
        self.grooves.step_frames = frame_units;
        let start = crate::shell::now();
        let levels = (self.clip).update(&g.queue, whole_hill, view, s.com, self.cfg.medium, next);
        #[cfg(not(target_arch = "wasm32"))]
        let rings_done = crate::shell::now();
        let wiped = (self.trails).show(&g.queue, tiles, replaying);
        self.particles.sluff(
            &g.queue,
            view.eye,
            &tiles.sluff,
            hill,
            s,
            print_times.timed(&marks[..timed_marks]),
            wiped,
        );
        self.trails.evolve(
            tiles,
            &marks[..timed_marks],
            s.time,
            snow_setup,
            [self.cfg.snow_layers.settle, self.cfg.snow_layers.fill],
            print_times,
        );
        if wiped {
            self.grooves.reset();
        }
        self.wall_tracks.update(&g.queue, s, hill, ground, wiped);
        let skis = crate::clip::middle(view, s.com);
        let relief = (self.trails).update(&g.queue, hill, tiles, view.eye.xz(), skis);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.ground_ms =
                [rings_done - start, crate::shell::now() - rings_done].map(|s| (s * 1000.) as f32);
        }
        // Tracks show most in front of the viewer, where the skier is.
        let ahead = view.eye.xz() + view.direction.xz() * 6.;
        self.grooves.weather(tiles.weather() as f32);
        let bands = self.trails.bands();
        let timer = self.timer.as_ref();
        let [grooves, lines @ ..] = (self.grooves).stamp(g, &mut enc, ahead, marks, bands, timer);
        self.fill_ms = (crate::shell::now() - start) * 1000.;
        let mut lights = Light::matrices(sun, view.eye.as_vec3(), near_shadow);
        if !picture.far_shadows() {
            // Beyond the second map only the baked shadows of the mountain are left.
            lights[2] = Mat4::ZERO;
        }
        let drawn = picture.far_shadows() && self.cfg.storm < SHADOWLESS;
        let near = |m: &FarMap| m.age + 1 < SHARE && m.eye.distance(view.eye) < 5.;
        let kept = self.far_map.filter(|m| drawn && near(m));
        if let Some(m) = kept {
            // It stays where it is in the world while the eye moves on.
            lights[2] = m.light * Mat4::from_translation((view.eye - m.eye).as_vec3());
        }
        let new = FarMap {
            light: lights[2],
            eye: view.eye,
            age: 0,
        };
        self.far_map = drawn.then(|| {
            kept.map_or(new, |m| FarMap {
                age: m.age + 1,
                ..m
            })
        });
        // Never reproject scenery from a different shot.
        let previous = self
            .history
            .filter(|_| shutter > 0.)
            .map_or(Mat4::IDENTITY, |(m, eye, _)| {
                m * Mat4::from_translation((view.eye - eye).as_vec3()) * vp.inverse()
            });
        let step = step.map(|dt| dt as f32);
        if let Some(dt) = step.filter(|dt| (0.0..0.5).contains(dt)) {
            self.particles.blown += wind.xz() * f64::from(dt);
        }
        self.history = Some((vp, view.eye, s.time));
        if self.sky_lut.0 != sun.y {
            self.sky_lut = (sun.y, skylight(sun.y));
        }
        let sky = self.sky_lut.1;
        let skylight = sky[21].truncate();
        let storm = self.cfg.storm.clamp(0., 1.);
        // Thin cloud lets the sun through pale. Behind thick cloud nothing has a shadow.
        let sunny = (1. - storm).powf(2.4);
        // A low sun is orange only while nothing hangs in front of it.
        let bright = glam::Vec3::from(hour.direct);
        let pale = glam::Vec3::splat(bright.dot(glam::Vec3::new(0.3, 0.5, 0.2)));
        let day = 1. - night;
        // At low elevations blue light travels farther in the sky and
        // the direct beam warms. Cloud cover and moonlight suppress it.
        let grazing = (1. - smoothstep(0.12, 0.44, sun.y as f64) as f32) * sunny * day;
        let beam_colour =
            bright * (glam::Vec3::ONE + glam::Vec3::new(0.20, -0.05, -0.57) * grazing);
        let direct = beam_colour.lerp(pale, (1.4 * storm).min(0.85)) * sunny;
        let ambient = glam::Vec3::from(hour.ambient);
        let mut bounce = ambient * (0.72 + 0.28 * skylight / glam::Vec3::new(0.085, 0.16, 0.25));
        bounce *= glam::Vec3::ONE - glam::Vec3::new(0.13, 0.26, 0.36) * grazing;
        let ambient = bounce.lerp(ambient, night);
        let cloud =
            glam::Vec3::new(0.39, 0.49, 0.7).lerp(glam::Vec3::new(0.017, 0.029, 0.052), night);
        let (head, beam) = if night > 0. {
            let (head, beam) = headlamp(s, view.eye, hill);
            (head.with_w(night), beam.with_w(beam.w * night))
        } else {
            (Vec4::ZERO, Vec4::ZERO)
        };
        // From outside, as in the choice of a drop, one looks at a squall and not
        // through it.
        let outside = view.eye.distance(s.com).max(150.) / 150.;
        let haze = (weather.thickness() / outside) as f32;
        // The clouds sail on the stronger wind far above. It never changes, or the
        // whole sky would jump by the time that has passed.
        let aloft = air.mean.normalize_or(DVec3::new(0.9, 0., -0.44)) * 11. + air.mean * 0.8;
        let drift = (aloft * s.time).as_vec3();
        let [fade, end] = self.trails.fine;
        #[cfg(not(target_arch = "wasm32"))]
        let frozen = self.still.is_some();
        #[cfg(target_arch = "wasm32")]
        let frozen = false;
        let snow_previous = match self.cut_from.take() {
            Some(time) if !live && !moved && !frozen => cut_footprint(
                vp,
                s.velocity,
                view.eye.distance(s.com),
                open,
                s.time - time,
            ),
            _ => previous,
        };
        let lamps = self.objects.scenery.nearest_lamps(
            view.eye,
            storm,
            night,
            &self.objects.finishes.lamps(),
        );
        let mut frame = Frame {
            sky,
            landing: match whole_hill {
                crate::ride::Hill::Descent(hill) => hill.wave(),
                _ => Vec4::ZERO,
            },
            dye: self.dye,
            line_tiles: self.grooves.coverage(),
            sight: rider_sight(vp, lens, s.com - view.eye),
            ski_contacts: contact::channels(s, view.eye, &self.animator, &self.pose),
            lens,
            look: Vec4::new(
                self.cfg.snowfall,
                air.mean.x as f32,
                air.mean.z as f32,
                self.light.trees,
            ),
            lamps,
            lamp_tiles: lamp_tiles(&lamps),
            dye_bounds: dye_bounds(&self.dye),
            head,
            beam,
            moon_rim: hill
                .shapes()
                .filter(|_| night > 0.)
                .and_then(|s| s.list.iter().find_map(|w| moon_rim(w, view.eye, sun)))
                .unwrap_or_default(),
            shot: Vec4::new(
                0.,
                shore.unwrap_or(-1.0e6),
                f32::from(self.cfg.snow_layers.transmission && !self.cfg.low) * day,
                f32::from(frozen),
            ),
            gusts: (air.waves(view.eye, s.time)).map(|w| glam::DVec4::from(w).as_vec4()),
            air: Vec4::new(air.gusts as f32, swell as f32, fade, end),
            weather: Vec4::new(weather.cloud as f32, haze, drift.x, drift.z),
            sea: sea.map_or(Vec2::ZERO, |top| Vec2::new(top as f32, SEA as f32)),
            clip_centre: skis.as_vec2(),
            viewport: Vec4::new(w as f32, h as f32, 1. / w as f32, 1. / h as f32),
            groom,
            passes,
            comb: self.objects.scenery.comb(s.time),
            previous: snow_previous,
            vp,
            inverse: vp.inverse(),
            eye: view.eye.as_vec3().extend(s.time as f32),
            sun: sun.extend(storm),
            levels,
            lights,
            grooves,
            relief,
            lines,
            baked: self.light.place.with_w(f32::from(!picture.low)),
            effects: Vec4::new(
                picture.ao * picture.effects,
                picture.contact * picture.effects,
                picture.shafts * picture.effects * f32::from(!moonlit) * day,
                f32::from(self.cfg.medium),
            ),
            direct: direct.extend(self.cfg.sparkle * sunny * day),
            ambient: ambient.lerp(cloud, storm).extend(self.cfg.fog),
        };
        self.light.update_env(
            &g.queue,
            &mut enc,
            sun,
            storm,
            night,
            frame.direct.truncate(),
            frame.ambient.truncate(),
            &sky,
        );
        // The sun has no lens.
        let eyes = [
            (vp, lens),
            (lights[0], Vec4::ZERO),
            (lights[1], Vec4::ZERO),
            (lights[2], Vec4::ZERO),
        ];
        // Write the camera last so frame retains the centred view for export.
        for (i, (buf, eye)) in self.frames.iter().zip(eyes).enumerate().rev() {
            // Even with the lens inside the jacket, cast a complete shadow.
            frame.shot.x = if i == 0 { view.shot.worn as f32 } else { 0. };
            (frame.vp, frame.lens) = eye;
            g.queue.write_buffer(buf, 0, bytemuck::bytes_of(&frame));
        }
        let crystals = self.cfg.snow_layers.crystals
            && !self.cfg.medium
            && levels[0].z > 0.
            && view.eye.y - hill.height(view.eye.x, view.eye.z) < 5.;
        if crystals {
            self.crystals.place(&mut enc, &self.groups[0], frozen);
        }
        self.size_targets(g, size);
        #[cfg(not(target_arch = "wasm32"))]
        let stage_t2 = std::time::Instant::now();

        let mut subject = crate::particles::Subject::of(s);
        if self.model.is_none() && s.mode != firn_sim::snapshot::SkierMode::Crashed {
            // Follow the drawn jacket in a tuck or a lean. The centre of
            // mass passes well outside the torso during a hard edge change.
            subject.hip = self.part(Bone::Pelvis);
        }
        self.particles.place(
            g,
            &mut enc,
            &view,
            s.time,
            sun,
            &picture,
            air,
            subject,
            hill,
            self.timer.as_ref(),
        );
        #[cfg(not(target_arch = "wasm32"))]
        if self.still.is_some() {
            self.particles.order_still(&mut enc);
        }
        if storm < SHADOWLESS {
            self.cast_shadows(&mut enc, picture.far_shadows(), kept.is_some());
        }
        let take = Take {
            night,
            previous,
            sun: on_picture(vp * sun.extend(0.), lens),
            dof: self.dof,
            focus: view.shot.focus,
            focus_phase: 0.,
            lens,
            shutter,
            smear: view.shot.smear.map(|v| v as f32),
            stops: view.shot.stops as f32 - 0.18 * grazing,
            glass: (view.shot.glass as f32).max(glass),
            optics: view.shot.optics as f32,
            white: {
                // Under cloud a little of the cold stays.
                let share = self.cfg.white * (1. - 0.35 * storm) * (1. - 0.56 * grazing) * day;
                balance(frame.direct.truncate(), frame.ambient.truncate(), share)
            },
            time: s.time as f32,
            step: step.filter(|dt| (0. ..0.5).contains(dt)),
        };
        let picture = picture.at(hour);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(exposure) = self.exposure.take() {
            // Finish all simulation-dependent work with the centred camera.
            g.queue.submit([enc.finish()]);
            self.draw_samples(g, target, frame, picture, take, crystals, &exposure);
            return;
        }
        self.draw_sample(
            g, &mut enc, target, picture, full, take, crystals, frozen, None,
        );
        let cmd = enc.finish();
        #[cfg(not(target_arch = "wasm32"))]
        let stage_t3 = std::time::Instant::now();
        g.queue.submit([cmd]);
        if let Some(t) = &mut self.timer {
            t.finish(g);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f32() * 1e3;
            self.stage_ms = [
                ms(stage_t0, stage_t1),
                ms(stage_t1, stage_t2),
                ms(stage_t2, stage_t3),
                ms(stage_t3, std::time::Instant::now()),
            ];
        }
    }

    /// Fills the shadow maps. The far one is wiped without `far` and stays as it is
    /// when it was `kept` from an earlier picture.
    fn cast_shadows(&mut self, enc: &mut CommandEncoder, far: bool, kept: bool) {
        use crate::character::draw::Pass as SkierPass;
        let shadow_slots = [0u32, 1, 18];
        let shadow_rings = [3usize, 5, 6];
        for i in 0..3 {
            // Wipe a disabled far map only once.
            let blank = i == 2 && !far;
            if i == 2 && kept || blank && self.far_blank {
                continue;
            }
            let timer = self.timer.as_ref().filter(|_| !blank);
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: timer.and_then(|t| t.writes(shadow_slots[i])),
                depth_stencil_attachment: depth_view(&self.light.views[i], LoadOp::Clear(0.)),
                ..Default::default()
            });
            if i == 2 {
                self.far_blank = blank;
            }
            if blank {
                continue;
            }
            pass.set_pipeline(&self.caster);
            pass.set_bind_group(0, &self.groups[i + 1], &[]);
            self.clip.draw_range(&mut pass, shadow_rings[i]);
            // Farther away they know their own shadow.
            if i == 0 {
                self.pipes.draw(&mut pass, crate::pipes::Pass::Sun);
            }
            self.skiers.draw(
                &mut pass,
                SkierPass::Shadow(i),
                &self.groups[i + 1],
                &self.light,
            );
            self.objects
                .draw(&mut pass, 0, Some(i), &self.groups[i + 1], &self.light);
            if i == 0 {
                self.particles.cast(&mut pass, &self.groups[1]);
            }
            if i < 2 {
                self.particles.cast_slide(&mut pass, &self.groups[i + 1]);
            }
        }
    }

    // Only passes that depend on the pixel ray belong below this point.
    fn draw_sample(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        target: &TextureView,
        picture: Settings,
        full: [u32; 2],
        take: Take,
        crystals: bool,
        frozen: bool,
        sample: Option<(&RenderPipeline, bool)>,
    ) {
        use crate::character::draw::Pass as SkierPass;
        let t = self.targets.as_ref().unwrap();
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(2)),
                depth_stencil_attachment: depth_view(&t.depth, LoadOp::Clear(0.)),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.groups[0], &[]);
            if let Some(water) = &self.water {
                water.draw(&mut pass, true);
            }
            pass.set_pipeline(&self.prepass);
            self.clip.draw(&mut pass);
            self.pipes.draw(&mut pass, crate::pipes::Pass::Depth);
            self.ranges.draw_depth(&mut pass);
            self.skiers
                .draw(&mut pass, SkierPass::Depth, &self.groups[0], &self.light);
            self.objects
                .draw(&mut pass, 1, None, &self.groups[0], &self.light);
        }
        if !picture.low
            && let Some(water) = &self.water
        {
            water.reflect(
                enc,
                &self.groups[0],
                &self.ranges,
                &self.skiers,
                &self.light,
            );
        }
        self.effects.run(
            &g.device,
            enc,
            t,
            &self.groups[0],
            &self.light,
            self.timer.as_ref(),
            picture.shaded(),
        );
        let hdr = self.afterglow.resolve(g, t, &self.frames[0]);
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(3)),
                color_attachments: &[attachment(&t.msaa, Some(hdr), LoadOp::Clear(Color::BLACK))],
                depth_stencil_attachment: depth_view(&t.depth, LoadOp::Load),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.groups[0], &[]);
            pass.set_bind_group(1, &self.light.group, &[]);
            if let Some(water) = &self.water {
                water.draw(&mut pass, false);
            }
            pass.set_pipeline(&self.terrain);
            if !frozen {
                self.clip.draw(&mut pass);
            }
            self.pipes.draw(&mut pass, crate::pipes::Pass::Seen);
            self.wall_tracks.draw(&mut pass);
            if !frozen {
                self.ranges.draw(&mut pass);
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(still) = &self.still {
                still.draw(&g.device, &mut pass, &self.clip, &self.ranges);
            }
            // A facet blends with the lit snow and writes depth. Both live
            // and photographic terrain must have supplied colour first.
            if crystals {
                self.crystals.draw(&mut pass, frozen);
            }
            self.ranges.draw_forest(&mut pass);
            // Prepass already populated depth for terrain, ranges, skiers and props,
            // so sky skips every occluded pixel while still lying behind alpha wisps.
            pass.set_pipeline(&self.sky);
            pass.set_bind_group(0, &self.groups[0], &[]);
            pass.set_bind_group(1, &self.light.group, &[]);
            pass.draw(0..3, 0..1);
            self.skiers
                .draw(&mut pass, SkierPass::Colour, &self.groups[0], &self.light);
            self.objects
                .draw(&mut pass, 2, None, &self.groups[0], &self.light);
            self.particles
                .draw_grains(&mut pass, &self.groups[0], &self.light);
        }
        // Colour the ridge while resolved alpha still describes the skier.
        // The powder pass reuses alpha for its optical depth and belongs
        // in front of both the snow and the projected lights.
        self.afterglow.draw(enc, t);
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(19)),
                color_attachments: &[attachment(&t.hdr, None, LoadOp::Load)],
                ..Default::default()
            });
            self.particles
                .draw_puffs(&g.device, &mut pass, t, &self.groups[0], &self.light);
        }
        self.post.run(
            g,
            enc,
            t,
            target,
            picture,
            full,
            take,
            sample,
            self.timer.as_ref(),
        );
    }
}

fn shutter_share(open: f64, dt: f64) -> f64 {
    if (1e-4..=0.05).contains(&dt) {
        (open / dt).min(4.)
    } else {
        0.
    }
}

// On the first exposure a follow shot moves with the skier. Estimate
// just the snow footprint in the new view. A distant trackside camera
// can be nearly still, so fade the estimate out beyond follow distance.
fn cut_footprint(vp: Mat4, velocity: DVec3, distance: f64, open: f64, dt: f64) -> Mat4 {
    let share = shutter_share(open, dt) * (1. - smoothstep(16., 28., distance));
    if share > 0. && velocity != DVec3::ZERO {
        vp * Mat4::from_translation((velocity * (share * dt)).as_vec3()) * vp.inverse()
    } else {
        Mat4::IDENTITY
    }
}

#[cfg(test)]
mod wgsl_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamp_strips_keep_the_edges_of_the_light_cones() {
        let mut lamps = [Vec4::ZERO; 16];
        lamps[0] = Vec4::new(12.5, 0., -12.5, 1.);
        lamps[1] = Vec4::new(-50., 25., 50., -0.3);
        let strips = lamp_tiles(&lamps);
        let mask = |x: usize, y: usize, z: usize| strips[x][0] & strips[y][1] & strips[z][2];
        // A 24 m radius lantern, and a 48 m flood even at partial brightness.
        assert_eq!(mask(18, 16, 15), 1);
        assert_eq!(mask(8, 18, 20), 2);
        assert_eq!(mask(16, 16, 0), 0);
        assert_eq!(mask(17, 16, 20), 0);
    }

    #[test]
    fn dye_bounds_exclude_an_empty_mountain_and_include_each_lane() {
        let mut lanes = [DyeLane::default(); 4];
        let none = dye_bounds(&lanes);
        assert!(none.x > none.z && none.y > none.w);
        for (i, x) in [(1, 140.), (3, 436.)] {
            lanes[i].bounds = Vec4::new(x - 12., 1200., x + 12., 1800.);
            lanes[i].bands[0].x = 10.;
        }
        assert_eq!(dye_bounds(&lanes), Vec4::new(128., 1200., 448., 1800.));
    }

    #[test]
    fn chase_sight_tracks_an_off_centre_rider_through_the_lens() {
        let view = View {
            direction: DVec3::Z,
            roll: 0.2,
            shot: crate::camera::Shot {
                bend: 0.6,
                ..Default::default()
            },
            ..View::default()
        };
        let aspect = 16. / 9.;
        let vp = view.matrix(aspect);
        let lens = view.lens(aspect);
        let sight = |arm| rider_sight(vp, lens, arm);
        let arm = DVec3::new(0.8, -0.6, 3.);
        let (x, y) = view.project_uv(view.eye + arm, aspect).unwrap();
        let p = sight(arm);
        assert!((p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6);
        assert_eq!(p.z, 3.);
        assert!(p.w > 0.);
        assert_eq!(sight(arm * 2.).w, 2. * p.w);
        for outside in [-arm, arm * 0.1, arm * 6.] {
            assert_eq!(sight(outside), Vec4::ZERO);
        }
    }

    #[test]
    fn first_replay_snow_sample_tracks_only_the_new_view() {
        let vp = View::default().matrix(16. / 9.);
        let point = Vec4::new(0., -2., 12., 1.);
        let velocity = DVec3::new(12., -6., 24.);
        let cut = |distance, open, dt| cut_footprint(vp, velocity, distance, open, dt);
        let open = 1. / 120.;
        let shifted = vp * (point + (velocity * open).as_vec3().extend(0.));
        for dt in [1. / 30., 1. / 60., 1. / 120.] {
            let sample = cut(12., open, dt) * (vp * point);
            assert!(sample.abs_diff_eq(shifted, 1e-5));
        }
        // Held frames, seeks, reduced motion and distant views stay sharp.
        for dt in [0., -0.01, 0.2] {
            assert_eq!(cut(12., open, dt), Mat4::IDENTITY);
        }
        assert_eq!(cut(12., 0., 0.016), Mat4::IDENTITY);
        assert_eq!(cut(40., open, 0.016), Mat4::IDENTITY);
    }

    #[test]
    fn pipe_and_prop_shaders_share_the_render_frame() {
        use wgpu::naga::{
            TypeInner,
            front::wgsl::parse_str,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let light = include_str!("light.wgsl");
        for body in [
            include_str!("objects.wgsl"),
            include_str!("render/water.wgsl"),
            concat!(include_str!("snow.wgsl"), include_str!("pipe.wgsl")),
        ] {
            let source = whole(&[light, body].concat());
            let module =
                parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            Validator::new(ValidationFlags::all(), Capabilities::all())
                .validate(&module)
                .unwrap();
            let (_, frame) = module
                .types
                .iter()
                .find(|(_, ty)| ty.name.as_deref() == Some("Frame"))
                .unwrap();
            let TypeInner::Struct { span, .. } = &frame.inner else {
                panic!("expected a frame uniform");
            };
            assert_eq!(*span as usize, size_of::<Frame>());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a WebGPU adapter for still pipelines and live lighting transitions"]
    fn renderer_pipelines_validate_on_gpu() {
        use crate::settings::TimeOfDay;
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut renderer = Renderer::new(&gpu, TextureFormat::Bgra8UnormSrgb);
        renderer.freeze(&gpu);
        renderer.thaw();

        // In play, keep the previous hour until the next ground lighting is ready.
        renderer.in_play();
        let ride = |name| {
            let place = crate::game::loader::tests::dummy(name, "an hour");
            let world = firn_world::World::build(&place).unwrap();
            let spawn = crate::ride::drop_spawn(&world, 0).unwrap();
            let setup = firn_sim::sim::Setup::default();
            Ride::real_mountain(world, spawn, setup, Default::default(), Default::default())
        };
        let sun = |hour: TimeOfDay| glam::Vec3::from(hour.lighting().0).normalize();
        let shown = |renderer: &Renderer, hour: TimeOfDay| {
            renderer.hour.exposure == hour.lighting().3 && renderer.hour.sun == hour.lighting().0
        };
        let [mut one, mut two] = ["One", "Two"].map(ride);
        TimeOfDay::Dawn.apply(&mut renderer.cfg);
        // The first picture of a place has the right light.
        assert_eq!(renderer.place(&gpu, &mut one, 0.).0, sun(TimeOfDay::Dawn));
        assert!(shown(&renderer, TimeOfDay::Dawn));
        TimeOfDay::Midday.apply(&mut renderer.cfg);
        let mut pictures = 1;
        while renderer.place(&gpu, &mut one, 0.).0 == sun(TimeOfDay::Dawn) {
            assert!(shown(&renderer, TimeOfDay::Dawn) && renderer.coming.is_some());
            pictures += 1;
        }
        assert!(pictures > 1);
        assert!(shown(&renderer, TimeOfDay::Midday) && renderer.coming.is_none());
        // Back before it was ready: nothing happens.
        TimeOfDay::LowSun.apply(&mut renderer.cfg);
        renderer.place(&gpu, &mut one, 0.);
        assert!(renderer.coming.is_some());
        TimeOfDay::Midday.apply(&mut renderer.cfg);
        assert_eq!(renderer.place(&gpu, &mut one, 0.).0, sun(TimeOfDay::Midday));
        assert!(renderer.coming.is_none());
        // Another place does not wait for the light of this one, nor take it.
        TimeOfDay::LowSun.apply(&mut renderer.cfg);
        renderer.place(&gpu, &mut one, 0.);
        assert_eq!(renderer.place(&gpu, &mut two, 0.).0, sun(TimeOfDay::LowSun));
        assert!(shown(&renderer, TimeOfDay::LowSun) && renderer.coming.is_none());
        // A still waits.
        renderer.clip.live = false;
        TimeOfDay::Dawn.apply(&mut renderer.cfg);
        assert_eq!(renderer.place(&gpu, &mut two, 0.).0, sun(TimeOfDay::Dawn));
    }
}
