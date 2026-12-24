//! Draws the race courses of a place: poles and panels that lean as the game bends
//! them, the start, the finish and the fence around it. They share the pipelines
//! and the instance layout of `objects.rs`.
use crate::{
    mesh::{PropMesh, PropVertex},
    objects::Mesh,
    rails::{Colour, Kit},
    render::*,
    ride::Ride,
};
use firn_sim::terrain::Terrain;
use firn_world::World;
use firn_world::course::Course;
use firn_world::course::poles::{Pole, Poles};
use glam::{DVec2, DVec3, Vec3, Vec4};
use std::f64::consts::TAU;
use wgpu::*;

/// Farthest a pole is drawn, m.
const FAR: f64 = 420.;
const SIDES: usize = 6;

const RED: Colour = [0.80, 0.012, 0.015, 2.10];
const BLUE: Colour = [0.008, 0.075, 0.62, 2.10];
const WHITE: Colour = [0.80, 0.82, 0.84, 2.05];
const HINGE: Colour = [0.02, 0.02, 0.025, 2.1];
const POST: Colour = [0.11, 0.12, 0.15, 2.2];
const NET: Colour = [0.86, 0.17, 0.02, 2.02];
const WOOD: Colour = [0.40, 0.235, 0.115, 0.];

fn paint(red: bool) -> Colour {
    if red { RED } else { BLUE }
}

/// A round bar from `a` to `b`.
fn tube(kit: &mut Kit, a: DVec3, b: DVec3, r: f64, color: Colour) {
    let along = (b - a).normalize_or(DVec3::Y);
    let left = along.cross(DVec3::Z).normalize_or(DVec3::X);
    let ahead = left.cross(along);
    let ring = |i: usize| {
        let a = i as f64 / SIDES as f64 * TAU;
        left * a.cos() + ahead * a.sin()
    };
    for i in 0..SIDES {
        let (m, n) = (ring(i), ring(i + 1));
        let p = [a + m * r, b + m * r, a + n * r, b + n * r].map(|p| kit.place(p));
        kit.quad(p, [m, m, n, n].map(|n| n.as_vec3()), color);
    }
}

/// A flat piece of cloth or board, seen from both sides.
fn sheet(kit: &mut Kit, corners: [DVec3; 4], color: Colour) {
    let [a, b, c, _] = corners;
    let n = (b - a).cross(c - a).normalize_or(DVec3::Y).as_vec3();
    let p = corners.map(|p| kit.place(p));
    kit.quad(p, [n; 4], color);
    let back = [p[2], p[3], p[0], p[1]].map(|q| q - n * 0.004);
    kit.quad(back, [-n; 4], color);
}

/// One pole or panel, always with the same number of corners. `eye` keeps a thin
/// pole wide enough to be seen from afar.
fn pole(kit: &mut Kit, pole: &Pole, eye: DVec3) {
    let far = pole.foot.distance(eye);
    let color = paint(pole.red);
    // The pole to turn around is the thick one.
    let [thin, wide] = if pole.inner {
        [0.024, 0.0019]
    } else {
        [0.016, 0.0010]
    };
    let r = (wide * far).max(thin);
    let half = DVec3::new(pole.half.x, 0., pole.half.y);
    for side in [-1., 1.] {
        let out = half * side;
        let knee = pole.at(0.13) + out;
        tube(kit, pole.foot + out - DVec3::Y * 0.1, knee, r * 1.35, HINGE);
        tube(kit, knee, pole.at(pole.height) + out, r, color);
        if pole.half == DVec2::ZERO {
            break;
        }
    }
    if pole.half != DVec2::ZERO {
        // Three strips, so that it reads as a race panel and not as a sign.
        for (low, high, color) in [
            (0.92, 1.12, color),
            (1.12, 1.30, WHITE),
            (1.30, 1.66, color),
        ] {
            let [a, b] = [low, high].map(|up| pole.at(up));
            sheet(kit, [a - half, a + half, b - half, b + half], color);
        }
    }
}

/// Where things stand beside a course: metres down, to the left, and up.
struct Site<'a> {
    world: &'a World,
    course: &'a Course,
}

impl Site<'_> {
    fn at(&self, s: f64, u: f64, up: f64) -> DVec3 {
        let (x, z) = self.course.way.at(s, u);
        DVec3::new(x, self.world.height(x, z) + up, z)
    }
    /// A board across the course on posts, in squares of two colours.
    fn banner(&self, kit: &mut Kit, s: f64, half: f64, (low, high): (f64, f64), n: usize) {
        let top = self.at(s, half, 0.).y.max(self.at(s, -half, 0.).y);
        let corner = |u: f64, up: f64| {
            let p = self.at(s, u, 0.);
            DVec3::new(p.x, top + up, p.z)
        };
        let colors = match n {
            0 => [BLUE, BLUE],
            _ => [HINGE, WHITE],
        };
        let (rows, n) = if n == 0 { (1, 1) } else { (3, n) };
        for j in 0..rows {
            for i in 0..n {
                let u = |i: usize| half - 2. * half * i as f64 / n as f64;
                let y = |j: usize| low + (high - low) * j as f64 / rows as f64;
                let [a, b, c, d] = [
                    corner(u(i), y(j)),
                    corner(u(i + 1), y(j)),
                    corner(u(i), y(j + 1)),
                    corner(u(i + 1), y(j + 1)),
                ];
                sheet(kit, [a, b, c, d], colors[(i + j) % 2]);
            }
        }
    }
    fn start(&self, kit: &mut Kit) {
        let s = self.course.start;
        let half = 1.7;
        for side in [-1., 1.] {
            let u = side * half;
            let (foot, top) = (self.at(s, u, -0.4), self.at(s, u, 3.3));
            tube(kit, foot, top, 0.07, WOOD);
            // Rails to push off from, back to where the skier stands.
            for back in [2., 4., 6.] {
                let s = s - back;
                tube(kit, self.at(s, u, -0.4), self.at(s, u, 1.0), 0.05, WOOD);
            }
            tube(
                kit,
                self.at(s, u, 0.95),
                self.at(s - 6., u, 0.95),
                0.04,
                WOOD,
            );
            // The wand that starts the clock.
            tube(
                kit,
                self.at(s, side * 1.2, 0.42),
                self.at(s, side * 0.55, 0.42),
                0.012,
                RED,
            );
            tube(
                kit,
                self.at(s, side * 1.2, -0.3),
                self.at(s, side * 1.2, 0.6),
                0.05,
                POST,
            );
        }
        self.banner(kit, s, half + 0.3, (2.75, 3.4), 0);
    }
    /// Low nets along both edges of the piste.
    fn nets(&self, kit: &mut Kit) {
        let half = self.course.plan.half + 4.;
        let (from, to) = (self.course.start + 8., self.course.finish - 4.);
        let n = ((to - from) / 9.).round() as usize;
        for side in [-1., 1.] {
            let at = |i: usize, up: f64| {
                let s = from + (to - from) * i as f64 / n as f64;
                self.at(s, side * half, up)
            };
            for i in 0..=n {
                tube(kit, at(i, -0.3), at(i, 1.15), 0.025, POST);
                if i == n {
                    break;
                }
                for (low, high) in [(0.12, 0.17), (0.4, 0.44), (0.68, 0.72), (0.96, 1.06)] {
                    let corners = [at(i, low), at(i + 1, low), at(i, high), at(i + 1, high)];
                    sheet(kit, corners, NET);
                }
            }
        }
    }
    fn finish(&self, kit: &mut Kit) {
        let s = self.course.finish;
        let half = 7.5;
        for side in [-1., 1.] {
            let u = side * half;
            let color = paint(side > 0.);
            tube(kit, self.at(s, u, -0.5), self.at(s, u, 5.6), 0.32, color);
        }
        self.banner(kit, s, half, (4.3, 5.5), 24);
        // A fence around the run-out: open to the course, closed at the end.
        let half = self.course.plan.half + 5.;
        let end = s + 64.;
        let mut path: Vec<(f64, f64)> = Vec::new();
        let steps = 14;
        path.extend((0..=steps).map(|i| (s + 6. + (end - s - 6.) * i as f64 / 14., half)));
        path.extend((1..8).map(|i| (end, half - 2. * half * f64::from(i) / 8.)));
        path.extend(
            (0..=steps)
                .rev()
                .map(|i| (s + 6. + (end - s - 6.) * i as f64 / 14., -half)),
        );
        for (i, pair) in path.windows(2).enumerate() {
            let [(s, u), (t, v)] = [pair[0], pair[1]];
            tube(kit, self.at(s, u, -0.3), self.at(s, u, 1.15), 0.035, POST);
            let color = match i % 4 {
                0 => RED,
                2 => BLUE,
                _ => WHITE,
            };
            sheet(
                kit,
                [
                    self.at(s, u, 0.12),
                    self.at(t, v, 0.12),
                    self.at(s, u, 1.05),
                    self.at(t, v, 1.05),
                ],
                color,
            );
        }
    }
}

#[derive(Default)]
pub struct Gates {
    ground: u64,
    home: DVec3,
    /// Poles as they lean now. The game sets this every frame.
    pub poles: Vec<Pole>,
    fixed: Option<Mesh>,
    /// Corners of the poles, written every frame, and how they are joined.
    moving: Option<(Buffer, Buffer, u32)>,
    instance: Option<Buffer>,
    near: bool,
}

impl Gates {
    /// Takes over the courses of the hill about to be drawn.
    pub fn place(&mut self, d: &Device, ride: &Ride) {
        if self.ground == ride.ground() {
            return;
        }
        *self = Self {
            ground: ride.ground(),
            ..Self::default()
        };
        let Some(world) = ride.hill.world() else {
            return;
        };
        let courses = &world.mountain().courses;
        let Some(first) = courses.first() else {
            return;
        };
        let (x, z) = first.way.at(0., 0.);
        self.home = DVec3::new(x, world.height(x, z), z);
        self.poles = Poles::new(world).all;
        let mut kit = Kit::new(self.home);
        for course in courses {
            let site = Site { world, course };
            site.start(&mut kit);
            site.nets(&mut kit);
            site.finish(&mut kit);
        }
        self.fixed = Some(Mesh::new(d, &kit.mesh.vertices, &kit.mesh.indices));
        let m = self.shape(self.home);
        let size = m.vertices.len() * size_of::<PropVertex>();
        let indices = buffer(d, m.indices.len() * 4, BufferUsages::INDEX);
        let vertices = buffer(d, size, BufferUsages::VERTEX);
        self.moving = Some((vertices, indices, m.indices.len() as u32));
        self.instance = Some(buffer(d, 48, BufferUsages::VERTEX));
    }

    fn shape(&self, eye: DVec3) -> PropMesh {
        let mut kit = Kit::new(self.home);
        for p in &self.poles {
            pole(&mut kit, p, eye);
        }
        kit.mesh
    }

    pub fn update(&mut self, q: &Queue, eye: DVec3) {
        let Some((vertices, indices, count)) = &self.moving else {
            return;
        };
        let near = |p: &Pole| p.foot.distance_squared(eye) < FAR * FAR;
        self.near = self.poles.iter().any(near);
        if !self.near {
            return;
        }
        let m = self.shape(eye);
        if m.indices.len() as u32 != *count {
            return;
        }
        q.write_buffer(vertices, 0, bytemuck::cast_slice(&m.vertices));
        q.write_buffer(indices, 0, bytemuck::cast_slice(&m.indices));
        let p: Vec3 = (self.home - eye).as_vec3();
        let own = [
            p.extend(1.),
            Vec4::new(1., 0., 0., 1.),
            Vec4::new(-1., 0., 0., 0.),
        ];
        if let Some(instance) = &self.instance {
            q.write_buffer(instance, 0, bytemuck::cast_slice(&own));
        }
    }

    pub fn draw(&self, p: &mut RenderPass) {
        let (Some((vertices, indices, count)), Some(instance), true) =
            (&self.moving, &self.instance, self.near)
        else {
            return;
        };
        p.set_vertex_buffer(1, instance.slice(..));
        if let Some(fixed) = &self.fixed {
            fixed.draw(p, 0..1);
        }
        p.set_vertex_buffer(0, vertices.slice(..));
        p.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..*count, 0, 0..1);
    }
}
