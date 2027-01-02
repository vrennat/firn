use crate::branches::Branches;
use crate::{light::*, mesh::*, models, post::HDR, render::*};
use firn_sim::{
    air::Air,
    terrain::{ObstacleKind, Terrain},
};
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
        let (v, idx) = crate::mesh::weld(v, idx);
        let upload = |data, usage| {
            d.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: data,
                usage,
            })
        };
        Self {
            vertices: upload(bytemuck::cast_slice(&v), BufferUsages::VERTEX),
            indices: upload(bytemuck::cast_slice(&idx), BufferUsages::INDEX),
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
    BigAir,
    Cliff,
    Gate,
    LaterGate,
}

/// Shapes and detail levels of trees and rocks. Flag poles come after them (cloth
/// pennants are simulated and drawn by `flags::WorldFlags`).
const PROPS: usize = 24;
/// Bamboo lip pole and timber Expedition gate pole.
fn flag_poles() -> [PropMesh; 2] {
    [models::flag_pole(), models::gate_pole()]
}

fn flag(m: &Marker) -> Flag {
    Flag {
        foot: DVec3::new(m.x, 0., m.z),
        out: glam::DVec2::from(m.out).as_vec2(),
        kind: if m.cliff {
            FlagKind::Cliff
        } else if m.tall {
            FlagKind::BigAir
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
    /// The feet of the gates of an Expedition leg, and how many are behind the skier.
    pub(crate) route: (Vec<[DVec3; 2]>, usize),
    pub rails: crate::rails::Rails,
    pub gates: crate::gates::Gates,
    pub finishes: crate::finishes::Finishes,
    world_flags: crate::flags::WorldFlags,
    pub scenery: crate::scenery::Scenery,
    trees: BindGroup,
    brush_buf: Buffer,
    branches: Branches,
    empty: BindGroup,
    props: Vec<Mesh>,
    instances: Buffer,
    batches: Vec<Batch>,
    batches_scratch: [Copies; PROPS + 2],
    data_scratch: Vec<Instance>,
    pipes: [[RenderPipeline; 3]; 2],
    /// For scenery so far off that it is drawn only once.
    once: RenderPipeline,
}
pub type Instance = [Vec4; 3];

/// Copies of one mesh. In the second half is what the camera sees, by the first shadow map
/// that it falls into, and last what falls into none. In the first half is what only casts
/// a shadow into the picture, the other way round. So what the camera sees lies in one
/// piece, and what falls into a map as well.
#[derive(Default)]
pub struct Copies([Vec<Instance>; 2 * MAPS.len() + 1]);
impl Copies {
    /// Where to put one. `map` is what [`first_map`] says, and what is not `seen` has to
    /// fall into one of them.
    pub fn of(&mut self, seen: bool, map: usize) -> &mut Vec<Instance> {
        let part = if seen {
            MAPS.len() + map
        } else {
            MAPS.len() - 1 - map
        };
        &mut self.0[part]
    }
    pub fn clear(&mut self) {
        self.0.iter_mut().for_each(Vec::clear);
    }
}

/// Where the [`Copies`] of a mesh are in the buffer.
pub struct Batch([u32; 2 * MAPS.len() + 2]);
impl Batch {
    pub fn new(copies: &Copies, data: &mut Vec<Instance>) -> Self {
        let mut starts = [data.len() as u32; _];
        for (part, start) in copies.0.iter().zip(&mut starts[1..]) {
            data.extend_from_slice(part);
            *start = data.len() as u32;
        }
        Self(starts)
    }
    /// What a pass draws of it: what the camera sees, or what falls into shadow map `map`.
    pub fn part(&self, map: Option<usize>) -> Range<u32> {
        let [from, to] = match map {
            Some(map) => [MAPS.len() - 1 - map, MAPS.len() + map + 1],
            None => [MAPS.len(), 2 * MAPS.len() + 1],
        };
        self.0[from]..self.0[to]
    }
    pub fn is_empty(&self) -> bool {
        self.0[0] == self.0[2 * MAPS.len() + 1]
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
        let atlas = crate::impostors::atlas(g, &mats.foliage, &mats.drift);
        let tree_sampler = d.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let brush_buf = buffer(
            d,
            size_of::<crate::branches::Uniform>(),
            BufferUsages::UNIFORM,
        );
        // The two cabin parties share their actual wardrobe with the slope.
        // Match their coats, headwear, build and seated height.
        use crate::character::look::{Part, presets};
        let riders = crate::net::local::CABIN_PARTIES.map(|party| {
            party.map(|index| {
                let look = presets()[index].look;
                let dye = |part| glam::Vec3::from(look.part(part).dyes[0].linear());
                let lift = (look.body.step(0) - 7.5) * 0.009;
                [
                    dye(Part::Jacket).extend(lift),
                    dye(Part::Headwear).extend((look.body.step(1) - 7.5) * 0.004),
                ]
            })
        });
        let seats = d.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Cabin passengers"),
            contents: bytemuck::cast_slice(&riders),
            usage: BufferUsages::UNIFORM,
        });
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
                uniform(),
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
                brush_buf.as_entire_binding(),
                seats.as_entire_binding(),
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
        let pipe = |stage: usize, vs: &str, fs: &str, depth| {
            let forward = stage == 2;
            let pl = stages(
                d,
                &[scene, if forward { &light.layout } else { &dummy }, &crowns],
            );
            pipeline_culled(
                d,
                &module,
                Some(&pl),
                vs,
                Some((fs, HDR.into())),
                &[Some(prop.clone()), Some(inst.clone())],
                Some(depth),
                if stage == 0 { 1 } else { 4 },
                None,
            )
        };
        let first = (CompareFunction::GreaterEqual, true);
        // Those of the meshes and those of the far trees: into the shadow maps, into the
        // depth and into the picture.
        let pipes = [
            ["propCut", "mask", "prop", "painted"],
            ["far", "maskFar", "far", "paintedFar"],
        ]
        .map(|[cut, mask, whole, painted]| {
            std::array::from_fn(|i| {
                if i < 2 {
                    pipe(i, cut, mask, first)
                } else {
                    // The depth is there already, and lets through only what is seen in the end.
                    pipe(i, whole, painted, (CompareFunction::Equal, false))
                }
            })
        });
        let once = pipe(2, "propOnce", "paintedOnce", first);
        let props = (0..PROPS)
            .map(|i| {
                let mesh = models::prop(i / 4, i % 4);
                Self::upload_prop(d, &mesh)
            })
            .chain(flag_poles().map(|mesh| Self::upload_prop(d, &mesh)))
            .collect();
        Self {
            fringe: Vec::new(),
            fringe_cell: None,
            flags: (0, Vec::new()),
            route: Default::default(),
            rails: Default::default(),
            gates: Default::default(),
            finishes: Default::default(),
            world_flags: crate::flags::WorldFlags::new(d),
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
            once,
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
            world.map_or(Vec::new(), |w| {
                w.mountain().markers().map(|m| flag(&m)).collect()
            }),
        );
        for flag in &mut self.flags.1 {
            flag.foot.y = ride.hill.height(flag.foot.x, flag.foot.z);
        }
        let ground = self.flags.0;
        self.world_flags.set_markers(
            ground,
            self.flags.1.iter().enumerate().map(|(idx, f)| {
                let kind = match f.kind {
                    FlagKind::BigAir => crate::flags::WorldFlagKind::BigAir,
                    FlagKind::Kicker => crate::flags::WorldFlagKind::Kicker,
                    FlagKind::Cliff => crate::flags::WorldFlagKind::Cliff,
                    FlagKind::Gate => crate::flags::WorldFlagKind::Gate,
                    FlagKind::LaterGate => crate::flags::WorldFlagKind::LaterGate,
                };
                crate::flags::WorldFlagDesc {
                    foot: f.foot,
                    out: f.out,
                    kind,
                    seed: idx as u32 * 53 + 11,
                }
            }),
        );
    }
    /// Upright piste markers stand directly under their hits. Leaning
    /// plants can be touched far from their foot.
    pub fn brush(&mut self, s: &firn_sim::snapshot::Snapshot, world: Option<&firn_world::World>) {
        use firn_sim::snapshot::SimEvent::*;
        for event in &s.events {
            let (at, amp) = match *event {
                BranchBrush {
                    position,
                    intensity,
                    ..
                } => (position, intensity),
                ObstacleHit {
                    position,
                    speed,
                    rock: false,
                } => {
                    let mut pole = None;
                    if let Some(w) = world {
                        w.things(position.x, position.z, 0.001, &mut |t| {
                            if t.model == firn_world::scenery::Model::Pole {
                                pole = Some(t.position);
                            }
                        });
                    }
                    if let Some(foot) = pole {
                        self.branches.slap(foot, speed / 4., s);
                        continue;
                    }
                    (position, speed / 4.)
                }
                _ => continue,
            };
            let foot = world.and_then(|w| w.foot(at)).unwrap_or(at);
            self.branches.brush(foot, amp, s.time);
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
        under: crate::branches::ShoulderContacts,
        skier_vel: DVec3,
        canopy: &crate::branches::Canopy,
        air: &Air,
        time: f64,
    ) {
        let planes = planes(vp);
        self.rails.update(&g.queue, eye, &planes);
        self.gates.update(&g.queue, eye);
        self.finishes.update(g, eye, &planes, air, time);
        self.batches_scratch.iter_mut().for_each(Copies::clear);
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
            let (middle, r) = if tree {
                (scale * 0.5, scale * 0.65 + 0.5)
            } else {
                models::rock_bounds(shape - 3, scale)
            };
            let c = p + glam::Vec3::Y * middle;
            let hidden = planes.iter().any(|pl| pl.truncate().dot(c) + pl.w < -r);
            // Beside the picture it can still throw a shadow into it.
            let map = first_map(sun, c, r);
            if hidden && (dist > 320. || map == MAPS.len()) {
                return;
            }
            let near = if tree {
                let arm = (rider - eye).as_vec3();
                clear_of(p, arm, scale * models::RADII[shape] + 0.95, 0.68)
            } else {
                1.
            };
            let fade = if tree {
                near * ((850. - dist) / 100.).clamp(0., 1.)
            } else {
                rock_seen(dist, scale)
            } * seen;
            let spans = versions(tree, dist, scale, fade);
            for (k, (low, high)) in spans.into_iter().enumerate() {
                if high > low {
                    let yaw = (o.variant % 8192) as f32 * 2.4;
                    let far = is_far_tree(shape * 4 + k);
                    let [lower, upper] = canopy.crown(o, time, far);
                    batches[shape * 4 + k].of(!hidden, map).push([
                        p.extend(scale),
                        Vec4::new(yaw.cos(), yaw.sin(), low, high),
                        Vec4::new(
                            if far { shape as f32 } else { -1. },
                            f32::from(tree),
                            lower,
                            upper,
                        ),
                    ]);
                }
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
        self.scenery.saplings(eye, rider, &mut |t, seen| {
            let sapling = firn_sim::terrain::Obstacle {
                kind: ObstacleKind::Tree,
                position: t.position - DVec3::Y * 0.06 * t.size,
                radius: 0.,
                height: t.size,
                variant: t.variant,
            };
            add(&sapling, seen);
        });
        self.branches.step(rider, skier_vel, under, time);
        let bent = self.branches.uniform(eye);
        g.queue
            .write_buffer(&self.brush_buf, 0, bytemuck::bytes_of(&bent));
        self.scenery
            .update(g, eye, &planes, sun, rider, &self.branches, air, time);
        let (gates, passed) = &self.route;
        self.world_flags.sync_route(gates, *passed);
        self.world_flags
            .update(g, eye, &planes, &self.branches, air, time);
        let route = gates.iter().enumerate().flat_map(|(i, &[a, b])| {
            // The gate just passed keeps its look while the camera goes by.
            let kind = if i <= *passed {
                FlagKind::Gate
            } else {
                FlagKind::LaterGate
            };
            [(a, glam::Vec2::X), (b, glam::Vec2::NEG_X)].map(|(foot, out)| Flag { foot, out, kind })
        });
        for flag in self.flags.1.iter().copied().chain(route) {
            let p = (flag.foot - eye).as_vec3();
            let far = crate::flags::marker_range(matches!(flag.kind, FlagKind::BigAir));
            let fade = ((far - p.length()) / 80.).clamp(0., 1.);
            if fade > 0. {
                let (mesh_idx, scale, flex_x) = match flag.kind {
                    FlagKind::BigAir => (PROPS, 3. / 2.3, springy(2.3)),
                    FlagKind::Kicker | FlagKind::Cliff => (PROPS, 1., springy(2.3)),
                    FlagKind::Gate | FlagKind::LaterGate => (PROPS + 1, 3., -1.),
                };
                self.batches_scratch[mesh_idx].of(true, 0).push([
                    p.extend(scale),
                    Vec4::new(flag.out.x, flag.out.y, 0., fade),
                    Vec4::new(flex_x, 0., -0.35, 0.),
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
        for far in [true, false] {
            p.set_pipeline(&self.pipes[usize::from(far)][stage]);
            for (k, (mesh, batch)) in self.props.iter().zip(&self.batches).enumerate() {
                let part = batch.part(map);
                if is_far_tree(k) == far && !part.is_empty() {
                    mesh.draw(p, part);
                }
            }
        }
        self.rails.draw(p);
        self.gates.draw(p);
        self.finishes.draw(p);
        self.world_flags.draw(p);
        self.scenery.draw(p, stage, map);
        if stage == 2 {
            p.set_pipeline(&self.once);
            self.scenery.draw(p, 3, map);
        }
    }
}

/// Which of the props are pictures of trees: the last version of the first three shapes.
fn is_far_tree(prop: usize) -> bool {
    prop < 12 && prop % 4 == 3
}

/// Between which distances a version of a tree 14 m high gives way to the next, m. Twice
/// as high is twice as far, so that all of them are as large on the picture when they
/// change. The last version is a picture of the tree.
const TREES: [[f32; 2]; 3] = [[17., 23.], [41., 51.], [76., 96.]];
/// The same for a rock of radius 1 m.
const ROCKS: [[f32; 2]; 3] = [[20., 24.], [45., 53.], [87., 103.]];

/// How much is seen of a rock of `radius`, m. A small one goes before the mesh of the snow
/// is coarser than it is wide and no longer meets its foot. A large one sits well on the
/// coarse snow too and would be seen to appear: it reaches twice as far and comes slowly.
fn rock_seen(dist: f32, radius: f32) -> f32 {
    let large = ((radius - 1.4) / 0.3).clamp(0., 1.);
    let far = radius.mul_add(90., 84.).min(245.) + 245. * large;
    ((far - dist) / (52. + 100. * large)).clamp(0., 1.)
}

/// From where to where each of the four versions covers what is drawn of a tree or a rock
/// `size` large that is seen by `fade`. Two that change over share it between them.
fn versions(tree: bool, dist: f32, size: f32, fade: f32) -> [(f32, f32); 4] {
    let (bands, dist) = if tree {
        // The highest are few and would take a lot of triangles.
        (TREES, dist * 14. / size.clamp(4., 16.))
    } else {
        // A large rock can fill the skier's line well before a small one.
        // Keep the original bands for small stones and cap the work at the
        // largest boulder radius. The fade into the ground is independent.
        (ROCKS, dist / size.clamp(1., 2.5))
    };
    let mut low = 0.;
    std::array::from_fn(|i| {
        let share = |&[near, far]: &[f32; 2]| ((far - dist) / (far - near)).clamp(0., 1.);
        let high = fade * bands.get(i).map_or(1., share);
        let span = (low, high);
        low = high;
        span
    })
}

/// How much is seen of a plant at `p`: nothing if it stands within `room` of the
/// line from the camera to the rider, `arm`, and all of it `soft` metres farther
/// off. What stands beside or in front of the rider hides nobody, and they have to
/// see it coming.
pub fn clear_of(p: glam::Vec3, arm: glam::Vec3, room: f32, soft: f32) -> f32 {
    let (p, arm) = (p.xz(), arm.xz());
    let along = p.dot(arm) / arm.length_squared().max(0.01);
    let gap = p.distance(arm * along.clamp(0., 1.));
    // The chase arm pulls in near a trunk. The last 15% of a short
    // arm can pass in one frame. Use the room behind the skier, up to
    // 1.5 metres, and finish before the low branches fill the view.
    let length = arm.length().max(0.1);
    let behind = (1. - along) * length;
    let ahead = (1. - behind / (0.8 * length).min(1.5)).clamp(0., 1.);
    ((gap - room) / soft).clamp(ahead, 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_large_rocks_reach_far_and_they_come_slowly() {
        assert_eq!(rock_seen(210., 1.4), 0.);
        for radius in [1.7, 2.5] {
            assert_eq!(rock_seen(300., radius), 1.);
            assert!(rock_seen(400., radius) > 0.);
            assert_eq!(rock_seen(491., radius), 0.);
        }
        for dist in [150., 250., 350., 450.] {
            for i in 0..18 {
                let radius = 0.75 + 0.1 * i as f32;
                assert!(rock_seen(dist, radius) <= rock_seen(dist, radius + 0.1));
            }
        }
    }

    #[test]
    fn rock_detail_tracks_angular_size_without_changing_coverage() {
        for d in [22., 49., 95.] {
            let one = versions(false, d, 1., 0.75);
            assert_eq!(versions(false, d, 0.75, 0.75), one);
            assert_eq!(versions(false, d * 2., 2., 0.75), one);
            assert_eq!(versions(false, d * 2.5, 3., 0.75), one);
            assert_eq!(one.iter().filter(|(lo, hi)| hi > lo).count(), 2);
            assert_eq!(one[3].1, 0.75);
        }
    }

    #[test]
    fn a_shortening_chase_arm_fades_a_pine_over_several_frames() {
        // Six successive horizontal offsets from the camera in Chase.
        let mut last = 1.;
        for (x, z, dx, dz) in [
            (-0.01, 2.18, 0.66, 1.64),
            (-0.12, 1.72, 0.59, 1.45),
            (-0.22, 1.31, 0.55, 1.32),
            (-0.31, 0.93, 0.51, 1.21),
            (-0.39, 0.58, 0.49, 1.13),
            (-0.47, 0.24, 0.47, 1.07),
        ] {
            let p = glam::Vec3::new(x, 0., z);
            let arm = glam::Vec3::new(dx, 0., dz);
            let seen = clear_of(p, arm, 2., 0.68);
            assert!(seen <= last && last - seen < 0.35);
            last = seen;
        }
        assert_eq!(last, 0.);
    }

    #[test]
    fn low_needles_clear_the_view_before_the_camera_passes_the_trunk() {
        let arm = glam::Vec3::new(0., -1.2, 2.8);
        let seen = |z| clear_of(glam::Vec3::new(1.4, -3.5, z), arm, 3., 0.68);
        assert_eq!(seen(2.8), 1.);
        assert!((seen(2.05) - 0.5).abs() < 0.001);
        assert_eq!(seen(1.25), 0.);
    }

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
        let m = firn_world::home();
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
