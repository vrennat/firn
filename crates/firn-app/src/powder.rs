//! High quality powder suspension. Grid follows the skier, biased
//! upstream to give transported grains room to come to rest.
use crate::{
    light::*,
    post::{HDR, Targets},
    render::*,
    timing::Timer,
};
use glam::{Vec3, Vec4};
use wgpu::*;

pub struct Powder {
    grid: Buffer,
    cells: Buffer,
    bounds: Buffer,
    splat: ComputePipeline,
    deposit: BindGroup,
    shade: ComputePipeline,
    scatter: BindGroup,
    lit: TextureView,
    sampler: Sampler,
    march: RenderPipeline,
    overlay: RenderPipeline,
    cached_id: u64,
    cached_march_group: Option<BindGroup>,
    cached_overlay_group: Option<BindGroup>,
}
impl Powder {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &Light, dust: &Buffer) -> Self {
        let grid = buffer(d, 32, BufferUsages::UNIFORM);
        let bounds = buffer(d, 32, BufferUsages::STORAGE);
        let cells = buffer(d, 112 * 64 * 144 * 4, BufferUsages::STORAGE);
        let volume = d.create_texture(&TextureDescriptor {
            label: Some("powder light"),
            size: Extent3d {
                width: 112,
                height: 64,
                depth_or_array_layers: 144,
            },
            dimension: TextureDimension::D3,
            format: TextureFormat::Rgba8Unorm,
            mip_level_count: 1,
            sample_count: 1,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let lit = volume.create_view(&Default::default());
        let m = shader(d, include_str!("powder.wgsl"));
        let make = |entry| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &m,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let splat = make("splat");
        let shade = make("illuminate");
        let deposit = bind(
            d,
            &splat.get_bind_group_layout(0),
            &[
                grid.as_entire_binding(),
                cells.as_entire_binding(),
                dust.as_entire_binding(),
                bounds.as_entire_binding(),
            ],
        );
        let scatter = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &shade.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: grid.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: cells.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: bounds.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 4,
                    resource: BindingResource::TextureView(&lit),
                },
            ],
        });
        let resources = layout(
            d,
            &[
                uniform(),
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D3,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
                BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: true,
                },
                BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ],
        );
        let march = pipeline(
            d,
            &shader(
                d,
                concat!(include_str!("light.wgsl"), include_str!("cloud.wgsl")),
            ),
            Some(&stages(d, &[scene, &light.layout, &resources])),
            "dome",
            Some(("march", HDR.into())),
            &[],
            None,
            1,
        );
        let mut target = ColorTargetState::from(HDR);
        target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let overlay = pipeline(
            d,
            &shader(d, include_str!("composite.wgsl")),
            None,
            "screen",
            Some(("composite", target)),
            &[],
            None,
            1,
        );
        let sampler = d.create_sampler(&SamplerDescriptor {
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        Self {
            grid,
            cells,
            bounds,
            splat,
            deposit,
            shade,
            scatter,
            lit,
            sampler,
            march,
            overlay,
            cached_id: 0,
            cached_march_group: None,
            cached_overlay_group: None,
        }
    }
    pub fn draw(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        t: &Targets,
        scene: &BindGroup,
        light: &Light,
        centre: Vec3,
        sun: Vec4,
        count: usize,
        copies: usize,
        timer: Option<&Timer>,
    ) {
        let origin = centre - Vec3::new(7., 3., 9.);
        g.queue.write_buffer(
            &self.grid,
            0,
            bytemuck::cast_slice(&[origin.extend(copies as f32), sun]),
        );
        enc.clear_buffer(&self.cells, 0, None);
        enc.clear_buffer(&self.bounds, 0, None);
        for (slot, pipeline, group, [x, y, z]) in [
            (18, &self.splat, &self.deposit, [count as u32 * 4, 1, 1]),
            (19, &self.shade, &self.scatter, [28, 16, 36]),
        ] {
            let mut p = enc.begin_compute_pass(&ComputePassDescriptor {
                timestamp_writes: timer.and_then(|t| t.compute(slot)),
                ..Default::default()
            });
            p.set_pipeline(pipeline);
            p.set_bind_group(0, group, &[]);
            p.dispatch_workgroups(x, y, z);
        }
        if self.cached_id != t.id {
            self.cached_march_group = Some(bind(
                &g.device,
                &self.march.get_bind_group_layout(2),
                &[
                    self.grid.as_entire_binding(),
                    BindingResource::TextureView(&self.lit),
                    BindingResource::Sampler(&self.sampler),
                    BindingResource::TextureView(&t.depth),
                    self.bounds.as_entire_binding(),
                ],
            ));
            self.cached_overlay_group = Some(bind(
                &g.device,
                &self.overlay.get_bind_group_layout(0),
                &[
                    BindingResource::TextureView(&t.pyramid[0]),
                    BindingResource::Sampler(&self.sampler),
                    BindingResource::TextureView(&t.depth),
                ],
            ));
            self.cached_id = t.id;
        }
        let view = &t.pyramid[0];
        {
            let group = self.cached_march_group.as_ref().unwrap();
            let mut p = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[attachment(view, None, LoadOp::Clear(Color::TRANSPARENT))],
                timestamp_writes: timer.and_then(|t| t.writes(20)),
                ..Default::default()
            });
            p.set_pipeline(&self.march);
            p.set_bind_group(0, scene, &[]);
            p.set_bind_group(1, &light.group, &[]);
            p.set_bind_group(2, group, &[]);
            p.draw(0..3, 0..1);
        }
        let group = self.cached_overlay_group.as_ref().unwrap();
        let mut p = enc.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[attachment(&t.hdr, None, LoadOp::Load)],
            timestamp_writes: timer.and_then(|t| t.writes(21)),
            ..Default::default()
        });
        p.set_pipeline(&self.overlay);
        p.set_bind_group(0, group, &[]);
        p.draw(0..3, 0..1);
    }
}
