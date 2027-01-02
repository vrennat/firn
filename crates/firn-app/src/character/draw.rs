//! Draws skiers: any number of them, each with a rig, a look, skis and a fade
//! of its own. The list may change every frame.

use super::cloth::Blown;
use super::look::Look;
use super::people::{self, Closet, Detail, Sewing, Shape, Table};
use crate::light::{Light, layout, stages, uniform};
use crate::mesh::{MAX_BONES, SkinMesh, SkinPose, SkinVertex};
use crate::post::HDR;
use crate::render::{Gpu, bind, buffer, pipeline_culled, shader};
use crate::shell::now;
use firn_sim::ski::SkiPreset;
use glam::{DVec3, Mat4, Quat, Vec3, Vec4};
use orders::Orders;
use wgpu::*;

mod orders;
#[cfg_attr(target_arch = "wasm32", path = "draw/browser.rs")]
#[cfg_attr(not(target_arch = "wasm32"), path = "draw/native.rs")]
mod worker;

/// One skier in the picture.
#[derive(Clone, Debug)]
pub struct Shown {
    pub pose: SkinPose,
    pub look: Look,
    pub(super) posed: Shape,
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
    /// Opacity, spare, snow from a fall, wearer of the camera.
    state: Vec4,
    /// Visibility of the body and of the two skis during retrieval.
    visibility: Vec4,
    contact_snow: [Vec4; 2],
    limb_snow: super::dusted::Coat,
    /// Water in the clothes below and above the hips.
    wet: Vec4,
    /// Unit dual quaternions `[real, dual]` for each bone (`x, y, z, w`).
    bones: [[Vec4; 2]; MAX_BONES],
    table: Table,
    cloth: Blown,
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

/// A pose as the graphics card gets it.
#[cfg(test)]
pub(crate) struct Rig(Vec<[Vec4; 2]>);

#[cfg(test)]
impl Rig {
    pub(crate) fn new(pose: &SkinPose) -> Self {
        Self(pose.bones.iter().copied().map(dual_quat).collect())
    }

    /// The same blend of dual quaternions as in `skier.wgsl`.
    pub fn moved(&self, joints: [u8; 4], weights: [u8; 4], p: Vec3, n: Vec3) -> (Vec3, Vec3) {
        let first = self.0[usize::from(joints[0])][0];
        let (mut real, mut dual) = (Vec4::ZERO, Vec4::ZERO);
        for (j, w) in joints.into_iter().zip(weights) {
            if w == 0 {
                continue;
            }
            let [q, d] = self.0[usize::from(j)];
            let w = f32::from(w) / 255. * if q.dot(first) < 0. { -1. } else { 1. };
            real += q * w;
            dual += d * w;
        }
        let size = real.length();
        let (real, dual) = (real / size, dual / size);
        let dual = dual - real * real.dot(dual);
        let q = Quat::from_vec4(real);
        let shift = (Quat::from_vec4(dual) * q.conjugate()).xyz() * 2.;
        (q * p + shift, q * n)
    }
}

#[derive(Clone)]
struct Mesh {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}

impl Mesh {
    fn draw(&self, p: &mut RenderPass) {
        p.set_vertex_buffer(0, self.vertices.slice(..));
        p.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..self.count, 0, 0..1);
    }

    /// None once the graphics card is gone.
    fn new(d: &Device, mesh: &SkinMesh) -> Option<Self> {
        let upload = |contents: &[u8], usage| {
            let buffer = d.create_buffer(&BufferDescriptor {
                label: Some("skier"),
                size: contents.len() as u64,
                usage,
                mapped_at_creation: true,
            });
            let mut to = buffer.get_mapped_range_mut(..).ok()?;
            to.copy_from_slice(contents);
            drop(to);
            buffer.unmap();
            Some(buffer)
        };
        Some(Self {
            vertices: upload(bytemuck::cast_slice(&mesh.vertices), BufferUsages::VERTEX)?,
            indices: upload(bytemuck::cast_slice(&mesh.indices), BufferUsages::INDEX)?,
            count: mesh.indices.len() as u32,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Order {
    shape: Shape,
    detail: Detail,
}

impl Order {
    /// Made while the picture waits.
    fn at_once(self, d: &Device, closet: &mut Closet) -> Option<(Self, Mesh)> {
        let mesh = Sewing::new(self.shape, self.detail).finish(closet);
        Some((self, Mesh::new(d, &mesh)?))
    }
}

/// What the animator can wear before it makes the next pose.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fitting {
    current: Option<(Shape, Look)>,
    ready: Option<Shape>,
}

impl Fitting {
    pub(super) fn choose(self, look: Look, skis: SkiPreset) -> (Look, SkiPreset) {
        if let Some((shape, worn)) = self.current {
            let wanted = Shape::new(&look, skis);
            if wanted != shape && self.ready != Some(wanted) {
                return (worn, shape.skis);
            }
        }
        (look, skis)
    }
}

/// Clothes and buffers of one place in the list, kept from frame to frame.
struct Place {
    /// What the meshes and the table were made for.
    made: Option<(Shape, Look)>,
    ready: Option<(Order, Mesh)>,
    /// What was asked for last.
    wanted: Option<Shape>,
    /// Since when a skier has been here without clothes, s.
    bare: Option<f64>,
    /// Whether the outfit that is wanted cannot be made.
    given_up: bool,
    table: Table,
    meshes: [Option<Mesh>; Detail::ALL.len()],
    data: Buffer,
    group: BindGroup,
    detail: Detail,
    /// In the camera's view, and near enough for a shadow on the snow.
    seen: bool,
    on_plinth: bool,
    casts: std::ops::Range<usize>,
}

pub enum Pass {
    Shadow(usize),
    Depth,
    Colour,
    Submerged,
}

pub struct Skiers {
    layout: BindGroupLayout,
    empty: BindGroup,
    /// For shadow, depth and colour, then depth and colour with the insides of clothes.
    pipes: [RenderPipeline; 5],
    submerged: RenderPipeline,
    /// Seen through a lens on the player's own helmet, which looks into the
    /// sleeves where they are cut off.
    pub worn: bool,
    // Stepping onto the block does not call for another outfit.
    block: Option<Mesh>,
    places: Vec<Place>,
    /// How many of the places are in use this frame.
    count: usize,
    /// Who makes the outfits in play. Still pictures wait for theirs.
    orders: Option<Orders<worker::Worker>>,
    /// The outfit of a new player, for whoever has none in play.
    plain: Option<(Order, Mesh)>,
    /// Pieces of what is made here.
    closet: Closet,
    /// For a picture of all levels: whoever comes after the player's own is a
    /// level simpler than the one before.
    pub parade: bool,
}

/// A skier fits in a ball of this size around the hips, m.
const REACH: f32 = 1.9;
/// Farther skiers cast no shadow, m.
const SHADOW: f32 = 85.;
/// Distances at which the simpler meshes take over, m, for a lens of 45
/// degrees and a picture of [`LINES`]. The skier is then about 1300, 330 and 100
/// pixels high.
const SIMPLER: [f32; 3] = [3.4, 13., 42.];
/// Height of the picture that [`SIMPLER`] is for, before it is enlarged. In a lower one
/// the simplest mesh takes over sooner, at the same size in pixels. The others wait for
/// their distance: straps and buckles that they leave out would still be missed.
const LINES: f32 = 2000.;
/// How much nearer a skier has to be than where a mesh took over until it goes again,
/// so that a picture whose size changes all the time does not swap them back and forth.
const KEEP: f32 = 1.08;
/// Who has nothing on for so long gets what a new player has, s.
const BARE: f64 = 1.;

/// The mesh for a skier so far away, for a lens of 45 degrees, who is drawn with `now`.
fn level(far: f32, lines: f32, now: usize) -> usize {
    let lower = (LINES / lines.max(1.)).clamp(1., 2.5);
    let [near, middle, last] = SIMPLER;
    let from = [near, middle, last / lower];
    let at = |far: f32| from.iter().filter(|&&d| far > d).count();
    now.clamp(at(far), at(far * KEEP))
}

impl Skiers {
    pub fn new(g: &Gpu, scene: &BindGroupLayout, light: &Light) -> Self {
        let d = &g.device;
        let own = layout(d, &[uniform()]);
        let dummy = layout(d, &[]);
        let module = shader(
            d,
            concat!(
                include_str!("../light.wgsl"),
                include_str!("../cloth.wgsl"),
                include_str!("../skier.wgsl")
            ),
        );
        let body = VertexBufferLayout {
            array_stride: size_of::<SkinVertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0=>Float32x3,1=>Snorm16x4,2=>Float32x2,3=>Snorm16x4,4=>Uint8x4,5=>Uint8x4,6=>Unorm8x4],
        };
        let pipes = std::array::from_fn(|stage| {
            let forward = stage == 2 || stage == 4;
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
                (stage < 3).then_some(Face::Back),
            )
        });
        let submerged = pipeline_culled(
            d,
            &module,
            Some(&stages(d, &[scene, &dummy, &own])),
            "dressed",
            Some(("submerged", HDR.into())),
            &[Some(body)],
            Some((CompareFunction::GreaterEqual, true)),
            1,
            None,
        );
        Self {
            submerged,
            worn: false,
            empty: bind(d, &dummy, &[]),
            layout: own,
            pipes,
            block: Mesh::new(d, &people::plinth::make(Detail::Close)),
            places: vec![],
            count: 0,
            orders: None,
            plain: None,
            closet: Closet::default(),
            parade: false,
        }
    }

    /// The old skier has left. Their mesh must not be used while the new
    /// skier's clothes are being made. Index 0 belongs to the local player.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_visitor(&mut self, i: usize) {
        if i > 0
            && let Some(place) = self.places.get_mut(i)
        {
            place.clear();
        }
    }

    pub(crate) fn fitting(&self, i: usize) -> Fitting {
        match self.places.get(i) {
            Some(p) if self.orders.is_some() => Fitting {
                current: p.made,
                ready: p.ready.as_ref().map(|(order, _)| order.shape),
            },
            _ => Fitting::default(),
        }
    }

    /// The clothes in this frame, even when a different outfit is on order.
    pub fn worn(&self) -> Option<Look> {
        let first = self.places.get(..self.count)?.first()?;
        first.made.map(|(_, look)| look)
    }

    /// Whether those clothes stay on because the ones that are wanted cannot be made.
    pub fn gave_up(&self) -> bool {
        let first = self.places[..self.count].first();
        first.is_some_and(|place| place.given_up)
    }

    /// Begin fitting the player while the first hill loads. The outfit of a new player is
    /// made right here: it has to be there when nothing comes from anywhere else.
    pub fn start(&mut self, g: &Gpu, look: &Look, skis: SkiPreset) {
        let mut orders = Orders::new(worker::Worker::new(g));
        let near = |look| Order {
            shape: Shape::new(look, skis),
            detail: Detail::Near,
        };
        orders.ask(near(look), false, now());
        self.orders = Some(orders);
        self.plain = near(&Look::default()).at_once(&g.device, &mut Closet::default());
    }

    /// Takes the skiers of the next picture. Whoever keeps the place in the
    /// list keeps the clothes; new ones are made when a look changes. The picture has
    /// so many `lines` before it is enlarged.
    pub fn place<'a>(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        vp: Mat4,
        sun: Vec3,
        lines: f32,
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
        let now = now();
        let mut ordered = false;
        let previous = self.count;
        self.count = 0;
        for (i, skier) in shown.into_iter().enumerate() {
            self.count += 1;
            if self.places.len() <= i {
                self.places.push(Place::new(&g.device, &self.layout));
            }
            let place = &mut self.places[i];
            if skier.fade <= 0. {
                place.seen = false;
                place.casts = 0..0;
                continue;
            }
            let at = (skier.pose.origin - eye).as_vec3();
            place.seen = sides.iter().all(|s| s.truncate().dot(at) + s.w > -REACH);
            // Inside the middle map the far one has no weight (sunThrough).
            // Leave two metres for the filter and the shift to whole texels.
            let distance = at.length();
            place.casts = if distance >= SHADOW {
                0..0
            } else {
                let far = distance + REACH + 2. >= 0.80 * crate::light::MAPS[1];
                crate::light::first_map(sun, at, REACH)..2 + usize::from(far)
            };
            if !place.seen && place.casts.is_empty() {
                continue;
            }
            let far = distance / zoom.max(0.1);
            let level = if self.parade {
                i.saturating_sub(1).min(3)
            } else {
                level(far, lines, place.detail as usize)
            };
            let detail = Detail::ALL[level];
            place.on_plinth = skier.on_plinth;
            let (mut shape, mut look) = (Shape::new(&skier.look, skier.skis), skier.look);
            if place.wanted.replace(shape) != Some(shape)
                && let Some(orders) = &mut self.orders
            {
                orders.forgive(shape);
            }
            let possible = |shape| {
                let order = Order { shape, detail };
                let orders = self.orders.as_ref();
                orders.map_or(Some(order), |o| o.possible(order, now))
            };
            let mut order = possible(shape);
            place.given_up = order.is_none() && place.made.is_none_or(|(worn, _)| worn != shape);
            if place.given_up
                && let Some(worn) = place.made
            {
                // That one stays on, and has to look right from everywhere.
                (shape, look) = worn;
                order = possible(shape);
            }
            let level = order.map_or(detail, |o| o.detail);
            let same = place.made.is_some_and(|(s, _)| s == shape);
            let mut ready = place.ready.take().filter(|(order, _)| order.shape == shape);
            let fits = same && place.meshes[level as usize].is_some();
            if !fits
                && !ordered
                && ready.is_none()
                && let Some(order) = order
            {
                if let Some(orders) = &mut self.orders {
                    ready = orders.ask(order, same, now);
                    ordered = ready.is_none();
                } else {
                    ready = order.at_once(&g.device, &mut self.closet);
                }
            }
            if skier.posed != shape {
                // The pose still belongs to the old outfit. Keep it moving.
                place.ready = ready;
            } else {
                if let Some((order, mesh)) = ready {
                    if !same {
                        place.meshes = Default::default();
                    }
                    place.hang(order, mesh);
                }
                if place.meshes[level as usize].is_some() {
                    place.detail = level;
                }
                if place.meshes[place.detail as usize].is_some()
                    && place.made != Some((shape, look))
                {
                    place.dye(shape, look);
                }
            }
            if place.made.is_some() {
                place.bare = None;
            } else if now - *place.bare.get_or_insert(now) > BARE
                && let Some((order, mesh)) = &self.plain
            {
                // A skier is always there.
                place.hang(*order, mesh.clone());
                place.dye(order.shape, Look::default());
            }
            // The first pose of that one comes with the next picture.
            if place.made.is_none_or(|(shape, _)| shape != skier.posed) {
                place.seen = false;
                place.casts = 0..0;
                continue;
            }
            let cling = skier.pose.snow_cling;
            let mut data = Skier {
                origin: at.extend(cling),
                contact_snow: skier.pose.contact_snow,
                limb_snow: skier.pose.limb_snow,
                wet: skier.pose.wet,
                visibility: {
                    let [l, r] = skier.pose.retrieving;
                    Vec4::new(1., 1. - l, 1. - r, 1.)
                },
                state: Vec4::new(
                    skier.fade.min(1.),
                    skier.pose.high_spray.min(cling),
                    skier.pose.packed_snow,
                    f32::from(i == 0 && !skier.on_plinth),
                ),
                bones: [[Vec4::W, Vec4::ZERO]; MAX_BONES],
                table: place.table,
                cloth: skier.pose.cloth,
            };
            for (to, &m) in data.bones.iter_mut().zip(&skier.pose.bones) {
                *to = dual_quat(m);
            }
            g.queue
                .write_buffer(&place.data, 0, bytemuck::bytes_of(&data));
        }
        for place in self.places.iter_mut().take(previous).skip(self.count) {
            place.clear();
        }
    }

    pub fn draw(&self, p: &mut RenderPass, pass: Pass, frame: &BindGroup, light: &Light) {
        let stage = match pass {
            Pass::Shadow(_) => 0,
            Pass::Depth | Pass::Submerged => 1,
            Pass::Colour => 2,
        };
        p.set_bind_group(0, frame, &[]);
        let light = if stage == 2 {
            &light.group
        } else {
            &self.empty
        };
        p.set_bind_group(1, light, &[]);
        for (i, place) in self.places[..self.count].iter().enumerate() {
            let inside = self.worn && i == 0 && stage > 0;
            if matches!(pass, Pass::Submerged) {
                if i != 0 {
                    break;
                }
                p.set_pipeline(&self.submerged);
            } else {
                p.set_pipeline(&self.pipes[if inside { stage + 2 } else { stage }]);
            }
            let draw = match pass {
                Pass::Shadow(i) => place.casts.contains(&i),
                _ => place.seen,
            };
            if !draw {
                continue;
            }
            let Some(mesh) = &place.meshes[place.detail as usize] else {
                continue;
            };
            p.set_bind_group(2, &place.group, &[]);
            mesh.draw(p);
            if place.on_plinth
                && let Some(block) = &self.block
            {
                block.draw(p);
            }
        }
    }
}

impl Place {
    fn new(d: &Device, layout: &BindGroupLayout) -> Self {
        let data = buffer(d, size_of::<Skier>(), BufferUsages::UNIFORM);
        Self {
            made: None,
            ready: None,
            wanted: None,
            bare: None,
            given_up: false,
            table: Default::default(),
            meshes: Default::default(),
            group: bind(d, layout, &[data.as_entire_binding()]),
            data,
            detail: Detail::Near,
            seen: false,
            on_plinth: false,
            casts: 0..0,
        }
    }

    fn clear(&mut self) {
        self.made = None;
        self.ready = None;
        self.wanted = None;
        self.bare = None;
        self.given_up = false;
        self.meshes = Default::default();
    }

    fn hang(&mut self, order: Order, mesh: Mesh) {
        self.detail = order.detail;
        self.meshes[order.detail as usize] = Some(mesh);
    }

    fn dye(&mut self, shape: Shape, look: Look) {
        self.table = people::table(&look, shape.skis);
        self.made = Some((shape, look));
    }
}

#[cfg(test)]
mod tests;
