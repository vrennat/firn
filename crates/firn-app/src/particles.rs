//! Age is measured from each parcel's simulation time. Evaluating drag
//! analytically also lets still captures skip drawing the warm-up frames.
use crate::{
    light::*,
    post::{HDR, Targets},
    render::*,
    settings::Settings,
};
use firn_sim::snow::{Spray, Thrown};
use glam::{Vec3, Vec4};
use wgpu::*;
const CAP: usize = 768;
const COPIES: usize = 24;
const WEATHER: usize = 8192;
pub struct Particles {
    powder: crate::powder::Powder,
    suspend_until: f64,
    seeds: Buffer,
    billboards: Buffer,
    indirect: Buffer,
    params: Buffer,
    compute: ComputePipeline,
    inputs: BindGroup,
    draw: RenderPipeline,
    cursor: usize,
    count: usize,
    cached_id: u64,
    cached_draw_group: Option<BindGroup>,
}
impl Particles {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &Light) -> Self {
        let seeds = buffer(d, CAP * 80, BufferUsages::STORAGE);
        let output = buffer(d, (CAP * COPIES + WEATHER) * 48, BufferUsages::STORAGE);
        let billboards = buffer(d, (CAP * COPIES + WEATHER) * 48, BufferUsages::STORAGE);
        let indirect = buffer(d, 16, BufferUsages::INDIRECT | BufferUsages::STORAGE);
        let params = buffer(d, 64, BufferUsages::UNIFORM);
        let module = shader(d, include_str!("spawn.wgsl"));
        let compute = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("snow transport"),
            layout: None,
            module: &module,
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
                output.as_entire_binding(),
                billboards.as_entire_binding(),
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
                    sample_type: TextureSampleType::Depth,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: true,
                },
            ],
        );
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("particles.wgsl")),
        );
        let mut target = ColorTargetState::from(HDR);
        target.blend = Some(BlendState::ALPHA_BLENDING);
        let draw = pipeline(
            d,
            &module,
            Some(&stages(d, &[scene, &light.layout, &resources])),
            "billboard",
            Some(("mist", target)),
            &[],
            None,
            1,
        );
        Self {
            powder: crate::powder::Powder::new(d, scene, light, &output),
            suspend_until: 0.,
            seeds,
            billboards,
            indirect,
            params,
            compute,
            inputs,
            draw,
            cursor: 0,
            count: 0,
            cached_id: 0,
            cached_draw_group: None,
        }
    }
    pub fn clear(&mut self) {
        self.suspend_until = 0.;
        self.count = 0;
        self.cursor = 0;
    }

    pub fn emit(&mut self, q: &Queue, spray: &mut Spray, time: f64) {
        self.emit_timed(q, spray.drain_timed(time));
    }

    pub fn emit_timed(&mut self, q: &Queue, items: impl ExactSizeIterator<Item = (f64, Thrown)>) {
        let start = items.len().saturating_sub(CAP);
        let data: Vec<_> = items
            .skip(start)
            .map(|(time, thrown)| {
                let p = thrown.parcel;
                if p.density < 250. {
                    self.suspend_until = self.suspend_until.max(time + 1.8);
                }
                let mut edge = thrown.edge;
                // Short contact spans come from body impacts. The ragdoll
                // emits at the surface while its contact is already buried.
                let span = edge[1] - edge[0];
                let impact = thrown.span < 0.006 && span.length_squared() < 0.36;
                let lift = if impact {
                    p.position - (edge[0] + edge[1]) * 0.5
                } else {
                    glam::DVec3::ZERO
                };
                edge = edge.map(|point| point + lift);
                // Demo turns can leave a gap of several metres between casts.
                let before = if thrown.edge[0].distance(thrown.previous_edge[0])
                    > 0.25 + 60. * thrown.span
                {
                    edge
                } else {
                    thrown.previous_edge.map(|point| point + lift)
                };
                [
                    edge[0].as_vec3().extend(time as f32),
                    edge[1].as_vec3().extend(p.mass as f32),
                    before[0].as_vec3().extend(thrown.span as f32),
                    before[1].as_vec3().extend(f32::from(impact)),
                    p.velocity.as_vec3().extend(p.density as f32),
                ]
            })
            .collect();
        if data.is_empty() {
            return;
        }
        let split = data.len().min(CAP - self.cursor);
        q.write_buffer(
            &self.seeds,
            (self.cursor * 80) as u64,
            bytemuck::cast_slice(&data[..split]),
        );
        if split < data.len() {
            q.write_buffer(&self.seeds, 0, bytemuck::cast_slice(&data[split..]));
        }
        self.cursor = (self.cursor + data.len()) % CAP;
        self.count = (self.count + data.len()).min(CAP);
    }
    pub fn run(
        &mut self,
        g: &Gpu,
        enc: &mut CommandEncoder,
        t: &Targets,
        scene: &BindGroup,
        light: &Light,
        eye: Vec4,
        height: f32,
        c: Settings,
        wind_xz: [f32; 2],
        centre: Vec3,
        sun: Vec4,
        timer: Option<&crate::timing::Timer>,
    ) {
        let copies = if c.medium { COPIES / 3 } else { COPIES };
        let copies = ((copies as f32 * c.particles.clamp(0.2, 1.)).round() as usize).max(2);
        let flakes = (WEATHER as f32 * (c.snowfall + c.storm * 0.72).clamp(0., 1.)) as usize
            * copies
            / COPIES;
        let drift = ((WEATHER - flakes) as f32 * (c.spindrift + c.storm * 0.45).clamp(0., 1.))
            as usize
            * copies
            / COPIES;
        let count = self.count * copies + flakes + drift;
        if count == 0 {
            return;
        }
        let volume = !c.medium
            && c.volume
            && self.suspend_until > eye.w as f64
            && self.count > 0
            && centre.length() < 50.;
        let data = [
            eye,
            Vec4::new(
                self.count as f32,
                copies as f32,
                flakes as f32,
                count as f32,
            ),
            Vec3::new(c.wind, height, c.plume).extend(f32::from(volume)),
            Vec4::new(wind_xz[0], wind_xz[1], 0., 0.),
        ];
        g.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&data));
        g.queue
            .write_buffer(&self.indirect, 0, bytemuck::cast_slice(&[6u32, 0, 0, 0]));
        {
            let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
                timestamp_writes: timer.and_then(|t| t.compute(6)),
                ..Default::default()
            });
            pass.set_pipeline(&self.compute);
            pass.set_bind_group(0, &self.inputs, &[]);
            pass.dispatch_workgroups((count as u32).div_ceil(64), 1, 1);
        }
        if volume {
            self.powder.draw(
                g, enc, t, scene, light, centre, sun, self.count, copies, timer,
            );
        }
        if self.cached_id != t.id {
            self.cached_draw_group = Some(bind(
                &g.device,
                &self.draw.get_bind_group_layout(2),
                &[
                    self.billboards.as_entire_binding(),
                    BindingResource::TextureView(&t.depth),
                ],
            ));
            self.cached_id = t.id;
        }
        let group = self.cached_draw_group.as_ref().unwrap();
        let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
            timestamp_writes: timer.and_then(|t| t.writes(7)),
            color_attachments: &[attachment(&t.hdr, None, LoadOp::Load)],
            ..Default::default()
        });
        pass.set_pipeline(&self.draw);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &light.group, &[]);
        pass.set_bind_group(2, group, &[]);
        pass.draw_indirect(&self.indirect, 0);
    }
}
