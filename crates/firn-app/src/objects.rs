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
/// One of the pair that marks a lip. Nothing for a skier to hit.
#[derive(Clone, Copy, Debug)]
struct Flag {
    foot: DVec3,
    /// Level direction the cloth points in.
    out: glam::Vec2,
    cliff: bool,
}

/// Shapes and detail levels of trees and rocks. The flags come after them.
const PROPS: usize = 24;
/// Linear RGB of the flags at a kicker and at a drop.
const CLOTH: [[f32; 3]; 2] = [[1., 0.13, 0.005], [0.8, 0.005, 0.24]];

fn flag(m: &Marker) -> Flag {
    Flag {
        foot: DVec3::new(m.x, 0., m.z),
        out: glam::DVec2::from(m.out).as_vec2(),
        cliff: m.cliff,
    }
}

/// Up to 32 recently brushed trees/bushes that spring back and shed snow.
const MAX_BRUSHED: usize = 32;

#[derive(Clone, Copy, Debug)]
struct BrushedTree {
    world: DVec3,
    push_xz: glam::Vec2,
    hit_time: f64,
    amp: f32,
    radius: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BrushUniform {
    /// Skier hip in eye-relative coords + push capsule radius.
    hip: Vec4,
    /// Skier head in eye-relative coords + skier speed.
    head: Vec4,
    /// Skier velocity in world coords + current time.
    vel: Vec4,
    /// Pairs `[ (rel_x, rel_y, rel_z, radius), (push_x, push_z, osc_disp, snow_shed) ]`.
    slots: [Vec4; MAX_BRUSHED * 2],
}

pub struct Objects {
    fringe: Vec<firn_sim::terrain::Obstacle>,
    fringe_cell: Option<glam::IVec2>,
    /// The flags and the number of the hill they stand on.
    flags: (u64, Vec<Flag>),
    pub rails: crate::rails::Rails,
    pub gates: crate::gates::Gates,
    pub scenery: crate::scenery::Scenery,
    trees: BindGroup,
    brush_buf: Buffer,
    brushed: Vec<BrushedTree>,
    empty: BindGroup,
    props: Vec<Mesh>,
    instances: Buffer,
    batches: Vec<Range<u32>>,
    batches_scratch: [Vec<[Vec4; 3]>; PROPS + CLOTH.len()],
    data_scratch: Vec<[Vec4; 3]>,
    pipes: [RenderPipeline; 3],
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
        let brush_buf = buffer(d, size_of::<BrushUniform>(), BufferUsages::UNIFORM);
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
        let props = (0..PROPS)
            .map(|i| {
                let mesh = models::prop(i / 4, i % 4);
                Self::upload_prop(d, &mesh)
            })
            .chain(CLOTH.map(|cloth| Self::upload_prop(d, &models::flag(cloth))))
            .collect();
        Self {
            fringe: Vec::new(),
            fringe_cell: None,
            flags: (0, Vec::new()),
            rails: Default::default(),
            gates: Default::default(),
            scenery: crate::scenery::Scenery::new(d, scene, light),
            trees,
            brush_buf,
            brushed: Vec::with_capacity(MAX_BRUSHED),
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
        let world = ride.hill.world();
        self.flags = (
            ride.ground(),
            world.map_or(Vec::new(), |w| w.markers().iter().map(flag).collect()),
        );
        for flag in &mut self.flags.1 {
            flag.foot.y = ride.hill.height(flag.foot.x, flag.foot.z);
        }
    }
    /// Records a brushed tree or sapling so its branches spring back and shed snow.
    fn record_brush(
        &mut self,
        world: DVec3,
        push_xz: glam::Vec2,
        amp: f32,
        radius: f32,
        time: f64,
    ) {
        let push_xz = push_xz.normalize_or(glam::Vec2::X);
        if let Some(slot) = self
            .brushed
            .iter_mut()
            .find(|b| (b.world.x - world.x).hypot(b.world.z - world.z) < 0.75)
        {
            slot.push_xz = (slot.push_xz * 0.4 + push_xz * 0.6).normalize_or(push_xz);
            slot.hit_time = time;
            slot.amp = slot.amp.max(amp);
            return;
        }
        if self.brushed.len() >= MAX_BRUSHED {
            self.brushed.remove(0);
        }
        self.brushed.push(BrushedTree {
            world,
            push_xz,
            hit_time: time,
            amp,
            radius,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        direction: DVec3,
        vp: Mat4,
        hill: &dyn Terrain,
        extras: &[firn_sim::terrain::Obstacle],
        rider: DVec3,
        skier_hip: DVec3,
        skier_head: DVec3,
        skier_vel: DVec3,
        branch_hits: &[(DVec3, f32)],
        wind: DVec3,
        time: f64,
    ) {
        // Expire old brushed trees after 14 s (or if time jumped backwards on replay/restart).
        self.brushed
            .retain(|b| time >= b.hit_time && time - b.hit_time < 14.0);
        let vel_xz = glam::Vec2::new(skier_vel.x as f32, skier_vel.z as f32);
        let skier_speed = skier_vel.length() as f32;
        for &(pos, intensity) in branch_hits {
            let away = glam::Vec2::new((pos.x - skier_hip.x) as f32, (pos.z - skier_hip.z) as f32);
            let push = (away.normalize_or(glam::Vec2::X) * 0.65
                + vel_xz.normalize_or(glam::Vec2::ZERO) * 0.35)
                .normalize_or(glam::Vec2::X);
            self.record_brush(pos, push, intensity.clamp(0.2, 1.0), 4.0, time);
        }
        // Extract 5 valid planes (L, R, B, T, near) from the reverse-Z infinite perspective VP.
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let planes = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - r2].map(|pl| {
            let n = pl.truncate().length().max(1e-6);
            pl / n
        });
        self.rails.update(&g.queue, eye, &planes);
        self.gates.update(&g.queue, eye);
        for b in &mut self.batches_scratch {
            b.clear();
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
            // Keep obstacles within the far shadow cascade (+/-240 m) even if off-screen.
            if dist > 245. {
                let c = p + glam::Vec3::Y * (scale * 0.5);
                let r = scale * if tree { 0.65 } else { 1.15 } + 0.5;
                if planes.iter().any(|pl| pl.truncate().dot(c) + pl.w < -r) {
                    return;
                }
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
                    batches[shape * 4 + k].push([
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
        extras.iter().for_each(|o| add(o, 1.));
        let mut sapling_hits: Vec<(DVec3, glam::Vec2, f32)> = Vec::new();
        self.scenery.saplings(eye, &mut |t, seen| {
            let sapling = firn_sim::terrain::Obstacle {
                kind: ObstacleKind::Tree,
                position: t.position - DVec3::Y * 0.06 * t.size,
                radius: 0.,
                height: t.size,
                variant: t.variant,
            };
            if skier_speed > 0.8 {
                let dx = (t.position.x - skier_hip.x) as f32;
                let dz = (t.position.z - skier_hip.z) as f32;
                let reach = (t.size as f32 * 0.35 + 0.65).clamp(0.7, 2.5);
                if dx * dx + dz * dz < reach * reach {
                    sapling_hits.push((
                        t.position,
                        glam::Vec2::new(dx, dz).normalize_or(glam::Vec2::X),
                        (skier_speed / 12.0).clamp(0.25, 1.0),
                    ));
                }
            }
            add(&sapling, seen);
        });
        for (pos, push, amp) in sapling_hits {
            self.record_brush(pos, push, amp, 2.5, time);
        }
        // Pack skier capsule and spring-damped brushed trees into GPU uniform.
        let mut brush_u = BrushUniform {
            hip: (skier_hip - eye).as_vec3().extend(0.78),
            head: (skier_head - eye).as_vec3().extend(skier_speed),
            vel: skier_vel.as_vec3().extend(time as f32),
            slots: [Vec4::ZERO; MAX_BRUSHED * 2],
        };
        for (i, b) in self.brushed.iter().take(MAX_BRUSHED).enumerate() {
            let dt = (time - b.hit_time).max(0.0) as f32;
            let osc = b.amp * (-3.2 * dt).exp() * (11.5 * dt).cos();
            let shed =
                ((dt / 0.16).clamp(0.0, 1.0) * (1.0 - ((dt - 8.0) / 6.0).clamp(0.0, 1.0))) * b.amp;
            brush_u.slots[i * 2] = (b.world - eye).as_vec3().extend(b.radius);
            brush_u.slots[i * 2 + 1] = Vec4::new(b.push_xz.x, b.push_xz.y, osc, shed);
        }
        g.queue
            .write_buffer(&self.brush_buf, 0, bytemuck::bytes_of(&brush_u));
        self.scenery.update(g, eye, &planes, rider, wind, time);
        for flag in &self.flags.1 {
            let p = (flag.foot - eye).as_vec3();
            let fade = ((500. - p.length()) / 80.).clamp(0., 1.);
            if fade > 0. {
                let phase = (flag.foot.x * 0.73 + flag.foot.z * 1.19) as f32;
                self.batches_scratch[PROPS + usize::from(flag.cliff)].push([
                    p.extend(1.),
                    Vec4::new(flag.out.x, flag.out.y, 0., fade),
                    Vec4::new(-1., 0.35, -0.35, phase),
                ]);
            }
        }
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
        for (mesh, r) in self.props.iter().zip(&self.batches) {
            if !r.is_empty() {
                mesh.draw(p, r.clone());
            }
        }
        self.rails.draw(p);
        self.gates.draw(p);
        self.scenery.draw(p, stage);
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
