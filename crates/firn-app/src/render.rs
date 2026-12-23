use crate::{camera::View, ride::Ride};
use firn_sim::snapshot::Snapshot;
use wgpu::*;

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
use crate::clip::Clip;
use glam::{Mat4, Vec4};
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
pub fn shader(d: &Device, source: &str) -> ShaderModule {
    d.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(source.into()),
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
        primitive: Default::default(),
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
            targets: &targets,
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
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Frame {
    vp: Mat4,
    inverse: Mat4,
    eye: Vec4,
    sun: Vec4,
    levels: [Vec4; 10],
}
pub struct Renderer {
    terrain: RenderPipeline,
    clip: Clip,
    frame: Buffer,
    group: BindGroup,
    depth: Option<Texture>,
    pub fill_ms: f64,
}
impl Renderer {
    pub fn new(g: &Gpu, format: TextureFormat) -> Self {
        let d = &g.device;
        let module = shader(d, include_str!("snow.wgsl"));
        let terrain = pipeline(
            d,
            &module,
            None,
            "land",
            Some(("snow", format.into())),
            &[],
            Some((CompareFunction::Greater, true)),
            1,
        );
        let frame = buffer(d, size_of::<Frame>(), BufferUsages::UNIFORM);
        let clip = Clip::new(d);
        let group = clip.group(d, &terrain.get_bind_group_layout(0), &frame);
        Self {
            terrain,
            clip,
            frame,
            group,
            depth: None,
            fill_ms: 0.,
        }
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
        let [w, h] = size;
        let (hill, tiles, spray) = ride.snow();
        spray.drain_new();
        let start = crate::shell::now();
        let levels = self.clip.update(&g.queue, hill, tiles, view);
        self.fill_ms = (crate::shell::now() - start) * 1000.;
        let vp = view.matrix(w as f32 / h as f32);
        let frame = Frame {
            vp,
            inverse: vp.inverse(),
            eye: view.eye.as_vec3().extend(s.time as f32),
            sun: Vec4::new(-0.88, 0.34, 0.32, 0.).normalize(),
            levels,
        };
        g.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        if self
            .depth
            .as_ref()
            .is_none_or(|t| [t.width(), t.height()] != size)
        {
            self.depth = Some(texture(
                &g.device,
                "depth",
                w,
                h,
                1,
                TextureFormat::Depth32Float,
                1,
                TextureUsages::RENDER_ATTACHMENT,
            ));
        }
        let depth = self
            .depth
            .as_ref()
            .unwrap()
            .create_view(&Default::default());
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[attachment(target, None, LoadOp::Clear(Color::BLACK))],
                depth_stencil_attachment: depth_view(&depth, LoadOp::Clear(0.)),
                ..Default::default()
            });
            pass.set_pipeline(&self.terrain);
            pass.set_bind_group(0, &self.group, &[]);
            self.clip.draw(&mut pass);
        }
        g.queue.submit([enc.finish()]);
    }
}
