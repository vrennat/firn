use crate::{render::*, settings::Settings};
use wgpu::*;
pub const HDR: TextureFormat = TextureFormat::Rgba16Float;
/// Of the finished picture before it is made as large as the window.
const SMALL: TextureFormat = TextureFormat::Rgb10a2Unorm;
use std::sync::atomic::{AtomicU64, Ordering};

static TARGETS_GEN: AtomicU64 = AtomicU64::new(1);

pub struct Targets {
    pub id: u64,
    pub size: [u32; 2],
    pub depth: TextureView,
    pub msaa: TextureView,
    pub effects: TextureView,
    pub hdr: TextureView,
    pub pyramid: Vec<TextureView>,
}
impl Targets {
    pub fn new(d: &Device, size: [u32; 2]) -> Self {
        let [w, h] = size;
        let make = |label, w, h, fmt, samples| {
            texture(
                d,
                label,
                w,
                h,
                1,
                fmt,
                samples,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default())
        };
        Self {
            id: TARGETS_GEN.fetch_add(1, Ordering::Relaxed),
            size,
            depth: make("z", w, h, TextureFormat::Depth32Float, 4),
            // Only the resolve target survives the forward pass.
            msaa: texture(
                d,
                "forward",
                w,
                h,
                1,
                HDR,
                4,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TRANSIENT_ATTACHMENT,
            )
            .create_view(&Default::default()),
            effects: make(
                "screen occlusion and shafts",
                (w / 2).max(1),
                (h / 2).max(1),
                TextureFormat::Rg8Unorm,
                1,
            ),
            hdr: make("resolve", w, h, HDR, 1),
            pyramid: (1..=5)
                .map(|i| make("bloom", (w >> i).max(1), (h >> i).max(1), HDR, 1))
                .collect(),
        }
    }
}
/// What the camera does to one frame, on top of the settings.
#[derive(Clone, Copy)]
pub struct Take {
    /// Fraction of moonlight in this exposure.
    pub night: f32,
    /// From this frame's picture without the lens to the last one's.
    pub previous: glam::Mat4,
    /// The sun on the picture.
    pub sun: glam::Vec4,
    pub dof: [f32; 2],
    pub focus: crate::camera::photo::Focus,
    /// Rotate the blur disc between native still samples.
    pub focus_phase: f32,
    /// See `lens.wgsl`.
    pub lens: glam::Vec4,
    /// How long the shutter is open, in times from one frame to the next.
    pub shutter: f32,
    /// See [`crate::camera::Shot::smear`].
    pub smear: [f32; 3],
    /// Brighter or darker than the light meter says, in stops.
    pub stops: f32,
    /// Snow on the glass, 0 to 1.
    pub glass: f32,
    pub optics: f32,
    /// White balance.
    pub white: glam::Vec3,
    pub time: f32,
    /// Time since the last frame, s. None after a cut: the meter starts afresh.
    pub step: Option<f32>,
}

/// What a camera multiplies red, green and blue by so that snow facing the sun
/// comes out white. `share` below 1 leaves some of the sun's warmth, 0 all.
pub fn balance(direct: glam::Vec3, ambient: glam::Vec3, share: f32) -> glam::Vec3 {
    const SNOW: glam::Vec3 = glam::Vec3::new(0.89, 0.972, 1.);
    const LUMA: glam::Vec3 = glam::Vec3::new(0.23, 0.68, 0.09);
    let snow = SNOW * (direct + ambient * 0.8);
    // The red of the last sun is what one gets up there for. Nobody's camera
    // takes that out.
    let red = ((snow.x / snow.y.max(1e-3) - 1.12) / 0.28).clamp(0., 1.);
    let share = share * (1. - 0.7 * red * red * (3. - 2. * red));
    let level = LUMA.dot(snow);
    let gain = (level / snow.max(glam::Vec3::splat(1e-3))).powf(share);
    gain * level / LUMA.dot(snow * gain)
}

pub struct Post {
    metering: RenderPipeline,
    metered: TextureView,
    bright: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    rays: RenderPipeline,
    grade: RenderPipeline,
    grade_small: RenderPipeline,
    enlarge: RenderPipeline,
    film: TextureView,
    develop: ComputePipeline,
    bake: BindGroup,
    last: [f32; 3],
    pub(crate) params: Buffer,
    sampler: Sampler,
    srgb: bool,
    cached_id: u64,
    cached_accumulator: Option<RenderPipeline>,
    cached_groups: Vec<BindGroup>,
    /// The finished picture, if it is smaller than the window.
    small: Option<TextureView>,
}
impl Post {
    pub fn new(d: &Device, fmt: TextureFormat) -> Self {
        let m = shader(d, include_str!("post.wgsl"));
        let from =
            |vertex, name, state| pipeline(d, &m, None, vertex, Some((name, state)), &[], None, 1);
        let stage = |name, state| from("screen", name, state);
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let mut up = ColorTargetState::from(HDR);
        // The glow adds up. The brightness in alpha becomes a mean of all sizes.
        up.blend = Some(BlendState {
            color: add,
            alpha: BlendComponent {
                src_factor: BlendFactor::Constant,
                dst_factor: BlendFactor::OneMinusConstant,
                operation: BlendOperation::Add,
            },
        });
        let mut metering = ColorTargetState::from(HDR);
        metering.blend = Some(BlendState::ALPHA_BLENDING);
        let metered = texture(
            d,
            "light meter",
            1,
            1,
            1,
            HDR,
            1,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let params = buffer(d, 256, BufferUsages::UNIFORM);
        let film = d
            .create_texture(&TextureDescriptor {
                label: Some("film curve"),
                size: Extent3d {
                    width: 32,
                    height: 32,
                    depth_or_array_layers: 32,
                },
                dimension: TextureDimension::D3,
                format: HDR,
                mip_level_count: 1,
                sample_count: 1,
                usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let develop = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("grade LUT"),
            layout: None,
            module: &m,
            entry_point: Some("develop"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bake = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &develop.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 7,
                    resource: BindingResource::TextureView(&film),
                },
            ],
        });
        Self {
            film,
            develop,
            bake,
            last: [f32::NAN; 3],
            metering: stage("metering", metering),
            metered,
            bright: stage("bright", HDR.into()),
            down: stage("down", HDR.into()),
            up: stage("up", up),
            rays: stage("rays", HDR.into()),
            grade: from("whole", "grade", fmt.into()),
            grade_small: from("whole", "grade_small", SMALL.into()),
            enlarge: stage("enlarge", fmt.into()),
            params,
            sampler: d.create_sampler(&SamplerDescriptor {
                min_filter: FilterMode::Linear,
                mag_filter: FilterMode::Linear,
                ..Default::default()
            }),
            srgb: fmt.is_srgb(),
            cached_id: 0,
            cached_accumulator: None,
            cached_groups: Vec::new(),
            small: None,
        }
    }
    fn rebuild_groups(
        &mut self,
        d: &Device,
        t: &Targets,
        smaller: bool,
        accumulator: Option<&RenderPipeline>,
    ) {
        self.cached_groups.clear();
        let make = |pipe: &RenderPipeline, views: &[(u32, &TextureView)]| {
            let mut entries: Vec<_> = views
                .iter()
                .map(|&(binding, view)| BindGroupEntry {
                    binding,
                    resource: BindingResource::TextureView(view),
                })
                .collect();
            entries.push(BindGroupEntry {
                binding: 0,
                resource: self.params.as_entire_binding(),
            });
            // The first pass reads single pixels.
            if !std::ptr::eq(pipe, &self.bright) {
                entries.push(BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                });
            }
            d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &pipe.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let chain = &t.pyramid;
        self.cached_groups.push(make(&self.bright, &[(2, &t.hdr)]));
        for pair in chain.windows(2) {
            self.cached_groups.push(make(&self.down, &[(2, &pair[0])]));
        }
        self.cached_groups
            .push(make(&self.metering, &[(2, &chain[chain.len() - 1])]));
        for pair in chain.windows(2).rev() {
            self.cached_groups.push(make(&self.up, &[(2, &pair[1])]));
        }
        self.cached_groups.push(make(&self.rays, &[(2, &chain[0])]));
        self.cached_groups.push(make(
            if smaller {
                &self.grade_small
            } else {
                accumulator.unwrap_or(&self.grade)
            },
            &[
                (2, &t.hdr),
                (3, &chain[0]),
                (4, &t.effects),
                (5, &t.depth),
                (6, &self.film),
                (8, &self.metered),
                (9, &chain[1]),
            ],
        ));
        let small = smaller.then(|| {
            let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
            texture(d, "small", t.size[0], t.size[1], 1, SMALL, 1, usage)
                .create_view(&Default::default())
        });
        if let Some(small) = &small {
            self.cached_groups.push(make(&self.enlarge, &[(2, small)]));
        }
        self.small = small;
        self.cached_id = t.id;
        self.cached_accumulator = accumulator.cloned();
    }
    pub fn run(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        t: &Targets,
        target: &TextureView,
        c: Settings,
        size: [u32; 2],
        take: Take,
        sample: Option<(&RenderPipeline, bool)>,
        timer: Option<&crate::timing::Timer>,
    ) {
        g.queue.write_buffer(
            &self.params,
            0,
            bytemuck::cast_slice(&[
                c.threshold,
                c.bloom,
                c.streak,
                c.radius,
                c.exposure * take.stops.exp2(),
                c.saturation,
                c.contrast,
                c.vignette,
                if self.srgb { 1. } else { 0. },
                take.shutter,
                // Faint: the ring it draws over the snow is in the way of the line.
                c.flare * 0.3 * (1. - take.night),
                take.smear[2],
                take.sun.x,
                take.sun.y,
                take.sun.z,
                take.sun.w,
            ]),
        );
        g.queue
            .write_buffer(&self.params, 64, bytemuck::bytes_of(&take.previous));
        g.queue.write_buffer(
            &self.params,
            128,
            bytemuck::cast_slice(&[
                take.dof[0],
                take.dof[1],
                take.smear[0],
                take.smear[1],
                take.lens.x,
                take.lens.y,
                take.lens.z,
                take.lens.w,
                c.clarity,
                c.sharpen,
                c.grain,
                take.glass * c.glass,
                c.meter * (1. - 0.83 * take.night),
                c.grey,
                c.meter_range,
                take.step.map_or(1., |dt| 1. - (-dt * c.meter_speed).exp()),
                take.time,
                take.optics,
                size[1] as f32 / t.size[1] as f32,
                c.shade * (1. - take.night),
                take.white.x,
                take.white.y,
                take.white.z,
                f32::from(c.shaded()),
                take.focus.distance,
                take.focus.aperture,
                f32::from(take.focus.peaking),
                take.focus_phase,
                take.focus.finish[0],
                take.focus.finish[1],
                take.focus.finish[2],
                take.focus.finish[3],
            ]),
        );
        let controls = [c.saturation, c.contrast, c.shade];
        if self.last != controls {
            let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
                timestamp_writes: timer.and_then(|t| t.compute(7)),
                ..Default::default()
            });
            pass.set_pipeline(&self.develop);
            pass.set_bind_group(0, &self.bake, &[]);
            pass.dispatch_workgroups(8, 8, 8);
            self.last = controls;
        }
        let smaller = t.size != size;
        let accumulator = sample.map(|(pipe, _)| pipe);
        if self.cached_id != t.id
            || self.small.is_some() != smaller
            || self.cached_accumulator.as_ref() != accumulator
        {
            self.rebuild_groups(&g.device, t, smaller, accumulator);
        }
        let mut groups = self.cached_groups.iter();
        // How much of the wider surroundings goes into the brightness around a
        // pixel. High: also broad rolls stand out. Low: only small bumps.
        let wide = Color {
            a: 0.6,
            ..Color::BLACK
        };
        let mut apply = |pipe: &RenderPipeline, dest: &TextureView, add: bool, clock| {
            let group = groups.next();
            // Adapt once per replay instant, including on a cut. Subsequent
            // rays read that same exposure, even with a wide-open shutter.
            if matches!(sample, Some((_, true))) && std::ptr::eq(pipe, &self.metering) {
                return;
            }
            let load = if add {
                LoadOp::Load
            } else if accumulator == Some(pipe) {
                LoadOp::Clear(Color::TRANSPARENT)
            } else {
                LoadOp::Clear(Color::BLACK)
            };
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: clock,
                color_attachments: &[attachment(dest, None, load)],
                ..Default::default()
            });
            pass.set_blend_constant(wide);
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        let mut slots = 8..;
        let mut clock = || timer.and_then(|t| t.writes(slots.next()?));
        let chain = &t.pyramid;
        apply(&self.bright, &chain[0], false, clock());
        for pair in chain.windows(2) {
            apply(&self.down, &pair[1], false, clock());
        }
        // The light meter and the rays are too small to be worth a clock.
        apply(&self.metering, &self.metered, true, None);
        for pair in chain.windows(2).rev() {
            apply(&self.up, &pair[0], true, clock());
        }
        // What the glow does not need any more takes the rays.
        apply(&self.rays, &chain[1], false, None);
        let clock = clock();
        if let Some((pipe, continuing)) = sample {
            debug_assert!(!smaller);
            return apply(pipe, target, continuing, clock);
        }
        let Some(small) = &self.small else {
            return apply(&self.grade, target, false, clock);
        };
        // One clock for both.
        let start = clock.clone().map(|clock| RenderPassTimestampWrites {
            end_of_pass_write_index: None,
            ..clock
        });
        let end = clock.map(|clock| RenderPassTimestampWrites {
            beginning_of_pass_write_index: None,
            ..clock
        });
        apply(&self.grade_small, small, false, start);
        apply(&self.enlarge, target, false, end);
    }
}

pub struct Effects {
    pipe: RenderPipeline,
    /// The targets that hold no shade and no shafts, and need not be wiped again.
    blank: Option<u64>,
    cached_id: u64,
    cached_z: Option<BindGroup>,
}
impl Effects {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &crate::light::Light) -> Self {
        let z = crate::light::layout(
            d,
            &[BindingType::Texture {
                sample_type: TextureSampleType::Depth,
                view_dimension: TextureViewDimension::D2,
                multisampled: true,
            }],
        );
        let m = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("effects.wgsl")),
        );
        let layout = crate::light::stages(d, &[scene, &light.layout, &z]);
        Self {
            pipe: pipeline(
                d,
                &m,
                Some(&layout),
                "dome",
                Some(("effects", TextureFormat::Rg8Unorm.into())),
                &[],
                None,
                1,
            ),
            blank: None,
            cached_id: 0,
            cached_z: None,
        }
    }
    pub fn run(
        &mut self,
        d: &Device,
        enc: &mut CommandEncoder,
        t: &Targets,
        scene: &BindGroup,
        light: &crate::light::Light,
        timer: Option<&crate::timing::Timer>,
        wanted: bool,
    ) {
        if self.cached_id != t.id {
            self.cached_z = Some(bind(
                d,
                &self.pipe.get_bind_group_layout(2),
                &[BindingResource::TextureView(&t.depth)],
            ));
            self.cached_id = t.id;
        }
        let blank = (!wanted).then_some(t.id);
        if blank.is_some() && self.blank == blank {
            return;
        }
        let clock = timer.and_then(|t| t.writes(5));
        // An M2 Max seems to have no clock for a pass that only wipes. The log tells, so
        // wipe until the clock had a look at it.
        self.blank = blank.filter(|_| timer.is_none() || clock.is_some());
        let z = self.cached_z.as_ref().unwrap();
        let mut p = enc.begin_render_pass(&RenderPassDescriptor {
            timestamp_writes: clock,
            // No shade and no shafts.
            color_attachments: &[attachment(&t.effects, None, LoadOp::Clear(Color::RED))],
            ..Default::default()
        });
        if !wanted {
            return;
        }
        p.set_pipeline(&self.pipe);
        p.set_bind_group(0, scene, &[]);
        p.set_bind_group(1, &light.group, &[]);
        p.set_bind_group(2, z, &[]);
        p.draw(0..3, 0..1);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// `grade` blurs only what has alpha, and the camera travels with the skier.
    #[test]
    fn the_skier_stays_out_of_the_blur() {
        let skier = include_str!("skier.wgsl");
        let shades: Vec<_> = (skier.lines())
            .filter(|l| l.contains("return Shade("))
            .collect();
        assert!(!shades.is_empty());
        assert!(shades.iter().all(|l| l.contains(", 0.),")), "{shades:?}");
    }

    const SIZE: [u32; 2] = [256, 160];

    /// The finished picture of plain snow with one odd pixel in the middle.
    fn develop(odd: &str) -> Vec<u8> {
        let pixel = format!("select(vec3f(.6), vec3f({odd}), all(at == vec2u(128u, 80u)))");
        picture(&pixel, SIZE, [0.; 2])
    }

    fn picture(pixel: &str, size: [u32; 2], dof: [f32; 2]) -> Vec<u8> {
        // Paint straight into HDR. Resolving samples first can swallow
        // the non-finite values used to exercise the meter.
        let paint = format!(
            "@fragment fn paint(@builtin(position) p: vec4f) -> @location(0) vec4f {{
                let at = vec2u(p.xy);
                let nan = bitcast<f32>(0x7fc00000u + at.x * 0u);
                let c = {pixel};
                return vec4f(c, 1.);
            }}"
        );
        graded(&paint, size, dof, false)
    }

    fn graded(paint: &str, size: [u32; 2], dof: [f32; 2], msaa: bool) -> Vec<u8> {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let d = &gpu.device;
        let mut post = Post::new(d, TextureFormat::Rgba8Unorm);
        let t = Targets::new(d, size);
        let source = format!(
            "@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
                return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
            }}
            {paint}"
        );
        let paint = Some(("paint", HDR.into()));
        let pipe = pipeline(
            d,
            &shader(d, &source),
            None,
            "corner",
            paint,
            &[],
            msaa.then_some((CompareFunction::Always, true)),
            if msaa { 4 } else { 1 },
        );
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let clear = LoadOp::Clear(Color::BLACK);
            let (color, depth) = if msaa {
                (
                    attachment(&t.msaa, Some(&t.hdr), clear),
                    depth_view(&t.depth, LoadOp::Clear(0.)),
                )
            } else {
                (attachment(&t.hdr, None, clear), None)
            };
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[color],
                depth_stencil_attachment: depth,
                ..Default::default()
            });
            pass.set_pipeline(&pipe);
            pass.draw(0..3, 0..1);
        }
        drop(enc.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[attachment(&t.effects, None, LoadOp::Clear(Color::RED))],
            ..Default::default()
        }));
        let extent = Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        };
        let shown = texture(
            d,
            "picture",
            SIZE[0],
            SIZE[1],
            1,
            TextureFormat::Rgba8Unorm,
            1,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        );
        let cfg = Settings {
            flare: 0.,
            ..Settings::default()
        };
        let take = Take {
            night: 0.,
            previous: glam::Mat4::IDENTITY,
            sun: glam::Vec4::NEG_ONE,
            dof,
            focus: Default::default(),
            focus_phase: 0.,
            lens: glam::Vec4::ZERO,
            shutter: 0.,
            smear: [0., 1., 0.],
            stops: 0.,
            glass: 0.,
            optics: 0.,
            white: glam::Vec3::ONE,
            time: 0.,
            step: None,
        };
        let view = shown.create_view(&Default::default());
        post.run(&gpu, &mut enc, &t, &view, cfg, SIZE, take, None, None);
        gpu.queue.submit([enc.finish()]);
        crate::capture::read_pixels(&gpu, &shown, extent)
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn one_broken_pixel_stays_one_pixel() {
        let clean = develop("vec3f(.6)");
        for odd in ["nan", "1e30 * f32(at.x) * 1e9", "60000."] {
            let mut most = [0_u8; 2];
            for (i, (a, b)) in clean.iter().zip(develop(odd)).enumerate() {
                let (x, y) = (i as i32 / 4 % 256 - 128, i as i32 / 4 / 256 - 80);
                let near = usize::from(x.abs().max(y.abs()) > 3);
                most[near] = most[near].max(a.abs_diff(b));
            }
            eprintln!("{odd}: {most:?} of 255 on and around it");
            assert!(most[1] < 12, "{odd} spreads: {most:?}");
            assert!(odd == "60000." || most[0] < 40, "{odd} shows: {most:?}");
        }
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn replay_defocus_keeps_its_width_after_enlargement() {
        // A thin, sharp ski against distant snow. The top edge pixel
        // includes background at depth sample zero, the bottom at sample three.
        let ski = "
        struct Paint { @location(0) rgba: vec4f, @builtin(frag_depth) z: f32 }
        @fragment fn paint(@builtin(position) p: vec4f, @builtin(sample_index) s: u32) -> Paint {
            let at = vec2u(p.xy);
            let edge = at.x == 127u && s != select(0u, 3u, at.y >= 80u);
            let on_ski = edge || (at.x >= 124u && at.x < 127u);
            if on_ski { return Paint(vec4f(.02, .02, .02, 0.), .006); }
            return Paint(vec4f(.6, .6, .6, 1.), .0006);
        }";
        let clear = graded(ski, SIZE, [0., 0.], true);
        let focused = graded(ski, SIZE, [10., 6.], true);
        for y in [40, 120] {
            let red = |x: usize| (y * SIZE[0] as usize + x) * 4;
            assert!(clear[red(127)] > clear[red(126)] + 10);
            assert!(clear[red(128)] > clear[red(127)] + 10);
            for x in 118..134 {
                let at = red(x);
                assert!(
                    clear[at].abs_diff(focused[at]) <= 3,
                    "focus at ({x}, {y}) changed {} to {}",
                    clear[at],
                    focused[at]
                );
            }
        }

        // A vertical edge at infinity with the lens focused nearby.
        let width = |size: [u32; 2]| {
            let edge = format!("select(vec3f(.02), vec3f(.6), at.x >= {}u)", size[0] / 2);
            let pixels = picture(&edge, size, [10., 8.]);
            let red = |x: usize| f32::from(pixels[(80 * SIZE[0] as usize + x) * 4]);
            let contrast = red(152) - red(104);
            assert!(contrast > 50.);
            (104..152)
                .filter(|&x| (0.1..0.9).contains(&((red(x) - red(104)) / contrast)))
                .count()
        };
        let native = width(SIZE);
        assert!(native >= 4);
        for scene in [[128, 80], [160, 100], [192, 120]] {
            let enlarged = width(scene);
            assert!(
                native.abs_diff(enlarged) <= 2,
                "{scene:?}: {enlarged} vs {native}"
            );
        }
    }

    #[test]
    fn sunlit_snow_comes_out_white_shade_blue_and_alpenglow_red() {
        for time in crate::settings::TimeOfDay::ALL {
            let (_, direct, ambient, _) = time.lighting();
            let (direct, ambient) = (glam::Vec3::from(direct), glam::Vec3::from(ambient));
            let cast = |c: glam::Vec3| c.max_element() / c.min_element();
            let snow = glam::Vec3::new(0.89, 0.972, 1.);
            let sunny = snow * (direct + ambient * 0.8);
            let gain = balance(
                direct,
                ambient,
                if time == crate::settings::TimeOfDay::Night {
                    0.
                } else {
                    0.9
                },
            );
            if time == crate::settings::TimeOfDay::Night {
                assert!(sunny.z > 1.8 * sunny.x && sunny.max_element() < 0.3);
            } else if time == crate::settings::TimeOfDay::Alpenglow {
                let glow = sunny * gain;
                assert!(glow.x > glow.y * 1.12, "the glow is gone: {glow}");
            } else {
                assert!(cast(sunny * gain) < 1.08, "{time:?} {}", sunny * gain);
            }
            assert!(cast(sunny * gain) < cast(sunny) + 0.01, "{time:?}");
            let shade = snow * ambient * gain;
            assert!(shade.z > shade.x * 2., "{time:?} {shade}");
            assert_eq!(balance(direct, ambient, 0.), glam::Vec3::ONE);
        }
    }
}
