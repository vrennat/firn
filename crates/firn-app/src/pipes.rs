//! Draws the curved walls of `firn_sim::transition`. The rings of the ground know
//! one height for each place and cannot follow a wall of 82 degrees, so each
//! shape has a mesh of its own, fine where it bends, and the ground passes below.
use crate::{
    camera::View,
    groundwork::each,
    render::{pipeline_culled, shader},
    ride::Hill,
};
use bytemuck::{Pod, Zeroable};
use firn_sim::{
    terrain::Terrain,
    transition::{Form, Shape},
};
use glam::{DVec2, DVec3, Vec3};
use wgpu::{util::DeviceExt, *};

/// Metres that a mesh reaches over the hill around it, and how far its edge
/// hangs down behind that.
const LAP: f64 = 0.5;
const SKIRT: f64 = 1.5;
/// Shapes are left out farther away than this, m.
const FAR: f64 = 1200.;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Point {
    at: [f32; 4],
    normal: [f32; 4],
    a: [u8; 4],
    b: [u8; 4],
    more: [f32; 3],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Sun,
    Depth,
    Seen,
}

/// A wall, ready for the chip once it is lit.
pub struct Woven {
    points: Vec<Point>,
    index: Vec<u32>,
    middle: DVec2,
    reach: f64,
    /// Where the points on the snow are, which come first. The others are the skirt, and
    /// `hung` tells from which of these each hangs.
    places: Vec<DVec3>,
    hung: Vec<u32>,
    high: f64,
}

/// Points that are lit at once. Some shapes have so many in a row that it takes 6 ms.
const PART: usize = 16;

/// All walls of a hill.
pub fn woven(hill: &Hill) -> Vec<Woven> {
    let shapes = hill.shapes().map_or(&[][..], |s| &s.list);
    let mut walls: Vec<_> = shapes.iter().map(|s| weave(hill, s, &net(s))).collect();
    if let Some(slab) = hill.world().and_then(|w| w.perch_rock()) {
        walls.push(drift(hill, slab));
    }
    walls
}

/// Unmilled snow on a rock uses the same material as the shelf. Keep the
/// overhanging rim off the height grid and smooth the normals over its roll.
fn drift(hill: &Hill, slab: &firn_world::scenery::Thing) -> Woven {
    let rows = firn_world::scenery::perch::drift().map(|row| row.map(|p| slab.point(p.as_dvec3())));
    let width = rows[0].len();
    let mut points = Vec::new();
    let mut index = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        for (j, p) in row.iter().enumerate() {
            let along = rows[(i + 1).min(rows.len() - 1)][j] - rows[i.saturating_sub(1)][j];
            let across = row[(j + 1).min(width - 1)] - row[j.saturating_sub(1)];
            let normal = across.cross(along).normalize();
            let look = hill.appearance(p.x, p.z);
            let weigh =
                |k: usize| std::array::from_fn(|l| (look.weights[k + l] * 255. + 0.5) as u8);
            points.push(Point {
                at: p.as_vec3().extend(-1.).to_array(),
                normal: normal.as_vec3().extend(0.).to_array(),
                a: weigh(0),
                b: weigh(4),
                more: [look.grain_mm, 0., 0.],
            });
            if i + 1 < rows.len() && j + 1 < width {
                let a = (i * width + j) as u32;
                let b = a + width as u32;
                index.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
    }
    Woven {
        points,
        index,
        middle: DVec2::new(slab.position.x, slab.position.z),
        reach: 1.6 * slab.size,
        high: slab.size,
        // Plain snow uses the terrain shadow, with no wall milling or dye.
        places: Vec::new(),
        hung: Vec::new(),
    }
}

impl Woven {
    pub fn parts(&self) -> usize {
        self.places.len().div_ceil(PART)
    }

    /// How [`clear`] the points of a part are.
    pub fn clear(&self, hill: &Hill, sun: Vec3, k: usize) -> Vec<f32> {
        let part = self.places.chunks(PART).nth(k).unwrap_or_default();
        (part.iter())
            .map(|at| clear(&**hill, *at, sun.as_dvec3(), self.high))
            .collect()
    }

    #[cfg(test)]
    pub fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.points)
    }

    /// Takes over all parts of that.
    pub fn light(&mut self, parts: impl Iterator<Item = Vec<f32>>) {
        let (snow, skirt) = self.points.split_at_mut(self.places.len());
        for (point, clear) in snow.iter_mut().zip(parts.flatten()) {
            point.more[2] = clear;
        }
        for (point, k) in skirt.iter_mut().zip(&self.hung) {
            point.more[2] = snow[*k as usize].more[2];
        }
    }
}

struct Mesh {
    points: Buffer,
    index: Buffer,
    count: u32,
    middle: DVec2,
    reach: f64,
    seen: bool,
    near_lens: bool,
}

pub struct Pipes {
    sun: RenderPipeline,
    depth: RenderPipeline,
    lens_depth: RenderPipeline,
    colour: RenderPipeline,
    list: Vec<Mesh>,
}

impl Pipes {
    pub fn new(d: &Device, forward: &PipelineLayout, depth: &PipelineLayout) -> Self {
        let module = shader(
            d,
            concat!(
                include_str!("light.wgsl"),
                include_str!("snow.wgsl"),
                include_str!("pipe.wgsl")
            ),
        );
        let buffers = [Some(VertexBufferLayout {
            array_stride: size_of::<Point>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Unorm8x4, 3 => Unorm8x4, 4 => Float32x3],
        })];
        let bare = |count, vertex, fragment| {
            let less = Some((CompareFunction::Greater, true));
            let back = Some(Face::Back);
            pipeline_culled(
                d,
                &module,
                Some(depth),
                vertex,
                fragment,
                &buffers,
                less,
                count,
                back,
            )
        };
        Self {
            sun: bare(1, "wall_depth", None),
            depth: bare(4, "wall_depth", None),
            lens_depth: bare(4, "wall", Some(("mask_wall", crate::post::HDR.into()))),
            colour: pipeline_culled(
                d,
                &module,
                Some(forward),
                "wall",
                Some(("painted", crate::post::HDR.into())),
                &buffers,
                Some((CompareFunction::GreaterEqual, false)),
                4,
                Some(Face::Back),
            ),
            list: Vec::new(),
        }
    }

    /// Takes over the walls of another hill, or the same with new snow or light.
    pub fn take(&mut self, d: &Device, walls: &[Woven]) {
        let make = |contents: &[u8], usage| {
            d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("curved wall"),
                contents,
                usage,
            })
        };
        let mesh = |w: &Woven| Mesh {
            points: make(
                bytemuck::cast_slice(&w.points),
                BufferUsages::VERTEX | BufferUsages::COPY_DST,
            ),
            index: make(bytemuck::cast_slice(&w.index), BufferUsages::INDEX),
            count: w.index.len() as u32,
            middle: w.middle,
            reach: w.reach,
            seen: true,
            near_lens: false,
        };
        self.list = walls.iter().map(mesh).collect();
    }

    /// Takes over the light on the walls it has.
    pub fn shine(&self, q: &Queue, walls: &[Woven]) {
        for (mesh, wall) in self.list.iter().zip(walls) {
            q.write_buffer(&mesh.points, 0, bytemuck::cast_slice(&wall.points));
        }
    }

    /// Picks what is in view.
    pub fn look(&mut self, view: View) {
        for m in &mut self.list {
            let to = m.middle - DVec2::new(view.eye.x, view.eye.z);
            let ahead = to.dot(DVec2::new(view.direction.x, view.direction.z).normalize_or_zero());
            // Shadows and wide lenses need a little of what is behind.
            let distance = to.length() - m.reach;
            m.seen = distance < FAR && ahead > -m.reach - 20.;
            // Only a nearby wall seen through a worn lens needs per-pixel depth.
            m.near_lens = distance < 5. && view.shot.worn > 0. && view.shot.bend > 0.;
        }
    }

    pub fn draw(&self, p: &mut RenderPass, pass: Pass) {
        let mut ready = None;
        for m in self.list.iter().filter(|m| m.seen) {
            let lens = pass == Pass::Depth && m.near_lens;
            if ready != Some(lens) {
                p.set_pipeline(match pass {
                    Pass::Sun => &self.sun,
                    Pass::Depth if lens => &self.lens_depth,
                    Pass::Depth => &self.depth,
                    Pass::Seen => &self.colour,
                });
                ready = Some(lens);
            }
            p.set_vertex_buffer(0, m.points.slice(..));
            p.set_index_buffer(m.index.slice(..), IndexFormat::Uint32);
            p.draw_indexed(0..m.count, 0, 0..1);
        }
    }
}

/// Steps from `a` to `b` of at most `step`, without `b`.
fn steps(a: f64, b: f64, step: f64) -> impl Iterator<Item = f64> {
    let n = ((b - a) / step).ceil().max(0.) as usize;
    (0..n).map(move |i| a + (b - a) * i as f64 / n as f64)
}

/// Depths into the wall from `from` (negative on the floor) to the outer edge,
/// close together where the snow bends.
fn depths(s: &Shape, from: f64) -> Vec<f64> {
    let c = &s.curve;
    let last = c.along(c.top_u);
    let mut out: Vec<f64> = steps(from, 0., 1.3).collect();
    out.extend(steps(0., c.lip_s, 0.22).map(|s| c.depth(s)));
    out.extend(steps(c.lip_s, last, (last - c.lip_s) / 10.).map(|s| c.depth(s)));
    out.extend([0., 0.25, 0.8].map(|d| c.top_u + d));
    let edge = c.top_u + s.plan.deck - firn_sim::transition::MARGIN + LAP;
    out.extend(steps(c.top_u + 1.6, edge, 1.5));
    out.push(edge);
    out
}

/// How far the sun stands over the highest snow in its way, as a slope. Only
/// what is near counts: a wall `high` metres tall and its neighbours.
fn clear(hill: &dyn Terrain, at: DVec3, sun: DVec3, high: f64) -> f32 {
    let level = DVec2::new(sun.x, sun.z);
    let rise = sun.y / level.length().max(1e-6);
    let toward = level.normalize_or_zero();
    let mut most = -1f64;
    let mut far = 0.4;
    // Nothing is taller than the wall by much, so nothing farther can matter. Nor does
    // more snow make full shade any deeper.
    while far * rise.max(0.05) < 1.4 * high && rise - most > -0.3 {
        let h = hill
            .surface(at.x + toward.x * far, at.z + toward.y * far)
            .height;
        most = most.max((h - at.y - 0.03) / far);
        far += (0.06 * far).clamp(0.25, 0.8);
    }
    (rise - most).clamp(-0.3, 0.3) as f32
}

/// Places of the mesh as rows of the same length, in metres down and to the left
/// of the shape, with how far into the wall each is.
fn net(s: &Shape) -> Vec<Vec<(f64, f64, f64)>> {
    let edge = |us: &[f64]| us[us.len() - 1];
    match s.plan.form {
        Form::Pipe {
            floor,
            length,
            wander,
            twin,
        } => {
            let half = 0.5 * floor;
            let us = depths(s, -half);
            // From the middle outward, then both ways.
            let mut side: Vec<(f64, f64)> = us.iter().map(|u| (half + u, *u)).collect();
            if let Some(apart) = twin {
                // Between the two is a ridge, with its top in the middle.
                let inner = us.iter().rev().filter(|u| half + **u < 0.5 * apart);
                let ridge = (0.5 * apart - half, 0.);
                let inner = std::iter::once(&ridge.0).chain(inner);
                let mut all: Vec<_> = inner.map(|u| (0.5 * apart - half - u, *u)).collect();
                all.extend(side.iter().skip(1).map(|(b, u)| (0.5 * apart + b, *u)));
                side = all;
            }
            let across: Vec<(f64, f64)> = (side.iter().rev().map(|(b, u)| (-b, *u)))
                .chain(side.iter().skip(1).copied())
                .collect();
            let rows = steps(-LAP, length + LAP, 1.).chain([length + LAP]);
            rows.map(|a| {
                let swing = wander.map_or(0., |(by, wave)| {
                    by * (std::f64::consts::TAU * a / wave).sin()
                });
                across.iter().map(|(b, u)| (a, b + swing, *u)).collect()
            })
            .collect()
        }
        Form::Quarter { width, floor } => {
            let half = 0.5 * width + s.plan.ends.0 + LAP;
            let us = depths(s, -floor - LAP);
            let rows = steps(-half, half, 1.).chain([half]);
            rows.map(|b| us.iter().map(|u| (*u, b, *u)).collect())
                .collect()
        }
        Form::Bowl { floor, .. } => {
            let us = depths(s, 0.05 - floor);
            let turns = (std::f64::consts::TAU * (floor + edge(&us)) / 0.9).ceil();
            (0..=turns as usize)
                .map(|i| {
                    let (sin, cos) = (std::f64::consts::TAU * i as f64 / turns).sin_cos();
                    us.iter()
                        .map(|u| ((floor + u) * cos, (floor + u) * sin, *u))
                        .collect()
                })
                .collect()
        }
        Form::Hip {
            angle,
            length,
            nose,
        } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let end = length + s.plan.ends.1 + LAP;
            let us = depths(s, -2. * firn_sim::transition::MARGIN);
            let half = end * sin / cos + edge(&us) / cos;
            let rows = steps(-half, half, 0.8).chain([half]);
            rows.map(|b| {
                let round = ((b * b + nose * nose).sqrt() - nose) * cos;
                us.iter()
                    .map(|u| (((u + round) / sin).min(end), b, *u))
                    .collect()
            })
            .collect()
        }
    }
}

/// The finish fades at both ends of a pipe and also across the outer
/// deck. The edge overlaps ordinary snow, with no milled finish there.
fn finish(s: &Shape, a: f64, b: f64, u: f64) -> f64 {
    let height = s.stands(a, b);
    if !matches!(s.plan.form, Form::Pipe { .. }) {
        return height;
    }
    let width = s.plan.deck - firn_sim::transition::MARGIN;
    let outer = (width - LAP).max(LAP);
    let left = s.curve.top_u + outer - u;
    height * (left / outer.min(3.)).clamp(0., 1.)
}

/// A pipe or bowl has blue lines every 12 m. The shorter shapes need a
/// single outline, following the two shoulders of a quarterpipe or the
/// foot of both faces of a hip. Scale the 16 cm brush to 32 cm up a
/// wall and 21 cm around a hip. Stay inside the central 12 m period.
fn dye_line(form: Form, a: f64, b: f64, u: f64) -> f64 {
    let line = match form {
        Form::Quarter { width, .. } => 0.5 * (0.5 * width - b.abs()),
        Form::Hip { .. } => 0.75 * u,
        Form::Pipe { .. } | Form::Bowl { .. } => return a,
    };
    line.clamp(-5., 5.)
}

/// Puts the net on the snow, hangs a skirt on its edge and joins it up.
fn weave(hill: &Hill, s: &Shape, net: &[Vec<(f64, f64, f64)>]) -> Woven {
    let (down, across) = (net.len(), net[0].len());
    let point = |(a, b, u): (f64, f64, f64)| {
        let (x, z) = s.world(a, b);
        let snow = hill.surface(x, z);
        let look = hill.appearance(x, z);
        let n = snow.normal();
        let to_lip = s.curve.lip_s - s.curve.along(u);
        let tall = finish(s, a, b, u);
        let weigh = |k: usize| std::array::from_fn(|i| (look.weights[k + i] * 255. + 0.5) as u8);
        let point = Point {
            at: [x as f32, snow.height as f32, z as f32, to_lip as f32],
            normal: [
                n.x as f32,
                n.y as f32,
                n.z as f32,
                dye_line(s.plan.form, a, b, u) as f32,
            ],
            a: weigh(0),
            b: weigh(4),
            more: [look.grain_mm, tall as f32, 0.],
        };
        (point, DVec3::new(x, snow.height, z))
    };
    let row = |j: usize| net[j].iter().map(|p| point(*p)).collect::<Vec<_>>();
    let (mut points, places): (Vec<_>, Vec<_>) = each(0..down, row).concat().into_iter().unzip();
    let mut hung = vec![];
    let mut index = Vec::new();
    // Which way round a triangle has to go to face up.
    let at = |p: &Point| DVec3::new(p.at[0].into(), p.at[1].into(), p.at[2].into());
    let quad = |points: &[Point], index: &mut Vec<u32>, q: [u32; 4]| {
        for t in [[q[0], q[1], q[2]], [q[2], q[1], q[3]]] {
            let [a, b, c] = t.map(|i| at(&points[i as usize]));
            let out = t.iter().fold(DVec3::ZERO, |sum, i| {
                let n = points[*i as usize].normal;
                sum + DVec3::new(n[0].into(), n[1].into(), n[2].into())
            });
            let facing = (b - a).cross(c - a);
            if facing.length_squared() < 1e-12 {
                continue;
            }
            index.extend(if facing.dot(out) > 0. {
                t
            } else {
                [t[0], t[2], t[1]]
            });
        }
    };
    for j in 0..down as u32 - 1 {
        for i in 0..across as u32 - 1 {
            let k = j * across as u32 + i;
            quad(
                &points,
                &mut index,
                [k, k + 1, k + across as u32, k + across as u32 + 1],
            );
        }
    }
    // The edge, all the way round, and the same again farther down.
    let row = |j: usize| (0..across).map(move |i| j * across + i);
    let column = |i: usize| (0..down).map(move |j| j * across + i);
    for (edge, inner) in [
        (row(0).collect::<Vec<_>>(), across as isize),
        (row(down - 1).collect(), -(across as isize)),
        (column(0).collect(), 1),
        (column(across - 1).collect(), -1),
    ] {
        let first = points.len() as u32;
        for &k in &edge {
            let mut p = points[k];
            // Lit like the snow it hangs from, but facing outward for culling.
            let from = at(&points[(k as isize + inner) as usize]);
            let out = (at(&p) - from).with_y(0.).normalize_or(DVec3::Z);
            p.normal[..3].copy_from_slice(&out.as_vec3().to_array());
            points.push(p);
            p.at[1] -= SKIRT as f32;
            points.push(p);
            hung.extend([k as u32; 2]);
        }
        for i in 0..edge.len() as u32 - 1 {
            let k = first + 2 * i;
            quad(&points, &mut index, [k, k + 1, k + 2, k + 3]);
        }
        // Now that they are joined up, light them like their neighbours.
        for (i, &k) in edge.iter().enumerate() {
            for j in 0..2 {
                points[first as usize + 2 * i + j].normal = points[k].normal;
            }
        }
    }
    let ((x, z), reach) = s.circle();
    Woven {
        points,
        index,
        middle: DVec2::new(x, z),
        reach,
        places,
        hung,
        high: s.plan.wall.height,
    }
}

#[test]
fn short_faces_mark_both_shoulders_instead_of_repeating_cross_lines() {
    let wall = Form::Quarter {
        width: 17.,
        floor: 14.,
    };
    let hip = Form::Hip {
        angle: 22.,
        length: 15.,
        nose: 2.5,
    };
    for a in [-12., 0., 3., 12.] {
        for b in [-8.5, 8.5] {
            assert_eq!(dye_line(wall, a, b, a), 0.);
            assert_eq!(dye_line(hip, a, b, 0.), 0.);
        }
        assert!(dye_line(wall, a, 0., a) > 0.);
        assert!((-6.0..0.).contains(&dye_line(wall, a, 33., a)));
        assert!(dye_line(hip, a, 0., 1.) > 0.);
        assert!(dye_line(hip, a, 0., -1.) < 0.);
        assert_eq!(
            dye_line(
                Form::Bowl {
                    floor: 10.,
                    open: (45., 46.)
                },
                a,
                0.,
                0.
            ),
            a
        );
    }
}

#[test]
fn pipe_finish_reaches_plain_snow_on_both_decks() {
    let plan = ron::from_str(
        r#"(name:"pipe",at:(0,0,0),bearing:180,pitch:16.7,
        form:Pipe(floor:5.2,length:269),wall:(height:6.7,radius:6.6,steep:82),
        deck:9,ends:(24,26))"#,
    )
    .unwrap();
    let pipe = Shape::new(plan).unwrap();
    let rows = net(&pipe);
    let row = &rows[rows.len() / 2];
    let mut partial = [false; 2];
    for &(a, b, u) in row {
        let value = finish(&pipe, a, b, u);
        if u <= pipe.curve.top_u {
            assert_eq!(value, pipe.stands(a, b));
        } else if value > 0.02 && value < 0.62 {
            partial[usize::from(b > 0.)] = true;
        }
    }
    assert_eq!(partial, [true, true]);
    for &(a, b, u) in [&row[0], row.last().unwrap()] {
        assert_eq!(finish(&pipe, a, b, u), 0.);
    }
}
