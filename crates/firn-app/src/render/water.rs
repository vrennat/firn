//! A level sheet per water height. The existing snow and rock depth cuts
//! out the banks and islands, including the edge of the moving snow mesh.
use super::{HDR, attachment, bind, buffer, depth_view, layout, pipeline, shader, stages, texture};
use firn_sim::terrain::Terrain;
use glam::{DVec3, Mat4, Vec2, Vec3, Vec4};
use wgpu::{util::DeviceExt, *};

const STEP: usize = 8;
const TILE: usize = 16;
const WIDTH: u32 = 448;
const HEIGHT: u32 = 252;

struct Sheet {
    level: f64,
    vertices: Vec<[f32; 5]>,
    indices: Vec<u32>,
    tiles: Vec<(Vec3, Vec3)>,
}

// Fraction of the last 160 m where wind crossed uninterrupted water.
// A narrow fan softens the wake of islands without a texture per frame.
fn fetch(n: usize, p: usize, wind: Vec2, wet: impl Fn(usize) -> bool) -> f32 {
    let from = Vec2::new((p % n) as f32, (p / n) as f32);
    let reach = |axis: Vec2| {
        (1..=20)
            .take_while(|&i| {
                let q = (from - axis * i as f32).round().as_uvec2();
                (q.x as usize) < n && (q.y as usize) < n && wet(q.y as usize * n + q.x as usize)
            })
            .count() as f32
    };
    let side = wind.perp() * 0.22;
    (reach(wind - side) + 2. * reach(wind) + reach(wind + side)) / 80.
}

fn sheets(world: &firn_world::World, wind: DVec3) -> Vec<Sheet> {
    if world.shore(0).is_empty() {
        return Vec::new();
    }
    let n = (world.size() as usize).div_ceil(STEP) + 1;
    let axis = Vec2::new(wind.x as f32, wind.z as f32).normalize_or(Vec2::new(0.8, -0.6));
    let mut sheets = Vec::new();
    let mut samples = vec![None; n * n];
    for (k, point) in samples.iter_mut().enumerate() {
        let x = ((k % n) * STEP) as f64;
        let z = ((k / n) * STEP) as f64;
        if let Some(w) = world.water(x, z) {
            *point = Some(w);
            if !sheets.iter().any(|s: &Sheet| s.level == w.level) {
                sheets.push(Sheet {
                    level: w.level,
                    vertices: vec![],
                    indices: vec![],
                    tiles: vec![],
                });
            }
        }
    }
    for sheet in &mut sheets {
        let mut ids = vec![u32::MAX; n * n];
        for j in (0..n - 1).step_by(TILE) {
            for i in (0..n - 1).step_by(TILE) {
                let mut lo = Vec3::splat(f32::INFINITY);
                let mut hi = -lo;
                for z in j..(j + TILE).min(n - 1) {
                    for x in i..(i + TILE).min(n - 1) {
                        let k = z * n + x;
                        let corners = [k, k + 1, k + n, k + n + 1];
                        let depth = |p: usize| {
                            samples[p]
                                .filter(|s| s.level == sheet.level)
                                .map_or(0., |w| w.depth as f32)
                        };
                        if corners.iter().all(|&p| depth(p) == 0.) {
                            continue;
                        }
                        let [a, b, c, d] = corners.map(|p| {
                            if ids[p] == u32::MAX {
                                ids[p] = sheet.vertices.len() as u32;
                                sheet.vertices.push([
                                    ((p % n) * STEP) as f32,
                                    sheet.level as f32,
                                    ((p / n) * STEP) as f32,
                                    depth(p),
                                    fetch(n, p, axis, |q| depth(q) > 0.),
                                ]);
                            }
                            let v = Vec3::from_slice(&sheet.vertices[ids[p] as usize]);
                            lo = lo.min(v);
                            hi = hi.max(v);
                            ids[p]
                        });
                        sheet.indices.extend([a, c, b, b, c, d]);
                    }
                }
                if lo.x <= hi.x {
                    sheet.tiles.push(((lo + hi) * 0.5, (hi - lo) * 0.5));
                }
            }
        }
    }
    sheets
}

struct Surface {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
    tiles: Vec<(Vec3, Vec3)>,
    mirror: TextureView,
    image: BindGroup,
    visible: bool,
}

pub(super) struct Water {
    surfaces: Vec<Surface>,
    reflected: RenderPipeline,
    terrain: Buffer,
    count: u32,
    z: TextureView,
    prepass: RenderPipeline,
    water: RenderPipeline,
    /// Where somebody fell in. See `Splash::rings`.
    rings: Buffer,
    immersed: bool,
}

impl Water {
    pub(super) fn new(
        d: &Device,
        scene: &BindGroupLayout,
        light: &BindGroupLayout,
        world: &firn_world::World,
        rows: usize,
        wind: DVec3,
    ) -> Option<Self> {
        let sheets = sheets(world, wind);
        if sheets.is_empty() {
            return None;
        }
        let module = shader(
            d,
            concat!(include_str!("../light.wgsl"), include_str!("water.wgsl")),
        );
        let image = layout(
            d,
            &[
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                crate::light::uniform(),
            ],
        );
        let rings = buffer(d, size_of::<[Vec4; 2]>(), BufferUsages::UNIFORM);
        let surface = [Some(VertexBufferLayout {
            array_stride: 20,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0=>Float32x4,1=>Float32],
        })];
        let prepass = pipeline(
            d,
            &module,
            Some(&stages(d, &[scene])),
            "basin",
            None,
            &surface,
            Some((CompareFunction::Greater, true)),
            4,
        );
        let water = pipeline(
            d,
            &module,
            Some(&stages(d, &[scene, light, &image])),
            "basin",
            Some(("water", HDR.into())),
            &surface,
            Some((CompareFunction::GreaterEqual, false)),
            4,
        );
        // Use the first water vertex as the instance to supply the mirror height.
        let reflected = pipeline(
            d,
            &module,
            Some(&stages(d, &[scene])),
            "mirror",
            Some(("mountains", HDR.into())),
            &[
                Some(VertexBufferLayout {
                    array_stride: 24,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3],
                }),
                Some(VertexBufferLayout {
                    array_stride: 20,
                    step_mode: VertexStepMode::Instance,
                    attributes: &vertex_attr_array![2=>Float32x4],
                }),
            ],
            Some((CompareFunction::Greater, true)),
            1,
        );
        let upload = |contents: &[u8], usage| {
            d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("lake"),
                contents,
                usage,
            })
        };
        let target = |format, usage| {
            texture(
                d,
                "reflection",
                WIDTH,
                HEIGHT * 2,
                1,
                format,
                1,
                TextureUsages::RENDER_ATTACHMENT | usage,
            )
            .create_view(&Default::default())
        };
        let surfaces = sheets
            .into_iter()
            .map(|s| {
                let mirror = target(HDR, TextureUsages::TEXTURE_BINDING);
                Surface {
                    vertices: upload(bytemuck::cast_slice(&s.vertices), BufferUsages::VERTEX),
                    indices: upload(bytemuck::cast_slice(&s.indices), BufferUsages::INDEX),
                    count: s.indices.len() as u32,
                    tiles: s.tiles,
                    image: bind(
                        d,
                        &image,
                        &[
                            BindingResource::TextureView(&mirror),
                            rings.as_entire_binding(),
                        ],
                    ),
                    mirror,
                    visible: false,
                }
            })
            .collect();
        // Reuse the range vertex stream with every other row and column.
        let mut indices = vec![];
        let n = rows as u32;
        for j in (2..n).step_by(2) {
            for i in (2..n).step_by(2) {
                let k = j * n + i;
                indices.extend([k - 2 * n - 2, k - 2, k, k, k - 2 * n, k - 2 * n - 2]);
            }
        }
        Some(Self {
            surfaces,
            reflected,
            terrain: upload(bytemuck::cast_slice(&indices), BufferUsages::INDEX),
            count: indices.len() as u32,
            z: target(TextureFormat::Depth32Float, TextureUsages::empty()),
            prepass,
            water,
            rings,
            immersed: false,
        })
    }
    pub(super) fn ripple(&mut self, q: &Queue, (at, speed): (Vec4, f32), immersed: bool) {
        self.immersed = immersed;
        let data = [at, Vec4::new(speed, f32::from(immersed), 0., 0.)];
        q.write_buffer(&self.rings, 0, bytemuck::cast_slice(&data));
    }
    // Return the local wash level, relative to the eye. Even when looking
    // inland with the water behind us the wet strip on the bank stays put.
    pub(super) fn look(&mut self, eye: DVec3, vp: Mat4) -> Option<f32> {
        let mut nearest = None;
        let mut distance = 80.0_f32.powi(2);
        let planes = crate::objects::planes(vp);
        for s in &mut self.surfaces {
            s.visible = false;
            for &(centre, half) in &s.tiles {
                let at = (centre.as_dvec3() - eye).as_vec3();
                let d = (at.abs() - half).max(Vec3::ZERO).length_squared();
                if d < distance {
                    nearest = Some(at.y);
                    distance = d;
                }
                s.visible = s.visible
                    || planes
                        .iter()
                        .all(|p| p.truncate().dot(at) + p.w >= -p.truncate().abs().dot(half));
            }
        }
        nearest
    }
    pub(super) fn reflect(
        &self,
        enc: &mut CommandEncoder,
        scene: &BindGroup,
        range: &crate::range::Range,
        skiers: &crate::character::draw::Skiers,
        light: &crate::light::Light,
    ) {
        for s in self.surfaces.iter().filter(|s| s.visible) {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[attachment(
                    &s.mirror,
                    None,
                    LoadOp::Clear(Color::TRANSPARENT),
                )],
                depth_stencil_attachment: depth_view(&self.z, LoadOp::Clear(0.)),
                ..Default::default()
            });
            // Two disjoint viewports in one pass. The submerged image
            // cannot replace any part of the reflected mountains.
            let (w, h) = (WIDTH as f32, HEIGHT as f32);
            pass.set_viewport(0., 0., w, h, 0., 1.);
            pass.set_pipeline(&self.reflected);
            pass.set_bind_group(0, scene, &[]);
            pass.set_vertex_buffer(0, range.mesh.as_ref().unwrap().0.slice(..));
            pass.set_vertex_buffer(1, s.vertices.slice(..));
            pass.set_index_buffer(self.terrain.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..self.count, 0, 0..1);
            if self.immersed {
                pass.set_viewport(0., h, w, h, 0., 1.);
                skiers.draw(
                    &mut pass,
                    crate::character::draw::Pass::Submerged,
                    scene,
                    light,
                );
            }
        }
    }
    pub(super) fn draw(&self, pass: &mut RenderPass, depth: bool) {
        for s in self.surfaces.iter().filter(|s| s.visible) {
            if depth {
                pass.set_pipeline(&self.prepass);
            } else {
                pass.set_pipeline(&self.water);
                pass.set_bind_group(2, &s.image, &[]);
            }
            pass.set_vertex_buffer(0, s.vertices.slice(..));
            pass.set_index_buffer(s.indices.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..s.count, 0, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_island_shelters_only_its_downwind_side() {
        let wet = |p: usize| !(28..=32).contains(&(p % 64));
        let at = |x: usize| 32 * 64 + x;
        assert_eq!(fetch(64, at(27), Vec2::X, wet), 1.);
        assert!(fetch(64, at(34), Vec2::X, wet) < 0.1);
        assert_eq!(fetch(64, at(34), -Vec2::X, wet), 1.);
        assert_eq!(fetch(64, at(54), Vec2::X, wet), 1.);
    }
}
