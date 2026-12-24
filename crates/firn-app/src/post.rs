use crate::{render::*, settings::Settings};
use wgpu::*;
pub const HDR: TextureFormat = TextureFormat::Rgba16Float;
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
pub struct Post {
    bright: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    grade: RenderPipeline,
    film: TextureView,
    develop: ComputePipeline,
    bake: BindGroup,
    last: [f32; 2],
    params: Buffer,
    sampler: Sampler,
    srgb: bool,
    cached_id: u64,
    cached_groups: Vec<BindGroup>,
}
impl Post {
    pub fn new(d: &Device, fmt: TextureFormat) -> Self {
        let m = shader(d, include_str!("post.wgsl"));
        let stage =
            |name, state| pipeline(d, &m, None, "screen", Some((name, state)), &[], None, 1);
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let mut up = ColorTargetState::from(HDR);
        up.blend = Some(BlendState {
            color: add,
            alpha: add,
        });
        let params = buffer(d, 144, BufferUsages::UNIFORM);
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
            last: [f32::NAN; 2],
            bright: stage("bright", HDR.into()),
            down: stage("down", HDR.into()),
            up: stage("up", up),
            grade: stage("grade", fmt.into()),
            params,
            sampler: d.create_sampler(&SamplerDescriptor {
                min_filter: FilterMode::Linear,
                mag_filter: FilterMode::Linear,
                ..Default::default()
            }),
            srgb: fmt.is_srgb(),
            cached_id: 0,
            cached_groups: Vec::new(),
        }
    }
    fn rebuild_groups(&mut self, d: &Device, t: &Targets) {
        self.cached_groups.clear();
        let make = |pipe: &RenderPipeline, source: &TextureView, extra: Option<&TextureView>| {
            let mut entries = vec![
                self.params.as_entire_binding(),
                BindingResource::Sampler(&self.sampler),
                BindingResource::TextureView(source),
            ];
            if let Some(view) = extra {
                entries.push(BindingResource::TextureView(view));
                entries.push(BindingResource::TextureView(&t.effects));
                entries.push(BindingResource::TextureView(&t.depth));
                entries.push(BindingResource::TextureView(&self.film));
            }
            bind(d, &pipe.get_bind_group_layout(0), &entries)
        };
        let chain = &t.pyramid;
        self.cached_groups.push(make(&self.bright, &t.hdr, None));
        for pair in chain.windows(2) {
            self.cached_groups.push(make(&self.down, &pair[0], None));
        }
        for pair in chain.windows(2).rev() {
            self.cached_groups.push(make(&self.up, &pair[1], None));
        }
        self.cached_groups
            .push(make(&self.grade, &t.hdr, Some(&chain[0])));
        self.cached_id = t.id;
    }
    pub fn run(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        t: &Targets,
        target: &TextureView,
        c: Settings,
        previous: glam::Mat4,
        sun: glam::Vec4,
        dof: [f32; 2],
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
                c.exposure,
                c.saturation,
                c.contrast,
                c.vignette,
                if self.srgb { 1. } else { 0. },
                c.motion_blur,
                c.flare,
                f32::from(c.era),
                sun.x,
                sun.y,
                sun.z,
                sun.w,
            ]),
        );
        g.queue
            .write_buffer(&self.params, 64, bytemuck::bytes_of(&previous));
        g.queue.write_buffer(
            &self.params,
            128,
            bytemuck::cast_slice(&[dof[0], dof[1], 0., 0.]),
        );
        let controls = [c.saturation, c.contrast];
        if self.last != controls {
            let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
                timestamp_writes: timer.and_then(|t| t.compute(22)),
                ..Default::default()
            });
            pass.set_pipeline(&self.develop);
            pass.set_bind_group(0, &self.bake, &[]);
            pass.dispatch_workgroups(8, 8, 8);
            self.last = controls;
        }
        if self.cached_id != t.id {
            self.rebuild_groups(&g.device, t);
        }
        let mut slot = 8;
        let mut g_idx = 0;
        let mut apply = |pipe: &RenderPipeline, dest: &TextureView, add: bool| {
            let load = if add {
                LoadOp::Load
            } else {
                LoadOp::Clear(Color::BLACK)
            };
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                timestamp_writes: timer.and_then(|t| t.writes(slot)),
                color_attachments: &[attachment(dest, None, load)],
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &self.cached_groups[g_idx], &[]);
            pass.draw(0..3, 0..1);
            slot += 1;
            g_idx += 1;
        };
        let chain = &t.pyramid;
        apply(&self.bright, &chain[0], false);
        for pair in chain.windows(2) {
            apply(&self.down, &pair[1], false);
        }
        for pair in chain.windows(2).rev() {
            apply(&self.up, &pair[0], true);
        }
        apply(&self.grade, target, false);
    }
}

pub struct Effects {
    pipe: RenderPipeline,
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
    ) {
        if self.cached_id != t.id {
            self.cached_z = Some(bind(
                d,
                &self.pipe.get_bind_group_layout(2),
                &[BindingResource::TextureView(&t.depth)],
            ));
            self.cached_id = t.id;
        }
        let z = self.cached_z.as_ref().unwrap();
        let mut p = enc.begin_render_pass(&RenderPassDescriptor {
            timestamp_writes: timer.and_then(|t| t.writes(5)),
            color_attachments: &[attachment(&t.effects, None, LoadOp::Clear(Color::BLACK))],
            ..Default::default()
        });
        p.set_pipeline(&self.pipe);
        p.set_bind_group(0, scene, &[]);
        p.set_bind_group(1, &light.group, &[]);
        p.set_bind_group(2, z, &[]);
        p.draw(0..3, 0..1);
    }
}
