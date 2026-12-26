mod contact;

use crate::{camera::View, character::Bone, ride::Ride};
use firn_sim::{
    air::WAVES,
    math::{Pcg32, smoothstep},
    snapshot::Snapshot,
    snow::{Parcel, Thrown},
    terrain::ObstacleKind,
    weather::{Now, outlook::SEA},
};
use wgpu::*;

pub struct Gpu {
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
}
impl Gpu {
    pub async fn try_new(
        instance: &Instance,
        surface: Option<&Surface<'_>>,
    ) -> Result<Self, String> {
        let adapter = instance
            .request_adapter(&RequestAdapterOptions {
                compatible_surface: surface,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("WebGPU adapter unavailable: {e}"))?;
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
            .map_err(|e| format!("WebGPU device request failed: {e}"))?;
        Ok(Self {
            adapter,
            device,
            queue,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn new(instance: &Instance, surface: Option<&Surface<'_>>) -> Self {
        Self::try_new(instance, surface)
            .await
            .expect("WebGPU adapter")
    }
}
use crate::clip::Clip;
use glam::{DVec3, Mat4, Vec3Swizzles, Vec4};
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
fn whole(source: &str) -> String {
    [include_str!("lens.wgsl"), source].concat()
}
pub fn shader(d: &Device, source: &str) -> ShaderModule {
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
            targets: if entry == "mask" { &[] } else { &targets },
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
/// The sun of the time of day, moved round to where the place has it.
fn turned([x, y, z]: [f32; 3], world: Option<&firn_world::World>) -> glam::Vec3 {
    let turn = world.map_or(0., |w| w.mountain().sun.to_radians() as f32);
    let (sin, cos) = turn.sin_cos();
    glam::Vec3::new(x * cos - z * sin, y, z * cos + x * sin)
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
    sea: Vec4,
}
use crate::{light::*, post::*, settings::Settings};
#[cfg(not(target_arch = "wasm32"))]
mod still;
/// Everything that draws the snow underfoot.
const GROUND: &str = concat!(
    include_str!("light.wgsl"),
    include_str!("snow.wgsl"),
    include_str!("dye.wgsl")
);
pub struct Renderer {
    #[cfg(not(target_arch = "wasm32"))]
    still: Option<still::Still>,
    animator: crate::character::Animator,
    poles: crate::poles::Poles,
    pose: crate::mesh::SkinPose,
    pose_time: Option<f64>,
    pub timer: Option<crate::timing::Timer>,
    objects: crate::objects::Objects,
    pub skiers: crate::character::draw::Skiers,
    look: crate::character::Look,
    /// Skiers besides the player's own. Set before a frame; empty by default.
    pub others: Vec<crate::character::draw::Shown>,
    /// Stands in for the player's skier while the wardrobe is open.
    pub model: Option<crate::character::draw::Shown>,
    pub particles: crate::particles::Particles,
    terrain: RenderPipeline,
    ranges: crate::range::Range,
    sky: RenderPipeline,
    caster: RenderPipeline,
    clip: Clip,
    pipes: crate::pipes::Pipes,
    wall_tracks: crate::wall_tracks::WallTracks,
    trails: crate::trails::Trails,
    dye: crate::dye::Dye,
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
    prepass: RenderPipeline,
    targets: Option<Targets>,
    pub fill_ms: f64,
    sky_lut: (f32, [Vec4; 32]),
    dof: [f32; 2],
    /// Decaying snow-on-lens boost from brushing snow-laden pine boughs at speed.
    branch_glass: f32,
}
/// Plants and poles that the skier touched since the last frame: where each stands, and
/// how hard. Leaning ones are touched far from their foot.
fn brushed(s: &Snapshot, world: Option<&firn_world::World>) -> Vec<(glam::DVec3, f32)> {
    use firn_sim::snapshot::SimEvent::*;
    let hits = s.events.iter().filter_map(|e| match *e {
        BranchBrush {
            position,
            intensity,
            ..
        } => Some((position, intensity as f32)),
        // Poles give way like plants, without a snow shower.
        ObstacleHit {
            position,
            speed,
            rock: false,
        } => Some((position, (speed as f32 / 4.).clamp(0.3, 1.))),
        _ => None,
    });
    let foot = |p| world.and_then(|w| w.foot(p)).unwrap_or(p);
    hits.map(|(p, amp)| (foot(p), amp)).collect()
}

/// So much murk hides the sun that nothing has a shadow. The end of `veiled` in light.wgsl.
const SHADOWLESS: f32 = 0.7;

/// Snow that comes off a branch: `mass` kg at a place, on its way with `velocity`.
fn shed(time: f64, at: DVec3, velocity: DVec3, mass: f64, wide: f64) -> (f64, Thrown) {
    let edge = [at - DVec3::X * wide, at + DVec3::X * wide];
    let parcel = Parcel {
        position: at,
        velocity,
        mass,
        density: 110.,
        age: 0.,
    };
    let thrown = Thrown {
        parcel,
        edge,
        previous_edge: edge,
        span: 0.04,
    };
    (time, thrown)
}

/// The front of a gust shakes powder out of the trees it goes through. Asked of each
/// tree four times a second, whatever the frame rate.
fn shaken(ride: &Ride, s: &Snapshot, since: f64, out: &mut Vec<(f64, Thrown)>) {
    const OFTEN: f64 = 0.25;
    let step = (s.time / OFTEN).floor();
    if step == (since / OFTEN).floor() || ride.air().mean.length() * ride.air().swell(s.time) < 4. {
        return;
    }
    let air = ride.air();
    let mut left = 4;
    ride.hill.forest(s.com.x, s.com.z, 55., &mut |o| {
        if o.kind != ObstacleKind::Tree || left == 0 {
            return;
        }
        let wind = air.at(o.position, s.time);
        let rising = wind.length() - air.at(o.position, s.time - OFTEN).length();
        let chance = 0.03 * (wind.length() - 11.) * rising.max(0.);
        let mut rng = Pcg32::new(o.position.x.to_bits() ^ step.to_bits(), 0x5348);
        if rng.unit() < chance {
            left -= 1;
            let up = DVec3::Y * o.height * rng.range(0.35, 0.8);
            let out_there = wind.normalize_or_zero() * 0.12 * o.height;
            let velocity = wind * 0.55 - DVec3::Y * 0.6;
            let at = o.position + up + out_there;
            out.push(shed(s.time, at, velocity, 0.9, 0.1 * o.height));
        }
    });
}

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
        let scene = layout(
            d,
            &[
                uniform(),
                tex(true, false),
                tex(true, false),
                flat,
                flat,
                flat,
                BindingType::Sampler(SamplerBindingType::Filtering),
                flat,
                flat,
                map(TextureViewDimension::D2Array),
            ],
        );
        let forward = stages(d, &[&scene, &light.layout]);
        let depth = stages(d, &[&scene]);
        let dye = crate::dye::Dye::new(g);
        let painted = stages(d, &[&scene, &light.layout, &dye.layout]);
        let terrain = pipeline_culled(
            d,
            &module,
            Some(&painted),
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
            "land_depth",
            None,
            &[],
            Some((CompareFunction::Greater, true)),
            1,
            Some(Face::Back),
        );
        let frames = std::array::from_fn(|_| buffer(d, size_of::<Frame>(), BufferUsages::UNIFORM));
        let clip = Clip::new(d, &g.queue);
        let trails = crate::trails::Trails::new(d);
        let grooves = crate::grooves::Grooves::new(d);
        let groups = std::array::from_fn(|i| clip.group(d, &scene, &frames[i], &trails, &grooves));
        let animator = crate::character::Animator::new(&Default::default());
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            still: None,
            animator,
            poles: Default::default(),
            pose: Default::default(),
            pose_time: None,
            timer: None,
            particles: crate::particles::Particles::new(g, &scene, &light),
            objects: crate::objects::Objects::new(g, &scene, &light),
            skiers: crate::character::draw::Skiers::new(g, &scene, &light),
            look: Default::default(),
            others: vec![],
            model: None,
            terrain,
            ranges: crate::range::Range::new(d, &forward, &depth),
            sky,
            caster,
            clip,
            pipes: crate::pipes::Pipes::new(d, &painted, &depth),
            wall_tracks: crate::wall_tracks::WallTracks::new(d, &forward),
            trails,
            dye,
            ground: 0,
            grooves,
            frames,
            groups,
            cfg: Settings::default(),
            post: Post::new(d, format),
            effects: Effects::new(d, &scene, &light),
            history: None,
            light,
            prepass,
            targets: None,
            fill_ms: 0.,
            sky_lut: (f32::NAN, [Vec4::ZERO; 32]),
            dof: [0., 0.],
            branch_glass: 0.,
        }
    }
    /// Forgets the last skier, so that the next starts with cloth at rest.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_skier(&mut self) {
        self.animator = crate::character::Animator::new(&Default::default());
        self.animator.fit(self.look.body);
        self.pose_time = None;
    }

    /// The poles of the race courses as they lean now.
    pub fn stand(&mut self, poles: &[firn_world::course::poles::Pole]) {
        if self.objects.gates.poles.len() == poles.len() {
            self.objects.gates.poles.copy_from_slice(poles);
        }
    }

    pub fn route_flags(&mut self, flags: &[[glam::DVec3; 2]]) {
        self.objects.route.clear();
        self.objects.route.extend_from_slice(flags);
    }

    /// Dresses the player's skier.
    pub fn wear(&mut self, look: &crate::character::Look) {
        if self.look != *look {
            self.look = look.sanitized();
            self.animator.fit(self.look.body);
        }
    }

    /// The player's skier as last posed.
    pub fn own(&self) -> crate::character::draw::Shown {
        crate::character::draw::Shown {
            pose: self.pose.clone(),
            look: self.look,
            skis: self.animator.skis(),
            fade: 1.,
            on_plinth: false,
        }
    }

    pub fn camera_cut(&mut self) {
        self.history = None;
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

    /// Where the drawn pole tips are in the world.
    fn pole_tips(&self) -> [glam::DVec3; 2] {
        let bones = self.animator.skeleton();
        [Bone::PoleL, Bone::PoleR].map(|pole| {
            let grip = bones.world_bone_position(pole, self.pose.origin, &self.pose.bones);
            let q = bones.world_bone_rotation(pole, &self.pose.bones);
            grip - q * glam::DVec3::Y * bones.pole_len
        })
    }

    /// Where a part of the drawn skier is in the world.
    #[cfg(not(target_arch = "wasm32"))]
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
        if self.pose_time == Some(s.time) {
            return;
        }
        let dt = self
            .pose_time
            .replace(s.time)
            .map_or(1. / 60., |last| (s.time - last).clamp(0., 0.05));
        self.pose = self.animator.update(
            s,
            &crate::character::AnimView {
                ground: &|x, z| hill.height(x, z),
                look_ahead: None,
                dt,
            },
        );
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
        let scale = self.cfg.scale.clamp(0.4, 1.);
        let full = size;
        let size = size.map(|n| ((n as f32 * scale) as u32).max(1));
        let [w, h] = size;
        let mut enc = g.device.create_command_encoder(&Default::default());
        let air = ride.air();
        let swell = air.swell(s.time);
        // The wardrobe has clear daylight, whatever the weather outside.
        let weather = match self.model {
            Some(_) => Now::default(),
            None => ride.weather(s.time),
        };
        // The cloud in the valley hides the sun from who is in it.
        let sea = ride.hill.world().map(|w| w.mountain().heights);
        let sea = sea.filter(|_| weather.sea > 0.);
        let sea = sea.map(|(low, high)| low + weather.sea * (high - low));
        let under = sea.map_or(0., |top| ((top + 45. - view.eye.y) / 90.).clamp(0., 1.));
        self.cfg.storm = weather.murk.max(0.92 * under * under * (3. - 2. * under)) as f32;
        self.cfg.snowfall = weather.snow as f32;
        // Another hill, or new snow on this one: nothing drawn so far is right.
        let moved = std::mem::replace(&mut self.ground, ride.ground()) != ride.ground();
        if moved {
            self.clip.reset();
        }
        if moved {
            self.particles.clear();
        }
        // A replay brings the marks of its run with it.
        let live = override_marks.is_none();
        let mut marks = override_marks.unwrap_or_else(|| ride.marks());
        self.animate(s, &*ride.hill);
        let (mut dragged, sprayed) = self.poles.follow(self.pole_tips(), s.time, &*ride.hill);
        if live {
            if let Some(sim) = ride.sim() {
                for m in &mut dragged {
                    m.weather = sim.tiles.weather() as f32;
                }
            }
            ride.keep_marks(&dragged);
            marks.extend(dragged);
        }
        let shutter = (self.cfg.motion_blur * view.shot.shutter as f32).clamp(0., 0.5);
        let tangent = ride.hill.grain(s.com.x, s.com.z);
        // Pivot the groomer's stripes about the local piste centre. Using
        // the map origin here sweeps them sideways as the trail bends.
        let offset = ride
            .hill
            .world()
            .and_then(|w| w.mountain().piste_x(s.com.z))
            .map_or(0., |x| x * tangent.y - s.com.z * tangent.x);
        let groom = Vec4::new(
            tangent.y as f32,
            -tangent.x as f32,
            firn_sim::snow::CORDUROY_SPACING as f32,
            shutter,
        );
        let sun = turned(self.cfg.sun, ride.hill.world())
            .try_normalize()
            .filter(|v| v.y.abs() < 0.99999)
            .unwrap_or(glam::Vec3::new(0., 0.6, 0.8));
        self.ranges.prepare(g, ride, sun, &mut self.light);
        self.objects.place_flags(ride);
        self.objects.rails.place(&g.device, ride);
        self.objects.gates.place(&g.device, ride);
        self.objects.scenery.place(&g.device, ride);
        self.dye.place(g, ride);
        let aspect = w as f32 / h as f32;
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
            s.pelvis.p,
            &self.cfg,
        );
        let ground = ride.ground();
        // Their tracks are not part of a replay.
        self.grooves.others = if live { ride.take_bands() } else { vec![] };
        let branch_hits = brushed(s, ride.hill.world());
        let mut branch_shed: Vec<(f64, Thrown)> = Vec::new();
        if let Some((_, _, last)) = self.history {
            shaken(ride, s, last, &mut branch_shed);
        }
        let (hill, live_tiles, spray) = ride.snow();
        let replaying = override_tiles.is_some();
        let tiles = override_tiles.unwrap_or(live_tiles);
        self.particles.sluff(&g.queue, view.eye, &tiles.sluff);
        // Interactive tree branch powder dump, snow deposit, and lens snow flakes.
        for ev in &s.events {
            if let firn_sim::snapshot::SimEvent::BranchBrush {
                position,
                intensity,
                ..
            } = *ev
            {
                let amp = intensity as f32;
                // A knee-high plant can flick some snow up at the skis, but
                // only a faceful of branches leaves snow on the lens.
                let high = position.y >= s.pelvis.p.y;
                if high {
                    self.branch_glass = (self.branch_glass + amp * 0.42).min(0.85);
                }
                let intensity = if high { intensity } else { intensity * 0.2 };
                let clumps = (3 + (amp * 4.0) as usize).min(7);
                for c in 0..clumps {
                    let a = c as f64 * 2.39996 + s.time * 7.0;
                    let spread = glam::DVec3::new(
                        a.cos() * 0.45,
                        0.25 + (c % 3) as f64 * 0.28,
                        a.sin() * 0.45,
                    );
                    let pos = position + spread;
                    let vel = s.velocity * 0.32
                        + glam::DVec3::new(
                            a.cos() * 1.4,
                            -0.4 + (c % 2) as f64 * 0.6,
                            a.sin() * 1.4,
                        );
                    branch_shed.push(shed(s.time, pos, vel, 0.45 * intensity, 0.22));
                }
                if high && !replaying {
                    tiles.deposit(position.x, position.z, 0.8 * intensity, 0.35, 160.0);
                }
            }
        }
        self.particles.emit(&g.queue, hill, spray, s.time);
        self.particles
            .emit_timed(&g.queue, hill, sprayed.into_iter());
        if !branch_shed.is_empty() {
            self.particles
                .emit_timed(&g.queue, hill, branch_shed.into_iter());
        }
        self.particles.land(&g.queue, hill, s);
        let skier_hip = s.pelvis.p;
        self.objects.update(
            g,
            view.eye,
            view.direction,
            seen,
            hill,
            self.pose.origin,
            skier_hip,
            s.velocity,
            &branch_hits,
            &air,
            s.time,
        );
        let own = self.model.take().unwrap_or_else(|| self.own());
        let near_shadow = if own.on_plinth { 4.8 } else { 11. };
        let shown = std::iter::once(&own).chain(&self.others);
        self.skiers.place(g, view.eye, seen, s.time, wind, shown);
        self.pipes.update(&g.device, hill, ground, sun, view);
        let frame_units = self.history.map_or(1.0, |(_, _, last)| {
            ((s.time - last).clamp(0.001, 0.05) * 60.0) as f32
        });
        self.trails.step_frames = frame_units;
        self.grooves.step_frames = frame_units;
        let start = crate::shell::now();
        let levels = self.clip.update(&g.queue, hill, view, self.cfg.medium);
        let wiped = (self.trails).show(&g.queue, tiles, replaying);
        if wiped {
            self.grooves.reset();
        }
        self.wall_tracks.update(&g.queue, s, hill, ground, wiped);
        let relief = self.trails.update(&g.queue, hill, tiles, view.eye.xz());
        // Tracks show most in front of the viewer, where the skier is.
        let ahead = view.eye.xz() + view.direction.xz() * 6.;
        self.grooves.weather(tiles.weather() as f32);
        let bands = self.trails.bands();
        let timer = self.timer.as_ref();
        let [grooves, lines @ ..] = (self.grooves).stamp(g, &mut enc, ahead, marks, bands, timer);
        self.fill_ms = (crate::shell::now() - start) * 1000.;
        let lights = Light::matrices(sun, view.eye.as_vec3(), near_shadow);
        // Never integrate a pause, teleport or skipped stretch of a replay into
        // one shutter. Identity also disables temporal corduroy filtering.
        let previous = self
            .history
            .filter(|(_, _, time)| shutter > 0. && s.time > *time && s.time - time <= 0.05)
            .map_or(Mat4::IDENTITY, |(m, eye, _)| {
                m * Mat4::from_translation((view.eye - eye).as_vec3()) * vp.inverse()
            });
        let step = self.history.map(|(_, _, time)| (s.time - time) as f32);
        if let Some(dt) = step.filter(|dt| (0.0..0.5).contains(dt)) {
            self.particles.blown += wind.xz() * f64::from(dt);
            self.branch_glass *= (-dt * 1.15).exp();
            if self.branch_glass < 0.005 {
                self.branch_glass = 0.0;
            }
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
        let bright = glam::Vec3::from(self.cfg.direct);
        let pale = glam::Vec3::splat(bright.dot(glam::Vec3::new(0.3, 0.5, 0.2)));
        let direct = bright.lerp(pale, (1.4 * storm).min(0.85)) * sunny;
        let night = self.cfg.night;
        let mut ambient = glam::Vec3::from(self.cfg.ambient);
        let (head, beam, cloud) = if night {
            let (head, beam) = headlamp(s, view.eye, hill);
            (head, beam, glam::Vec3::new(0.017, 0.029, 0.052))
        } else {
            ambient *= 0.72 + 0.28 * skylight / glam::Vec3::new(0.085, 0.16, 0.25);
            (Vec4::ZERO, Vec4::ZERO, glam::Vec3::new(0.39, 0.49, 0.7))
        };
        // From outside, as in the choice of a drop, one looks at a squall and not
        // through it.
        let outside = view.eye.distance(s.com).max(150.) / 150.;
        let haze = (weather.thickness() / outside) as f32;
        // The clouds sail on the stronger wind far above. It never changes, or the
        // whole sky would jump by the time that has passed.
        let aloft = air.mean.normalize_or(DVec3::new(0.9, 0., -0.44)) * 11. + air.mean * 0.8;
        let drift = (aloft * s.time).as_vec3();
        let mut frame = Frame {
            sky,
            ski_contacts: contact::channels(s, view.eye, &self.animator, &self.pose),
            lens,
            look: Vec4::new(
                offset as f32,
                air.mean.x as f32,
                air.mean.z as f32,
                self.light.trees,
            ),
            lamps: self.objects.scenery.nearest_lamps(view.eye, storm, night),
            head,
            beam,
            shot: Vec4::ZERO,
            gusts: (air.waves(view.eye, s.time)).map(|w| glam::DVec4::from(w).as_vec4()),
            air: Vec4::new(air.gusts as f32, swell as f32, 0., 0.),
            weather: Vec4::new(weather.cloud as f32, haze, drift.x, drift.z),
            sea: sea.map_or(Vec4::ZERO, |top| Vec4::new(top as f32, SEA as f32, 0., 0.)),
            viewport: Vec4::new(w as f32, h as f32, 1. / w as f32, 1. / h as f32),
            groom,
            previous,
            vp,
            inverse: vp.inverse(),
            eye: view.eye.as_vec3().extend(s.time as f32),
            sun: sun.extend(storm),
            levels,
            lights,
            grooves,
            relief,
            lines,
            baked: self.light.place,
            effects: Vec4::new(
                self.cfg.ao,
                self.cfg.contact,
                if night { 0. } else { self.cfg.shafts },
                f32::from(self.cfg.medium),
            ),
            direct: direct.extend(if night { 0. } else { self.cfg.sparkle * sunny }),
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
        for (i, (buf, eye)) in self.frames.iter().zip(eyes).enumerate() {
            // Even with the lens inside the jacket, cast a complete shadow.
            frame.shot.x = if i == 0 { view.shot.worn as f32 } else { 0. };
            (frame.vp, frame.lens) = eye;
            g.queue.write_buffer(buf, 0, bytemuck::bytes_of(&frame));
        }
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(Targets::new(&g.device, size));
        }
        let t = self.targets.as_ref().unwrap();

        self.particles.place(
            g,
            &mut enc,
            &view,
            s.time,
            sun,
            &self.cfg,
            air,
            crate::particles::Subject::of(s),
            hill,
            self.timer.as_ref(),
        );
        let shadow_slots = [0u32, 1, 18];
        let shadow_rings = [3usize, 5, 6];
        for i in (0..3).filter(|_| storm < SHADOWLESS) {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(shadow_slots[i])),
                depth_stencil_attachment: depth_view(&self.light.views[i], LoadOp::Clear(0.)),
                ..Default::default()
            });
            pass.set_pipeline(&self.caster);
            pass.set_bind_group(0, &self.groups[i + 1], &[]);
            self.clip.draw_range(&mut pass, shadow_rings[i]);
            // Farther away they know their own shadow.
            if i == 0 {
                self.pipes.draw(&mut pass, crate::pipes::Pass::Sun);
            }
            self.skiers
                .draw(&mut pass, 0, &self.groups[i + 1], &self.light);
            self.objects
                .draw(&mut pass, 0, &self.groups[i + 1], &self.light);
            if i == 0 {
                self.particles.cast(&mut pass, &self.groups[1]);
            }
        }
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(2)),
                depth_stencil_attachment: depth_view(&t.depth, LoadOp::Clear(0.)),
                ..Default::default()
            });
            pass.set_pipeline(&self.prepass);
            pass.set_bind_group(0, &self.groups[0], &[]);
            self.clip.draw(&mut pass);
            self.pipes.draw(&mut pass, crate::pipes::Pass::Depth);
            self.ranges.draw_depth(&mut pass);
            self.skiers.draw(&mut pass, 1, &self.groups[0], &self.light);
            self.objects
                .draw(&mut pass, 1, &self.groups[0], &self.light);
        }
        self.effects.run(
            &g.device,
            &mut enc,
            t,
            &self.groups[0],
            &self.light,
            self.timer.as_ref(),
        );
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(3)),
                color_attachments: &[attachment(
                    &t.msaa,
                    Some(&t.hdr),
                    LoadOp::Clear(Color::BLACK),
                )],
                depth_stencil_attachment: depth_view(&t.depth, LoadOp::Load),
                ..Default::default()
            });
            pass.set_pipeline(&self.terrain);
            pass.set_bind_group(0, &self.groups[0], &[]);
            pass.set_bind_group(1, &self.light.group, &[]);
            pass.set_bind_group(2, &self.dye.group, &[]);
            #[cfg(not(target_arch = "wasm32"))]
            let frozen = self.still.is_some();
            #[cfg(target_arch = "wasm32")]
            let frozen = false;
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
            // Prepass already populated depth for terrain, ranges, skiers and props,
            // so sky skips every occluded pixel while still lying behind alpha wisps.
            pass.set_pipeline(&self.sky);
            pass.set_bind_group(0, &self.groups[0], &[]);
            pass.set_bind_group(1, &self.light.group, &[]);
            pass.draw(0..3, 0..1);
            self.skiers.draw(&mut pass, 2, &self.groups[0], &self.light);
            self.objects
                .draw(&mut pass, 2, &self.groups[0], &self.light);
            self.particles
                .draw_grains(&mut pass, &self.groups[0], &self.light);
        }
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
            &mut enc,
            t,
            target,
            self.cfg,
            full,
            Take {
                previous,
                sun: on_picture(vp * sun.extend(0.), lens),
                dof: self.dof,
                lens,
                shutter,
                stops: view.shot.stops as f32,
                glass: (view.shot.glass as f32).max(self.branch_glass),
                optics: view.shot.optics as f32,
                white: {
                    // Under cloud a little of the cold stays.
                    let share = if night {
                        0.
                    } else {
                        self.cfg.white * (1. - 0.35 * storm)
                    };
                    balance(frame.direct.truncate(), frame.ambient.truncate(), share)
                },
                time: s.time as f32,
                step: step.filter(|dt| (0. ..0.5).contains(dt)),
            },
            self.timer.as_ref(),
        );
        g.queue.submit([enc.finish()]);
        if let Some(t) = &mut self.timer {
            t.finish(g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gust_shakes_some_snow_out_of_a_wood_and_a_breeze_none() {
        use firn_sim::{sim::Setup, terrain::Terrain as _};
        let shaken_in_a_minute = |wind: f64| {
            let world = firn_world::World::build(firn_world::mountain("firn").unwrap()).unwrap();
            let mut wood = DVec3::ZERO;
            world.forest(1300., 2100., 400., &mut |o| wood = o.position);
            let spawn = crate::ride::drop_spawn(&world, 0).unwrap();
            let setup = Setup {
                wind: DVec3::new(0.6, 0., 0.8) * wind,
                gusts: 0.6,
                ..Default::default()
            };
            let (skier, snow) = Default::default();
            let ride = Ride::real_mountain(world, spawn, setup, skier, snow);
            let mut s = ride.snapshot().clone();
            s.com = wood;
            let mut out = vec![];
            for frame in 1..60 * 60 {
                let since = s.time;
                s.time = f64::from(frame) / 60.;
                shaken(&ride, &s, since, &mut out);
            }
            out.len()
        };
        assert_eq!(shaken_in_a_minute(3.), 0);
        let falls = shaken_in_a_minute(13.);
        println!("{falls} falls of snow in a minute");
        assert!((60..500).contains(&falls), "{falls}");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn renderer_pipelines_validate_on_gpu() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut renderer = Renderer::new(&gpu, TextureFormat::Bgra8UnormSrgb);
        renderer.freeze(&gpu);
        renderer.thaw();
    }
}
