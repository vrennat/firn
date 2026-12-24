use crate::{light::*, mesh::*, models, post::HDR, render::*};
use firn_sim::terrain::{ObstacleKind, Terrain};
use glam::{DVec3, Mat4, Vec4};
use std::ops::Range;
use wgpu::{util::DeviceExt, *};

struct Mesh {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}
impl Mesh {
    fn new<V: bytemuck::Pod>(d: &Device, v: &[V], idx: &[u32]) -> Self {
        let upload = |data, usage| {
            d.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: data,
                usage,
            })
        };
        Self {
            vertices: upload(bytemuck::cast_slice(v), BufferUsages::VERTEX),
            indices: upload(bytemuck::cast_slice(idx), BufferUsages::INDEX),
            count: idx.len() as u32,
        }
    }
    fn draw(&self, p: &mut RenderPass, range: Range<u32>) {
        p.set_vertex_buffer(0, self.vertices.slice(..));
        p.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..self.count, 0, range);
    }
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Rig {
    origin: Vec4,
    /// Unit dual quaternions `[real, dual]` for each bone (`x, y, z, w`).
    bones: [[Vec4; 2]; MAX_BONES],
}

fn mat4_to_dual_quat(m: Mat4) -> [Vec4; 2] {
    let mut q = glam::Quat::from_mat4(&m).normalize();
    if q.w < 0.0 {
        q = -q;
    }
    let t = m.w_axis.truncate();
    let dq = glam::Quat::from_xyzw(t.x, t.y, t.z, 0.0) * q * 0.5;
    [Vec4::from(q), Vec4::from(dq)]
}
pub struct Objects {
    fringe: Vec<firn_sim::terrain::Obstacle>,
    fringe_cell: Option<glam::IVec2>,
    skin: Mesh,
    rig: Buffer,
    pose: BindGroup,
    empty: BindGroup,
    props: Vec<Mesh>,
    instances: Buffer,
    batches: Vec<Range<u32>>,
    batches_scratch: [Vec<[Vec4; 3]>; 24],
    data_scratch: Vec<[Vec4; 3]>,
    pipes: [[RenderPipeline; 2]; 3],
}
impl Objects {
    pub fn new(g: &Gpu, scene: &BindGroupLayout, light: &Light, skin: &SkinMesh) -> Self {
        let d = &g.device;
        let atlas = crate::impostors::atlas(g);
        let tree_sampler = d.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let rig = buffer(d, size_of::<Rig>(), BufferUsages::UNIFORM);
        let bones = layout(
            d,
            &[
                uniform(),
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2Array,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
            ],
        );
        let pose = bind(
            d,
            &bones,
            &[
                rig.as_entire_binding(),
                BindingResource::TextureView(&atlas),
                BindingResource::Sampler(&tree_sampler),
            ],
        );
        let dummy = layout(d, &[]);
        let empty = bind(d, &dummy, &[]);
        let prop = VertexBufferLayout {
            array_stride: size_of::<PropVertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4],
        };
        let inst = VertexBufferLayout {
            array_stride: 48,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![3=>Float32x4,4=>Float32x4,5=>Float32x4],
        };
        let body = VertexBufferLayout {
            array_stride: size_of::<SkinVertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4,3=>Float32x4,4=>Uint16x4,5=>Float32x4],
        };
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("objects.wgsl")),
        );
        let pipes = std::array::from_fn(|i| {
            let forward = i == 2;
            let pl = stages(
                d,
                &[scene, if forward { &light.layout } else { &dummy }, &bones],
            );
            let make = |vs, buffers: &[Option<VertexBufferLayout>], cull: Option<Face>| {
                pipeline_culled(
                    d,
                    &module,
                    Some(&pl),
                    vs,
                    Some((if forward { "painted" } else { "mask" }, HDR.into())),
                    buffers,
                    Some((CompareFunction::GreaterEqual, !forward)),
                    if i == 0 { 1 } else { 4 },
                    cull,
                )
            };
            [
                make("skin", &[Some(body.clone())], Some(Face::Back)),
                make("prop", &[Some(prop.clone()), Some(inst.clone())], None),
            ]
        });
        let props = (0..24)
            .map(|i| {
                let mesh = models::prop(i / 4, i % 4);
                Self::upload_prop(d, &mesh)
            })
            .collect();
        Self {
            fringe: Vec::new(),
            fringe_cell: None,
            skin: Mesh::new(d, &skin.vertices, &skin.indices),
            rig,
            pose,
            empty,
            props,
            instances: buffer(d, 48, BufferUsages::VERTEX),
            batches: vec![],
            batches_scratch: Default::default(),
            data_scratch: Vec::new(),
            pipes,
        }
    }
    fn upload_prop(d: &Device, m: &PropMesh) -> Mesh {
        Mesh::new(d, &m.vertices, &m.indices)
    }
    pub fn update(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        direction: DVec3,
        vp: Mat4,
        hill: &dyn Terrain,
        extras: &[firn_sim::terrain::Obstacle],
        pose: &SkinPose,
    ) {
        let mut rig = Rig {
            origin: (pose.origin - eye).as_vec3().extend(pose.snow_cling),
            bones: [[Vec4::W, Vec4::ZERO]; MAX_BONES],
        };
        for (dst, &m) in rig.bones.iter_mut().zip(&pose.bones) {
            *dst = mat4_to_dual_quat(m);
        }
        g.queue.write_buffer(&self.rig, 0, bytemuck::bytes_of(&rig));
        // Extract 5 valid planes (L, R, B, T, near) from the reverse-Z infinite perspective VP.
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let planes = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - r2].map(|pl| {
            let n = pl.truncate().length().max(1e-6);
            pl / n
        });
        for b in &mut self.batches_scratch {
            b.clear();
        }
        let batches = &mut self.batches_scratch;
        let mut add = |o: &firn_sim::terrain::Obstacle| {
            let tree = o.kind == ObstacleKind::Tree;
            let p = (o.position - eye).as_vec3();
            let scale = if tree { o.height } else { o.radius } as f32;
            let shape = o.variant as usize % 3 + if tree { 0 } else { 3 };
            let dist = p.length();
            if dist > 210. && p.dot(direction.as_vec3()) < -scale {
                return;
            }
            // Keep obstacles within the far shadow cascade (+/-88 m) even if off-screen.
            if dist > 95. {
                let c = p + glam::Vec3::Y * (scale * 0.5);
                let r = scale * if tree { 0.65 } else { 1.15 } + 0.5;
                if planes.iter().any(|pl| pl.truncate().dot(c) + pl.w < -r) {
                    return;
                }
            }
            let near = if tree {
                // Fade a whole crown if the camera-to-rider segment enters it.
                let arm = (pose.origin - eye).as_vec3() * glam::Vec3::new(1., 0., 1.);
                let gap = p - arm * (p.dot(arm) / arm.length_squared().max(0.01)).clamp(0., 1.);
                ((gap.x.hypot(gap.z) - scale * models::RADII[shape] - 0.95) / 0.68).clamp(0., 1.)
            } else {
                1.
            };
            // Small rocks sit on the full-resolution height field. Once
            // the terrain spacing exceeds their diameter, let the cliff
            // shader take over before their bases detach from the ground.
            let fade = if tree {
                near * ((850. - dist) / 100.).clamp(0., 1.)
            } else {
                ((scale.mul_add(90., 84.).min(245.) - dist) / 52.).clamp(0., 1.)
            };
            let mut low = 0.;
            for (k, edge) in [22., 49., 95., 1200.].into_iter().enumerate() {
                let high = fade * ((edge * 1.08 - dist) / (edge * 0.16)).clamp(0., 1.);
                if high > low {
                    let yaw = (o.variant % 8192) as f32 * 2.4;
                    let a = if k == 3 && tree { -p.x.atan2(p.z) } else { yaw };
                    let layer = if k == 3 && tree {
                        crate::impostors::layer(shape, yaw - a)
                    } else {
                        -1.
                    };
                    batches[shape * 4 + k].push([
                        p.extend(scale),
                        Vec4::new(a.cos(), a.sin(), low, high),
                        Vec4::new(
                            layer,
                            f32::from(tree),
                            f32::from(tree && o.variant.is_multiple_of(13)),
                            yaw,
                        ),
                    ]);
                }
                low = high;
            }
        };
        hill.obstacles(eye.x, eye.z, 850., &mut add);
        let cell = (glam::DVec2::new(eye.x, eye.z) / 64.).floor().as_ivec2();
        if self.fringe_cell != Some(cell) {
            self.fringe_cell = Some(cell);
            self.fringe.clear();
            crate::range::fringe(cell, hill, &mut |o| self.fringe.push(*o));
        }
        self.fringe.iter().for_each(&mut add);
        extras.iter().for_each(add);
        self.data_scratch.clear();
        self.batches.clear();
        for b in &self.batches_scratch {
            let start = self.data_scratch.len() as u32;
            self.data_scratch.extend_from_slice(b);
            self.batches.push(start..self.data_scratch.len() as u32);
        }
        let bytes = bytemuck::cast_slice(&self.data_scratch);
        if bytes.len() as u64 > self.instances.size() {
            self.instances = buffer(
                &g.device,
                bytes.len().next_power_of_two(),
                BufferUsages::VERTEX,
            );
        }
        if !bytes.is_empty() {
            g.queue.write_buffer(&self.instances, 0, bytes);
        }
    }
    pub fn draw(&self, p: &mut RenderPass, stage: usize, frame: &BindGroup, light: &Light) {
        p.set_pipeline(&self.pipes[stage][0]);
        p.set_bind_group(0, frame, &[]);
        p.set_bind_group(
            1,
            if stage == 2 {
                &light.group
            } else {
                &self.empty
            },
            &[],
        );
        p.set_bind_group(2, &self.pose, &[]);
        self.skin.draw(p, 0..1);
        p.set_pipeline(&self.pipes[stage][1]);
        p.set_vertex_buffer(1, self.instances.slice(..));
        for (mesh, r) in self.props.iter().zip(&self.batches) {
            if !r.is_empty() {
                mesh.draw(p, r.clone());
            }
        }
    }
}
