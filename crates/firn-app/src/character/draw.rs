//! Draws skiers: any number of them, each with a rig, a look, skis and a fade
//! of its own. The list may change every frame.

use super::Skeleton;
use super::look::{Body, Look, PARTS};
use super::people::{self, Dress};
use super::wear::{self, Detail, Table};
use crate::light::{Light, layout, stages, uniform};
use crate::mesh::{MAX_BONES, SkinMesh, SkinPose, SkinVertex};
use crate::post::HDR;
use crate::render::{Gpu, bind, buffer, pipeline_culled, shader};
use firn_sim::ski::{SkiPreset, SkiShape};
use glam::{DVec3, Mat4, Quat, Vec4};
use wgpu::{util::DeviceExt, *};

/// One skier in the picture.
#[derive(Clone, Debug)]
pub struct Shown {
    pub pose: SkinPose,
    pub look: Look,
    pub skis: SkiPreset,
    /// From 0, not there, to 1, solid.
    pub fade: f32,
    /// Stands on a block of snow, held by the bone after the last.
    pub on_plinth: bool,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Skier {
    /// Place of the rig before the camera, and snow on the clothes.
    origin: Vec4,
    /// Opacity, airspeed, snow from a fall, wearer of the camera.
    state: Vec4,
    /// Visibility of the body and of the two skis during retrieval.
    visibility: Vec4,
    /// Unit dual quaternions `[real, dual]` for each bone (`x, y, z, w`).
    bones: [[Vec4; 2]; MAX_BONES],
    table: Table,
}

pub fn dual_quat(m: Mat4) -> [Vec4; 2] {
    let mut q = Quat::from_mat4(&m).normalize();
    if q.w < 0. {
        q = -q;
    }
    let t = m.w_axis.truncate();
    let dual = Quat::from_xyzw(t.x, t.y, t.z, 0.) * q * 0.5;
    [Vec4::from(q), Vec4::from(dual)]
}

struct Mesh {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}

impl Mesh {
    fn new(d: &Device, mesh: &SkinMesh) -> Self {
        let upload = |contents, usage| {
            d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("skier"),
                contents,
                usage,
            })
        };
        Self {
            vertices: upload(bytemuck::cast_slice(&mesh.vertices), BufferUsages::VERTEX),
            indices: upload(bytemuck::cast_slice(&mesh.indices), BufferUsages::INDEX),
            count: mesh.indices.len() as u32,
        }
    }
}

/// What a mesh depends on. Colours and patterns are not in it.
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    body: Body,
    styles: [u8; PARTS],
    skis: SkiPreset,
    on_plinth: bool,
    people: Option<Dress>,
}

impl Shape {
    fn of(skier: &Shown, people: Option<Dress>) -> Self {
        Self {
            body: skier.look.body,
            styles: skier.look.parts.map(|p| p.style),
            skis: skier.skis,
            on_plinth: skier.on_plinth,
            people,
        }
    }
}

/// Clothes and buffers of one place in the list, kept from frame to frame.
struct Place {
    /// What the meshes and the table were made for.
    made: Option<(Shape, Look)>,
    table: Table,
    meshes: [Option<Mesh>; Detail::ALL.len()],
    data: Buffer,
    group: BindGroup,
    detail: Detail,
    /// In the camera's view, and near enough for a shadow on the snow.
    seen: bool,
    casts: bool,
    last_motion: Option<(DVec3, f64)>,
    airspeed: f32,
}

pub struct Skiers {
    layout: BindGroupLayout,
    empty: BindGroup,
    pipes: [RenderPipeline; 3],
    places: Vec<Place>,
    /// How many of the places are in use this frame.
    count: usize,
    /// Draws the skiers of [`people`] in place of those of [`wear`]. `PEOPLE=1`
    /// in the environment turns them on for a run or a capture.
    pub people: Option<Dress>,
    /// For a picture of all levels: whoever comes after the player's own is a
    /// level simpler than the one before.
    pub parade: bool,
}

/// A skier fits in a ball of this size around the hips, m.
const REACH: f32 = 1.9;
/// Farther skiers cast no shadow, m.
const SHADOW: f32 = 85.;
/// Distances at which the simpler meshes take over, m, for a lens of 45
/// degrees. The skier is then about 1300, 330 and 100 pixels high in a window
/// of 2000.
const SIMPLER: [f32; 3] = [3.4, 13., 42.];

impl Skiers {
    pub fn new(g: &Gpu, scene: &BindGroupLayout, light: &Light) -> Self {
        let d = &g.device;
        let own = layout(d, &[uniform()]);
        let dummy = layout(d, &[]);
        let module = shader(
            d,
            concat!(include_str!("../light.wgsl"), include_str!("../skier.wgsl")),
        );
        let body = VertexBufferLayout {
            array_stride: size_of::<SkinVertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0=>Float32x3,1=>Snorm16x4,2=>Float32x2,3=>Snorm16x4,4=>Uint8x4,5=>Uint8x4,6=>Unorm8x4],
        };
        let pipes = std::array::from_fn(|stage| {
            let forward = stage == 2;
            let pipe = stages(
                d,
                &[scene, if forward { &light.layout } else { &dummy }, &own],
            );
            pipeline_culled(
                d,
                &module,
                Some(&pipe),
                "dressed",
                Some((if forward { "worn" } else { "mask" }, HDR.into())),
                &[Some(body.clone())],
                Some((CompareFunction::GreaterEqual, !forward)),
                if stage == 0 { 1 } else { 4 },
                Some(Face::Back),
            )
        });
        Self {
            empty: bind(d, &dummy, &[]),
            layout: own,
            pipes,
            places: vec![],
            count: 0,
            people: std::env::var_os("PEOPLE").map(|_| Dress::default()),
            parade: false,
        }
    }

    /// Takes the skiers of the next picture. Whoever keeps the place in the
    /// list keeps the clothes; new ones are made when a look changes.
    pub fn place<'a>(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        vp: Mat4,
        time: f64,
        wind: DVec3,
        shown: impl IntoIterator<Item = &'a Shown>,
    ) {
        // Left, right, bottom and top of the view.
        let rows = [0, 1, 3].map(|i| vp.row(i));
        let sides = [
            rows[2] + rows[0],
            rows[2] - rows[0],
            rows[2] + rows[1],
            rows[2] - rows[1],
        ];
        let sides = sides.map(|s| s / s.truncate().length().max(1e-6));
        // 1 for a lens of 45 degrees.
        let zoom = rows[1].truncate().length() * (std::f32::consts::PI / 8.).tan();
        self.count = 0;
        // Clothes take a few milliseconds to make. The first skier, the
        // player's own, gets them at once; the others wait for their turn.
        let mut spare = 1;
        for (index, skier) in shown.into_iter().enumerate() {
            if skier.fade <= 0. {
                continue;
            }
            let i = self.count;
            self.count += 1;
            if self.places.len() <= i {
                self.places.push(Place::new(&g.device, &self.layout));
            }
            let place = &mut self.places[i];
            let at = (skier.pose.origin - eye).as_vec3();
            place.seen = sides.iter().all(|s| s.truncate().dot(at) + s.w > -REACH);
            place.casts = at.length() < SHADOW;
            if !place.seen && !place.casts {
                continue;
            }
            let far = at.length() / zoom.max(0.1);
            let level = if self.parade {
                index.saturating_sub(1).min(3)
            } else {
                SIMPLER.iter().filter(|&&d| far > d).count()
            };
            place.detail = Detail::ALL[level];
            let now = i == 0 || spare > 0;
            if place.dress(&g.device, skier, self.people, now) {
                spare = 0;
            }
            let cling = skier.pose.snow_cling;
            if skier.on_plinth {
                place.airspeed = wind.length() as f32;
            } else if let Some((prev_p, prev_t)) = place.last_motion {
                let dt = time - prev_t;
                if (1e-4..0.25).contains(&dt) {
                    let vel = (skier.pose.origin - prev_p) / dt - wind;
                    let raw = vel.length().min(60.) as f32;
                    place.airspeed += (raw - place.airspeed) * (1. - (-dt as f32 * 10.).exp());
                }
            } else {
                place.airspeed = wind.length() as f32;
            }
            place.last_motion = Some((skier.pose.origin, time));

            let mut data = Skier {
                origin: at.extend(cling),
                visibility: {
                    let [l, r] = skier.pose.retrieving;
                    Vec4::new(1., 1. - l, 1. - r, 1.)
                },
                state: Vec4::new(
                    skier.fade.min(1.),
                    place.airspeed,
                    skier.pose.packed_snow,
                    f32::from(index == 0 && !skier.on_plinth),
                ),
                bones: [[Vec4::W, Vec4::ZERO]; MAX_BONES],
                table: place.table,
            };
            for (to, &m) in data.bones.iter_mut().zip(&skier.pose.bones) {
                *to = dual_quat(m);
            }
            g.queue
                .write_buffer(&place.data, 0, bytemuck::bytes_of(&data));
        }
    }

    /// `stage` is 0 for a shadow map, 1 for depth and 2 for the picture.
    pub fn draw(&self, p: &mut RenderPass, stage: usize, frame: &BindGroup, light: &Light) {
        p.set_pipeline(&self.pipes[stage]);
        p.set_bind_group(0, frame, &[]);
        let light = if stage == 2 {
            &light.group
        } else {
            &self.empty
        };
        p.set_bind_group(1, light, &[]);
        for place in &self.places[..self.count] {
            if !(if stage == 0 { place.casts } else { place.seen }) {
                continue;
            }
            // Until the right mesh is made another one will do.
            let right = place.meshes[place.detail as usize].as_ref();
            let Some(mesh) = right.or(place.meshes.iter().flatten().next()) else {
                continue;
            };
            p.set_bind_group(2, &place.group, &[]);
            p.set_vertex_buffer(0, mesh.vertices.slice(..));
            p.set_index_buffer(mesh.indices.slice(..), IndexFormat::Uint32);
            p.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }
}

impl Place {
    fn new(d: &Device, layout: &BindGroupLayout) -> Self {
        let data = buffer(d, size_of::<Skier>(), BufferUsages::UNIFORM);
        Self {
            made: None,
            table: Default::default(),
            meshes: Default::default(),
            group: bind(d, layout, &[data.as_entire_binding()]),
            data,
            detail: Detail::Near,
            seen: false,
            casts: false,
            last_motion: None,
            airspeed: 0.,
        }
    }

    /// Makes only what is missing: a mesh for a new shape, a table for new
    /// colours. Without `now` a missing mesh stays missing and the old clothes
    /// stay on. Tells whether a mesh was made.
    fn dress(&mut self, d: &Device, skier: &Shown, people: Option<Dress>, now: bool) -> bool {
        let shape = Shape::of(skier, people);
        let same = self.made.is_some_and(|(s, _)| s == shape);
        let fits = same && self.meshes[self.detail as usize].is_some();
        let coloured = self.made.is_some_and(|(_, l)| l == skier.look);
        if fits && coloured || !fits && !now {
            return false;
        }
        let (look, plinth) = (&skier.look, skier.on_plinth);
        let ski = SkiShape::preset(skier.skis);
        let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
        if fits && people.is_none() {
            self.table = wear::table(look, &skeleton, &ski, plinth);
        } else {
            if !same {
                self.meshes = Default::default();
            }
            let (made, table) = match people {
                Some(dress) => people::build(look, &skeleton, &ski, self.detail, dress),
                None => wear::build(look, &skeleton, &ski, self.detail, plinth),
            };
            self.meshes[self.detail as usize] = Some(Mesh::new(d, &made));
            self.table = table;
        }
        self.made = Some((shape, *look));
        !fits
    }
}
