use crate::{camera::View, ride::Ride};
use firn_sim::snapshot::Snapshot;
use wgpu::{util::DeviceExt, *};

pub struct Gpu {
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
}
impl Gpu {
    pub async fn new(instance: &Instance, surface: Option<&Surface<'_>>) -> Self {
        let adapter = instance
            .request_adapter(&RequestAdapterOptions {
                compatible_surface: surface,
                ..Default::default()
            })
            .await
            .expect("WebGPU adapter");
        let (device, queue) = adapter
            .request_device(&DeviceDescriptor::default())
            .await
            .unwrap();
        Self {
            adapter,
            device,
            queue,
        }
    }
}
pub struct Renderer {
    line: RenderPipeline,
}
impl Renderer {
    pub fn new(gpu: &Gpu, format: TextureFormat) -> Self {
        let module = gpu.device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(
                "
 @vertex fn vs(@location(0)p:vec4f)->@builtin(position) vec4f{return p;}
 @fragment fn fs()->@location(0) vec4f{return vec4f(0.04,0.07,0.32,1);}
 "
                .into(),
            ),
        });
        let line = gpu
            .device
            .create_render_pipeline(&RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: VertexState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    buffers: &[Some(VertexBufferLayout {
                        array_stride: 16,
                        step_mode: VertexStepMode::Vertex,
                        attributes: &vertex_attr_array![0=>Float32x4],
                    })],
                },
                primitive: PrimitiveState {
                    topology: PrimitiveTopology::LineList,
                    ..Default::default()
                },
                multisample: Default::default(),
                depth_stencil: None,
                fragment: Some(FragmentState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            });
        Self { line }
    }
    pub fn draw(
        &mut self,
        g: &Gpu,
        target: &TextureView,
        size: [u32; 2],
        ride: &mut Ride,
        s: &Snapshot,
        view: View,
    ) {
        let (hill, tiles, spray) = ride.snow();
        tiles.drain_dirty();
        spray.drain_new();
        let vp = view.matrix(size[0] as f32 / size[1] as f32);
        let mut vertices = vec![];
        let mut segment = |a, b| {
            for p in [a, b] {
                let d: glam::DVec3 = p - view.eye;
                vertices.push(vp * d.as_vec3().extend(1.));
            }
        };
        for i in -15..16 {
            for j in -8..30 {
                let p = |dx, dz| {
                    let x = s.com.x.floor() + f64::from(i + dx);
                    let z = s.com.z.floor() + f64::from(j + dz);
                    glam::DVec3::new(x, hill.height(x, z), z)
                };
                segment(p(0, 0), p(1, 0));
                segment(p(0, 0), p(0, 1));
            }
        }
        for ski in &s.skis {
            segment(ski.pose.p, s.pelvis.p);
            segment(
                ski.pose.p - ski.pose.forward(),
                ski.pose.p + ski.pose.forward(),
            );
        }
        segment(s.pelvis.p, s.upper.p);
        let buf = g.device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&vertices),
            usage: BufferUsages::VERTEX,
        });
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::WHITE),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.line);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        g.queue.submit([enc.finish()]);
    }
}
