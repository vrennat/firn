//! The heap of loose snow behind the finish of an Expedition leg, the hole that the
//! skier leaves in it, and the cloud they throw up. The heap itself is
//! `firn_sim::heap`.

use super::SNOW;
use crate::{
    mesh::{PropMat, PropVertex},
    spray::{Burst, Matter},
};
use firn_sim::{
    heap::Heap,
    snapshot::{SkierMode, Snapshot},
    snow::{Parcel, Thrown},
    terrain::Terrain,
};
use glam::{DVec3, Vec3};
use wgpu::{util::DeviceExt, *};

/// Cells along each side of the mesh, and their size, m.
const CELLS: usize = 56;
const CELL: f64 = 2. * Heap::REACH / CELLS as f64;
/// How far apart the steps of the hole are, m, and how steep its walls stand.
const STEP: f64 = 0.2;
const WALL: f64 = 1.7;
/// Seconds between two throws of the cloud, and the slowest that throws any, m/s.
const CLOUD: (f64, f64) = (0.03, 1.5);

/// Somebody went through here.
#[derive(Clone, Copy, Debug)]
struct Cut {
    /// The bottom of the hole.
    at: DVec3,
    half_width: f64,
    time: f64,
}

/// The way of the skier through the heap. A replay shows it as it was at its time.
#[derive(Default)]
struct Hole(Vec<Cut>);

impl Hole {
    fn follow(&mut self, heap: &Heap, s: &Snapshot) {
        // A new try at the same leg starts on a whole heap.
        if self.0.last().is_some_and(|c| s.time < c.time) {
            self.0.clear();
        }
        let down = s.mode == SkierMode::Crashed;
        let at = if down {
            s.com - DVec3::Y * 0.35
        } else {
            (s.boots[0].p + s.boots[1].p) * 0.5
        };
        let far = self.0.last().is_none_or(|c| c.at.distance(at) > STEP);
        if far && heap.depth(at.x, at.z) > 0. {
            self.0.push(Cut {
                at,
                half_width: if down { 0.8 } else { 0.4 },
                time: s.time,
            });
        }
    }

    fn by(&self, time: f64) -> &[Cut] {
        &self.0[..self.0.partition_point(|c| c.time <= time)]
    }
}

/// How high the snow stands after `cuts`, if it stood at `top`.
fn left(cuts: &[Cut], x: f64, z: f64, top: f64) -> f64 {
    // Loose snow breaks off in lumps and trickles back to the bottom.
    let rough = (x * 5.3 + z * 1.9).sin() * (z * 4.7 - x * 2.3).sin()
        + 0.5 * (x * 9.1 - z * 7.7).sin() * (x * 3.1 + z * 10.3).sin();
    cuts.iter().fold(top, |top, c| {
        let out = (x - c.at.x).hypot(z - c.at.z) - c.half_width + 0.07 * rough;
        let wall = WALL * 0.5 * (out + (out * out + 0.16).sqrt());
        top.min(c.at.y + wall + 0.03 * rough)
    })
}

fn shape(heap: &Heap, home: DVec3, ground: &[f64], cuts: &[Cut]) -> Vec<PropVertex> {
    let side = CELLS + 1;
    let at = |i: usize, k: usize| {
        let on = |i: usize| i as f64 * CELL - Heap::REACH;
        (heap.at.x + on(i), heap.at.y + on(k))
    };
    let mut ao = Vec::with_capacity(side * side);
    let mut high = Vec::with_capacity(side * side);
    for k in 0..side {
        for i in 0..side {
            let (x, z) = at(i, k);
            let snow = ground[k * side + i];
            let thick = heap.depth(x, z);
            // Snow that was tipped out in loads is not smooth.
            let lumps = (x * 2.1 + z * 0.7).sin() * (z * 1.7 - x * 0.9).sin();
            let whole = snow + thick * (1. + 0.05 * lumps);
            let y = left(cuts, x, z, whole).max(snow);
            ao.push(1. - 0.3 * ((whole - y) / Heap::HIGH).clamp(0., 1.) as f32);
            // The rim ends below the snow around it.
            high.push(y - 0.06 * (1. - (thick / 0.1).min(1.)));
        }
    }
    let y = |i: usize, k: usize| high[k * side + i];
    let mut out = Vec::with_capacity(side * side);
    for k in 0..side {
        for i in 0..side {
            let (x, z) = at(i, k);
            let (w, e) = (i.saturating_sub(1), (i + 1).min(CELLS));
            let (n, s) = (k.saturating_sub(1), (k + 1).min(CELLS));
            let normal = DVec3::new(
                (y(w, k) - y(e, k)) / ((e - w) as f64 * CELL),
                1.,
                (y(i, n) - y(i, s)) / ((s - n) as f64 * CELL),
            );
            out.push(PropVertex::new(
                (DVec3::new(x, y(i, k), z) - home).as_vec3().to_array(),
                normal.as_vec3().normalize_or(Vec3::Y).to_array(),
                SNOW,
                [0., 0.],
                ao[k * side + i],
                0.,
                PropMat::Snow,
                0.,
            ));
        }
    }
    out
}

fn faces() -> Vec<u32> {
    let side = CELLS as u32 + 1;
    (0..side - 1)
        .flat_map(|k| (0..side - 1).map(move |i| k * side + i))
        .flat_map(|a| [a, a + side, a + 1, a + 1, a + side, a + side + 1])
        .collect()
}

pub(super) struct Pile {
    heap: Heap,
    home: DVec3,
    ground: Vec<f64>,
    hole: Hole,
    /// How much of the hole the mesh has.
    shown: usize,
    thrown: f64,
    vertices: Buffer,
    indices: Buffer,
}

impl Pile {
    pub(super) fn new(d: &Device, heap: Heap, home: DVec3, hill: &dyn Terrain) -> Self {
        let on = |i: usize| i as f64 * CELL - Heap::REACH;
        let ground: Vec<f64> = (0..=CELLS)
            .flat_map(|k| (0..=CELLS).map(move |i| (i, k)))
            .map(|(i, k)| hill.height(heap.at.x + on(i), heap.at.y + on(k)))
            .collect();
        let vertices = d.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&shape(&heap, home, &ground, &[])),
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        });
        let indices = d.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&faces()),
            usage: BufferUsages::INDEX,
        });
        Self {
            heap,
            home,
            ground,
            hole: Hole::default(),
            shown: 0,
            thrown: f64::NEG_INFINITY,
            vertices,
            indices,
        }
    }

    /// Opens the hole as far as the skier has come, and returns the snow they throw.
    pub(super) fn follow(&mut self, q: &Queue, s: &Snapshot, live: bool) -> Vec<Burst> {
        if live {
            self.hole.follow(&self.heap, s);
        }
        let cuts = self.hole.by(s.time);
        if cuts.len() != self.shown {
            self.shown = cuts.len();
            let mesh = shape(&self.heap, self.home, &self.ground, cuts);
            q.write_buffer(&self.vertices, 0, bytemuck::cast_slice(&mesh));
        }
        if s.time < self.thrown {
            self.thrown = f64::NEG_INFINITY;
        }
        if s.time < self.thrown + CLOUD.0 {
            return Vec::new();
        }
        let cloud = cloud(&self.heap, s);
        if !cloud.is_empty() {
            self.thrown = s.time;
        }
        cloud
    }

    pub(super) fn draw(&self, p: &mut RenderPass) {
        p.set_vertex_buffer(0, self.vertices.slice(..));
        p.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..(CELLS * CELLS * 6) as u32, 0, 0..1);
    }
}

/// Loose snow thrown ahead and to both sides of somebody who ploughs through the heap.
fn cloud(heap: &Heap, s: &Snapshot) -> Vec<Burst> {
    let speed = s.velocity.length();
    let thick = heap.depth(s.com.x, s.com.z);
    if speed < CLOUD.1 || thick < 0.3 {
        return Vec::new();
    }
    let ahead = s.velocity.with_y(0.).normalize_or_zero();
    let left = DVec3::Y.cross(ahead);
    let full = (thick / 1.5).min(1.) * (speed / 12.).min(1.5);
    [-1., -0.6, -0.2, 0.2, 0.6, 1.]
        .map(|side: f64| {
            let middle = s.com + left * (0.5 * side) + ahead * (0.5 - 0.3 * side.abs());
            let edge = [-0.25, 0.25].map(|out| middle + left * out);
            let velocity = s.velocity * (0.5 - 0.15 * side.abs())
                + left * (side * 0.22 * speed)
                + DVec3::Y * (1.5 + 0.28 * speed).min(6.);
            Burst {
                time: s.time,
                thrown: Thrown {
                    parcel: Parcel {
                        position: middle,
                        velocity,
                        mass: full,
                        density: 120.,
                        age: 0.,
                    },
                    edge,
                    previous_edge: edge,
                    span: CLOUD.0,
                },
                spread: 0.2 * speed,
                impact: true,
                fresh: 1.,
                matter: Matter::Heap,
            }
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    const HEAP: Heap = Heap {
        at: DVec2::ZERO,
        way: DVec2::Y,
    };

    fn at(z: f64, time: f64) -> Snapshot {
        Snapshot {
            time,
            mode: SkierMode::Crashed,
            com: DVec3::new(0., 0.5, z),
            velocity: DVec3::Z * 8.,
            ..Snapshot::default()
        }
    }

    #[test]
    fn the_hole_opens_behind_the_skier_and_a_replay_has_it_as_it_was() {
        let mut hole = Hole::default();
        for i in 0..40 {
            hole.follow(&HEAP, &at(-8. + 0.2 * f64::from(i), 0.02 * f64::from(i)));
        }
        let top = |time, x, z| left(hole.by(time), x, z, Heap::HIGH);
        assert!(top(1., 0., -2.) < 0.3, "the skier is buried");
        assert_eq!(top(0.1, 0., -2.), Heap::HIGH);
        assert_eq!(top(1., 3., -2.), Heap::HIGH, "the sides stand");
        hole.follow(&HEAP, &at(-30., 0.));
        assert!(hole.0.is_empty());
    }

    #[test]
    fn its_mesh_ends_below_the_snow_and_faces_up() {
        let ground = vec![0.; (CELLS + 1) * (CELLS + 1)];
        let mesh = shape(&HEAP, DVec3::ZERO, &ground, &[]);
        let p = |i: u32| Vec3::from(mesh[i as usize].position);
        for f in faces().chunks(3) {
            assert!((p(f[1]) - p(f[0])).cross(p(f[2]) - p(f[0])).y > 0.);
        }
        for i in 0..=CELLS {
            assert!(mesh[i].position[1] < -0.05);
        }
    }

    #[test]
    fn only_a_moving_body_in_the_heap_throws_snow() {
        assert!(!cloud(&HEAP, &at(0., 1.)).is_empty());
        assert!(cloud(&HEAP, &at(-9., 1.)).is_empty());
        let mut still = at(0., 1.);
        still.velocity = DVec3::ZERO;
        assert!(cloud(&HEAP, &still).is_empty());
    }
}
