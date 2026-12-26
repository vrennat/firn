use crate::branches::Branches;
use crate::{light::*, mesh::*, models, post::HDR, render::*};
use firn_sim::terrain::{ObstacleKind, Terrain};
use firn_world::Marker;
use glam::{DVec3, Mat4, Vec3Swizzles, Vec4};
use std::ops::Range;
use wgpu::{util::DeviceExt, *};

pub(crate) struct Mesh {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}
impl Mesh {
    pub fn new<V: bytemuck::Pod>(d: &Device, v: &[V], idx: &[u32]) -> Self {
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
    pub fn draw(&self, p: &mut RenderPass, range: Range<u32>) {
        p.set_vertex_buffer(0, self.vertices.slice(..));
        p.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..self.count, 0, range);
    }
}
/// Flexible markers on jump lips and Expedition routes.
#[derive(Clone, Copy, Debug)]
struct Flag {
    foot: DVec3,
    /// Level direction the cloth points in.
    out: glam::Vec2,
    kind: FlagKind,
}

#[derive(Clone, Copy, Debug)]
enum FlagKind {
    Kicker,
    Cliff,
    GateNextLeft,
    GateNextRight,
    GateLaterLeft,
    GateLaterRight,
}

/// Shapes and detail levels of trees and rocks. The flags and route gates come after them.
const PROPS: usize = 24;
const FLAGS: usize = 6;
/// Linear RGB for jump lip and cliff bamboo flags (`FlagKind::Kicker`, `FlagKind::Cliff`).
const CLOTH: [[f32; 3]; 2] = [[1., 0.13, 0.005], [0.8, 0.005, 0.24]];

fn flag(m: &Marker) -> Flag {
    Flag {
        foot: DVec3::new(m.x, 0., m.z),
        out: glam::DVec2::from(m.out).as_vec2(),
        kind: if m.cliff {
            FlagKind::Cliff
        } else {
            FlagKind::Kicker
        },
    }
}

/// The first of the last four numbers of an instance picks a picture of a tree, or
/// below zero a mesh. Below -1 the mesh gives way to a skier although it does not sway
/// in the wind, or is `tall` units of its own high in place of about one. The shader
/// bends each unit by the rest, so that the top of all of them goes over as far.
pub(crate) fn springy(tall: f32) -> f32 {
    -1. - 1. / tall
}

pub struct Objects {
    fringe: Vec<firn_sim::terrain::Obstacle>,
    fringe_cell: Option<glam::IVec2>,
    /// The flags and the number of the hill they stand on.
    flags: (u64, Vec<Flag>),
    pub(crate) route: Vec<[DVec3; 2]>,
    pub rails: crate::rails::Rails,
    pub gates: crate::gates::Gates,
    pub scenery: crate::scenery::Scenery,
    trees: BindGroup,
    brush_buf: Buffer,
    branches: Branches,
    empty: BindGroup,
    props: Vec<Mesh>,
    instances: Buffer,
    batches: Vec<Batch>,
    batches_scratch: [Copies; PROPS + FLAGS],
    data_scratch: Vec<Instance>,
    pipes: [RenderPipeline; 3],
}
pub type Instance = [Vec4; 3];

/// Copies of one mesh, by the first shadow map that they fall into. The last ones fall
/// into none.
pub type Copies = [Vec<Instance>; MAPS.len() + 1];

/// Where the [`Copies`] of a mesh are in the buffer.
pub struct Batch {
    start: u32,
    ends: [u32; MAPS.len() + 1],
}
impl Batch {
    pub fn new(copies: &Copies, data: &mut Vec<Instance>) -> Self {
        Self {
            start: data.len() as u32,
            ends: copies.each_ref().map(|part| {
                data.extend_from_slice(part);
                data.len() as u32
            }),
        }
    }
    /// What a pass draws of it: all, or for shadow map `map` what can fall into that.
    pub fn part(&self, map: Option<usize>) -> Range<u32> {
        self.start..self.ends[map.unwrap_or(MAPS.len())]
    }
}

/// The sides of a view, with what is seen on their positive side. A projection to
/// infinity with near at 1 has no far one.
pub fn planes(vp: Mat4) -> [Vec4; 5] {
    let [r0, r1, r2, r3] = [0, 1, 2, 3].map(|i| vp.row(i));
    [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - r2].map(|plane| {
        let n = plane.truncate().length().max(1e-6);
        plane / n
    })
}

impl Objects {
    pub fn new(g: &Gpu, scene: &BindGroupLayout, light: &Light) -> Self {
        let d = &g.device;
        let mats = crate::materials::Materials::new(g);
        let atlas = crate::impostors::atlas(g, &mats.foliage_cpu);
        let tree_sampler = d.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let brush_buf = buffer(
            d,
            size_of::<crate::branches::Uniform>(),
            BufferUsages::UNIFORM,
        );
        let tex_arr = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        };
        let filt_samp = BindingType::Sampler(SamplerBindingType::Filtering);
        let crowns = layout(
            d,
            &[
                tex_arr,
                filt_samp,
                tex_arr,
                tex_arr,
                tex_arr,
                tex_arr,
                filt_samp,
                filt_samp,
                uniform(),
            ],
        );
        let trees = bind(
            d,
            &crowns,
            &[
                BindingResource::TextureView(&atlas),
                BindingResource::Sampler(&tree_sampler),
                BindingResource::TextureView(&mats.pbr_albedo),
                BindingResource::TextureView(&mats.pbr_detail),
                BindingResource::TextureView(&mats.foliage_albedo),
                BindingResource::TextureView(&mats.foliage_detail),
                BindingResource::Sampler(&mats.repeat),
                BindingResource::Sampler(&mats.clamp),
                brush_buf.as_entire_binding(),
            ],
        );
        let dummy = layout(d, &[]);
        let empty = bind(d, &dummy, &[]);
        let prop = VertexBufferLayout {
            array_stride: size_of::<PropVertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![
                0 => Float32x3,
                1 => Float32x3,
                2 => Float32x4,
                6 => Float32x2,
                7 => Float32x4
            ],
        };
        let inst = VertexBufferLayout {
            array_stride: 48,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![3=>Float32x4,4=>Float32x4,5=>Float32x4],
        };
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("objects.wgsl")),
        );
        let pipes = std::array::from_fn(|i| {
            let forward = i == 2;
            let pl = stages(
                d,
                &[scene, if forward { &light.layout } else { &dummy }, &crowns],
            );
            pipeline_culled(
                d,
                &module,
                Some(&pl),
                "prop",
                Some((if forward { "painted" } else { "mask" }, HDR.into())),
                &[Some(prop.clone()), Some(inst.clone())],
                Some((CompareFunction::GreaterEqual, !forward)),
                if i == 0 { 1 } else { 4 },
                None,
            )
        });
        let gate_meshes = [
            models::expedition_gate(true, false),
            models::expedition_gate(true, true),
            models::expedition_gate(false, false),
            models::expedition_gate(false, true),
        ];
        let props = (0..PROPS)
            .map(|i| {
                let mesh = models::prop(i / 4, i % 4);
                Self::upload_prop(d, &mesh)
            })
            .chain(CLOTH.map(|cloth| Self::upload_prop(d, &models::flag(cloth))))
            .chain(gate_meshes.iter().map(|mesh| Self::upload_prop(d, mesh)))
            .collect();
        Self {
            fringe: Vec::new(),
            fringe_cell: None,
            flags: (0, Vec::new()),
            route: Vec::new(),
            rails: Default::default(),
            gates: Default::default(),
            scenery: crate::scenery::Scenery::new(d, scene, light),
            trees,
            brush_buf,
            branches: Branches::default(),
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
    /// Stands the flags in the snow of the hill about to be drawn.
    pub fn place_flags(&mut self, ride: &crate::ride::Ride) {
        if self.flags.0 == ride.ground() {
            return;
        }
        self.fringe_cell = None;
        self.branches.clear();
        let world = ride.hill.world();
        self.flags = (
            ride.ground(),
            world.map_or(Vec::new(), |w| w.markers().iter().map(flag).collect()),
        );
        for flag in &mut self.flags.1 {
            flag.foot.y = ride.hill.height(flag.foot.x, flag.foot.z);
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        direction: DVec3,
        sun: glam::Vec3,
        vp: Mat4,
        hill: &dyn Terrain,
        rider: DVec3,
        skier_hip: DVec3,
        skier_vel: DVec3,
        branch_hits: &[(DVec3, f32)],
        wind: DVec3,
        time: f64,
    ) {
        for &(foot, intensity) in branch_hits {
            self.branches.brush(foot, f64::from(intensity), time);
        }
        let planes = planes(vp);
        self.rails.update(&g.queue, eye, &planes);
        self.gates.update(&g.queue, eye);
        for part in self.batches_scratch.iter_mut().flatten() {
            part.clear();
        }
        let batches = &mut self.batches_scratch;
        let mut add = |o: &firn_sim::terrain::Obstacle, seen: f32| {
            if !o.is_whole() {
                return;
            }
            let tree = o.kind == ObstacleKind::Tree;
            let p = (o.position - eye).as_vec3();
            let scale = if tree { o.height } else { o.radius } as f32;
            let shape = o.variant as usize % 3 + if tree { 0 } else { 3 };
            let dist = p.length();
            if dist > 210. && p.dot(direction.as_vec3()) < -scale {
                return;
            }
            let c = p + glam::Vec3::Y * (scale * 0.5);
            let r = scale * if tree { 0.65 } else { 1.15 } + 0.5;
            // Keep obstacles within the far shadow cascade (+/-240 m) even if off-screen.
            if dist > 245. && planes.iter().any(|pl| pl.truncate().dot(c) + pl.w < -r) {
                return;
            }
            let near = if tree {
                let arm = (rider - eye).as_vec3();
                clear_of(p, arm, scale * models::RADII[shape] + 0.95, 0.68)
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
            } * seen;
            let map = first_map(sun, c, r);
            let mut low = 0.;
            for (k, edge) in [22., 49., 95., 1200.].into_iter().enumerate() {
                let high = fade * ((edge * 1.08 - dist) / (edge * 0.16)).clamp(0., 1.);
                if high > low {
                    let yaw = (o.variant % 8192) as f32 * 2.4;
                    let (a, layer) = if k == 3 && tree {
                        let to_cam = (-p).normalize_or(glam::Vec3::Y);
                        let (sy, cy) = yaw.sin_cos();
                        // Rotate camera direction into tree-local frame by -yaw (transpose of rot) for 8x8 octahedral lookup.
                        let local_dir = glam::Vec3::new(
                            cy * to_cam.x + sy * to_cam.z,
                            to_cam.y.max(0.0),
                            -sy * to_cam.x + cy * to_cam.z,
                        );
                        (yaw, crate::impostors::oct_layer(shape, local_dir))
                    } else {
                        (yaw, -1.)
                    };
                    batches[shape * 4 + k][map].push([
                        p.extend(scale),
                        Vec4::new(a.cos(), a.sin(), low, high),
                        Vec4::new(
                            layer,
                            f32::from(tree),
                            f32::from(tree && o.variant.is_multiple_of(13)),
                            if tree { yaw } else { 0. },
                        ),
                    ]);
                }
                low = high;
            }
        };
        hill.forest(eye.x, eye.z, 850., &mut |o| add(o, 1.));
        let cell = (glam::DVec2::new(eye.x, eye.z) / 64.).floor().as_ivec2();
        if self.fringe_cell != Some(cell) {
            self.fringe_cell = Some(cell);
            self.fringe.clear();
            crate::range::fringe(cell, hill, &mut |o| self.fringe.push(*o));
        }
        self.fringe.iter().for_each(|o| add(o, 1.));
        self.scenery.saplings(eye, &mut |t, seen| {
            let sapling = firn_sim::terrain::Obstacle {
                kind: ObstacleKind::Tree,
                position: t.position - DVec3::Y * 0.06 * t.size,
                radius: 0.,
                height: t.size,
                variant: t.variant,
            };
            add(&sapling, seen);
        });
        self.branches.step(skier_hip, skier_vel, time);
        let bent = self.branches.uniform(eye);
        g.queue
            .write_buffer(&self.brush_buf, 0, bytemuck::bytes_of(&bent));
        self.scenery.update(g, eye, &planes, sun, rider, wind, time);
        let route = self.route.iter().enumerate().flat_map(|(idx, &[a, b])| {
            // `a` is gate.x - hw (skier's right facing +Z, pointing +X inward);
            // `b` is gate.x + hw (skier's left facing +Z, pointing -X inward).
            let (right_kind, left_kind) = if idx == 0 {
                (FlagKind::GateNextRight, FlagKind::GateNextLeft)
            } else {
                (FlagKind::GateLaterRight, FlagKind::GateLaterLeft)
            };
            [
                Flag {
                    foot: a,
                    out: glam::Vec2::X,
                    kind: right_kind,
                },
                Flag {
                    foot: b,
                    out: glam::Vec2::NEG_X,
                    kind: left_kind,
                },
            ]
        });
        for flag in self.flags.1.iter().copied().chain(route) {
            let p = (flag.foot - eye).as_vec3();
            let fade = ((500. - p.length()) / 80.).clamp(0., 1.);
            if fade > 0. {
                let phase = (flag.foot.x * 0.73 + flag.foot.z * 1.19) as f32;
                let (tall, sway, sink) = match flag.kind {
                    FlagKind::Kicker | FlagKind::Cliff => (2.3, 0.35, -0.35),
                    FlagKind::GateNextLeft | FlagKind::GateNextRight => (5.8, 0.62, -0.50),
                    FlagKind::GateLaterLeft | FlagKind::GateLaterRight => (3.3, 0.62, -0.40),
                };
                self.batches_scratch[PROPS + flag.kind as usize][0].push([
                    p.extend(1.),
                    Vec4::new(flag.out.x, flag.out.y, 0., fade),
                    Vec4::new(springy(tall), sway, sink, phase),
                ]);
            }
        }
        self.data_scratch.clear();
        self.batches.clear();
        for copies in &self.batches_scratch {
            self.batches
                .push(Batch::new(copies, &mut self.data_scratch));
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
    /// `map` is the shadow map that is drawn in stage 0.
    pub fn draw(
        &self,
        p: &mut RenderPass,
        stage: usize,
        map: Option<usize>,
        frame: &BindGroup,
        light: &Light,
    ) {
        p.set_pipeline(&self.pipes[stage]);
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
        p.set_bind_group(2, &self.trees, &[]);
        p.set_vertex_buffer(1, self.instances.slice(..));
        for (mesh, batch) in self.props.iter().zip(&self.batches) {
            let part = batch.part(map);
            if !part.is_empty() {
                mesh.draw(p, part);
            }
        }
        self.rails.draw(p);
        self.gates.draw(p);
        self.scenery.draw(p, stage, map);
    }
}

/// How much is seen of a plant at `p`: nothing if it stands within `room` of the
/// line from the camera to the rider, `arm`, and all of it `soft` metres farther
/// off. What stands beside or in front of the rider hides nobody, and they have to
/// see it coming.
pub fn clear_of(p: glam::Vec3, arm: glam::Vec3, room: f32, soft: f32) -> f32 {
    let (p, arm) = (p.xz(), arm.xz());
    let along = p.dot(arm) / arm.length_squared().max(0.01);
    let gap = p.distance(arm * along.clamp(0., 1.));
    let ahead = ((along - 0.8) / 0.15).clamp(0., 1.);
    ((gap - room) / soft).clamp(ahead, 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_tree_between_the_camera_and_the_rider_fades() {
        let arm = glam::Vec3::new(0., -1.5, 5.);
        let seen = |x: f32, z: f32| clear_of(glam::Vec3::new(x, -3., z), arm, 2., 0.7);
        assert_eq!(seen(0.3, 2.5), 0.);
        assert_eq!(seen(4., 2.5), 1.);
        // Straight ahead and close beside the rider.
        for (x, z) in [(0., 6.), (0.5, 5.4), (1.5, 5.), (0., 15.)] {
            assert_eq!(seen(x, z), 1., "{x} {z}");
        }
    }

    #[test]
    fn a_pair_of_flags_stands_clear_of_every_lip() {
        let m = &firn_world::mountains()[0];
        let flags: Vec<_> = m.markers().map(|m| flag(&m)).collect();
        assert_eq!(flags.len(), 2 * m.jumps().len());
        for (jump, pair) in m.jumps().iter().zip(flags.as_chunks::<2>().0) {
            let [a, b] = pair.map(|f| f.foot);
            let gap = (a - b).length();
            assert!((gap - 2.1 * jump.width).abs() < 1e-6);
            // The cloth points away from the skier's path.
            let across = (b - a).normalize();
            assert!(
                pair[1]
                    .out
                    .dot(glam::Vec2::new(across.x as f32, across.z as f32))
                    > 0.99
            );
        }
    }
}
