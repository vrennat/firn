//! Faceted mountain props.
mod built;
mod kit;
mod plants;
mod stone;
use crate::mesh::*;
use firn_sim::math::Pcg32;
use firn_world::scenery::Model;
use glam::Vec3;
pub const RADII: [f32; 3] = [0.117, 0.145, 0.093];
fn tri(m: &mut PropMesh, a: Vec3, b: Vec3, c: Vec3, color: [f32; 4]) {
    let normal = (b - a).cross(c - a).normalize_or_zero().to_array();
    for v in [a, b, c] {
        m.indices.push(m.vertices.len() as u32);
        m.vertices.push(PropVertex {
            position: v.to_array(),
            normal,
            color,
        });
    }
}
fn ring(m: &mut PropMesh, seed: u64, n: usize, low: [f32; 2], high: [f32; 2], color: [f32; 4]) {
    let mut rng = Pcg32::new(seed, 457);
    let mut points = vec![];
    for i in 0..n {
        let a = i as f32 * std::f32::consts::TAU / n as f32 + seed as f32;
        let dir = Vec3::new(a.cos(), 0., a.sin()) * rng.range(0.85, 1.14) as f32;
        let v = |h: [f32; 2]| dir * h[0] + Vec3::Y * (h[1] + h[0] * (a * 3.1).sin() * 0.21);
        points.push([v(low), v(high)]);
    }
    for i in 0..n {
        let [a, b] = points[i];
        let [c, d] = points[(i + 1) % n];
        tri(m, a, b, c, color);
        if high[0] > 0. {
            tri(m, b, d, c, color);
        }
    }
}
// Closed branch sections. The last two bend down with the snow load,
// sharing their lower silhouette with the exposed needles.
fn bough(
    m: &mut PropMesh,
    dir: Vec3,
    y: f32,
    r: f32,
    width: f32,
    ice: [f32; 4],
    pine: [f32; 4],
    bare: bool,
) {
    let side = Vec3::Y.cross(dir);
    let row = |t: f32, scale: f32| {
        let center = r * dir * t + Vec3::Y * (y + r * (0.24 - 0.15 * t - 0.29 * t * t));
        let w = width * scale;
        let h = (r * 0.117 + 0.005) * scale;
        [
            (-1., 0.),
            (-0.68, 0.62),
            (0., 1.),
            (0.68, 0.62),
            (1., 0.),
            (0.65, -0.62),
            (0., -1.1),
            (-0.65, -0.62),
        ]
        .map(|(u, v)| center + side * (u * w) + Vec3::Y * (v * h))
    };
    let mut prev = row(-0.09, 0.);
    for (t, k) in [(0.42, 1.), (0.8, 0.62), (0.91, 0.51), (1., 0.)] {
        let curr = row(t, k);
        for j in 0..8 {
            let i = (j + 1) % 8;
            let color = if j < 4 && !bare && (t < 0.9 || j == 1 || j == 2) {
                ice
            } else {
                pine
            };
            if t != 0.42 {
                tri(m, prev[j], curr[j], prev[i], color);
            }
            if t != 1. {
                tri(m, prev[i], curr[j], curr[i], color);
            }
        }
        prev = curr;
    }
}
pub fn prop(shape: usize, lod: usize) -> PropMesh {
    let mut m = PropMesh::default();
    let n = [10, 7, 5, 4][lod];
    let seed = shape as u64 * 13;
    let ice = [0.84, 0.94, 1., 1.];
    let pine = [0.008, 0.083, 0.063, 0.0];
    let stone = [0.083, 0.095, 0.16, 0.];
    if shape >= 3 {
        let h = [0.72, 1.35, 0.96][shape - 3];
        ring(&mut m, seed, n, [1., -1.], [0.85, h * 0.53], stone);
        ring(&mut m, seed, n, [0.89, h * 0.46], [0.55, h * 0.91], ice);
        ring(&mut m, seed, n, [0.55, h * 0.91], [0., h], ice);
    } else {
        let width = RADII[shape];
        if lod == 3 {
            use crate::impostors::{HEIGHT, WIDTH};
            let x = Vec3::X * WIDTH * 0.5;
            let base = Vec3::Y * (-0.1);
            let top = base + Vec3::Y * HEIGHT;
            tri(&mut m, base - x, base + x, top - x, pine);
            tri(&mut m, top - x, base + x, top + x, pine);
        } else {
            ring(
                &mut m,
                seed,
                6,
                [0.015, -0.13],
                [0.003, 0.985],
                [0.13, 0.06, 0.045, 0.],
            );
            // Use exactly the same whorls and broken twigs at each LOD.
            // Simplify the cross section, never the outline of the crown.
            let layers = [17, 15, 19][shape];
            let mut rng = Pcg32::new(seed, 85);
            for i in 0..layers {
                let t = i as f32 / layers as f32;
                let y = 0.13 + t * 0.845;
                let r = width
                    * (1. - 0.87 * t.powf([1.18, 0.89, 1.67][shape]))
                    * rng.range(0.85, 1.10) as f32;
                let count = 8 - i / 5;
                for j in 0..count {
                    let phi = j as f32 * std::f32::consts::TAU / count as f32
                        + i as f32 * 2.4
                        + rng.range(-0.18, 0.18) as f32;
                    let dir = Vec3::new(phi.cos(), 0., phi.sin());
                    let y = y + r * rng.range(-0.23, 0.23) as f32;
                    let r = r * rng.range(0.74, 1.13) as f32;
                    let w = r * rng.range(0.21, 0.35) as f32;
                    let bare = rng.unit() < 0.21;
                    if lod == 0 {
                        bough(&mut m, dir, y, r, w, ice, pine, bare);
                        // Drooping lateral shoots leave a notched fringe below the cap.
                        for sign in [-1., 1.] {
                            let side = dir.cross(Vec3::Y) * sign;
                            let root = Vec3::Y * y + dir * r * 0.32;
                            let tip = root + dir * r * 0.4 + side * w * 1.31 - Vec3::Y * r * 0.32;
                            let shoulder = root + side * w + dir * r * 0.16;
                            let end = root + dir * r * 0.52;
                            tri(&mut m, root, tip, shoulder, pine);
                            tri(&mut m, shoulder, tip, end, pine);
                        }
                    } else {
                        let side = dir.cross(Vec3::Y) * w;
                        let root = Vec3::Y * (y + 0.29 * r);
                        let mid = Vec3::Y * y + dir * r * 0.52;
                        let tip = Vec3::Y * (y - 0.21 * r) + dir * r;
                        let cap = if bare { pine } else { ice };
                        tri(&mut m, root, mid + side, tip, cap);
                        tri(&mut m, root, tip, mid - side, cap);
                        let low = mid - Vec3::Y * (r * 0.22);
                        tri(&mut m, mid + side, low, tip, pine);
                        tri(&mut m, mid - side, tip, low, pine);
                    }
                }
                ring(
                    &mut m,
                    seed + i as u64,
                    n,
                    [r * 0.46, y - r * 0.08],
                    [0., (y + 0.112).min(1.)],
                    pine,
                );
            }
            ring(&mut m, seed, 5, [0.009, 0.94], [0., 1.], ice);
        }
    }
    m
}

/// How many different meshes a model has.
pub fn shapes(model: Model) -> usize {
    use Model::*;
    match model {
        // Drawn with the forest.
        Fir | Sapling => 0,
        Crag | Lava | Fin | Needle | Chalk | Bush | Snag | Birch | Dwarf | Lumps => 3,
        OldPine | Icefall | Serac | Chalet => 2,
        _ => 1,
    }
}
/// How far off each coarser mesh takes over, m for a model of size 1.
pub fn edges(model: Model) -> &'static [f32] {
    use Model::*;
    match model {
        Birch => &[5., 16., 30.],
        Crag | Lava => &[30.],
        Dwarf => &[45.],
        Bush => &[60.],
        Snag | OldPine => &[14.],
        _ => &[],
    }
}
/// A mesh of a piece of scenery. `lod` counts from the finest.
pub fn scenery(model: Model, shape: usize, lod: usize) -> PropMesh {
    use Model::*;
    let mut kit = kit::Kit::new(model as u64 * 31 + shape as u64);
    let k = &mut kit;
    match model {
        Fir | Sapling => {}
        Dwarf => plants::dwarf(k, lod),
        Bush => plants::bush(k, lod),
        Straw => plants::straw(k),
        Snag => plants::snag(k, lod),
        OldPine => plants::old_pine(k, lod),
        Birch => plants::birch(k, lod),
        Log => plants::log(k),
        Stump => plants::stump(k),
        Crag => stone::crag(k, false, lod),
        Lava => stone::crag(k, true, lod),
        Fin => stone::fin(k),
        Needle => stone::needle(k, false),
        Chalk => stone::needle(k, true),
        Icefall => stone::icefall(k),
        Serac => stone::serac(k),
        Lumps => stone::lumps(k),
        Hut => built::hut(k, false),
        RimeHut => built::hut(k, true),
        Refuge => built::refuge(k),
        Barn => built::barn(k),
        Chalet => built::chalet(k, [kit::TIMBER, kit::PLANK][shape % 2]),
        Church => built::church(k),
        Bell => built::bell(k),
        Mast => built::mast(k),
        Cairn => stone::cairn(k),
        Cross => built::cross(k),
        Sign => built::sign(k),
        Pole => built::pole(k),
        Lantern => built::lantern(k),
        PaperLantern => built::paper_lantern(k),
        SnowBridge => built::snow_bridge(k),
        SlatFence => built::slat_fence(k),
        Footbridge => built::footbridge(k),
        Station => built::station(k),
        Pylon => built::pylon(k),
        Chair => built::chair(k),
        FallenChair => built::fallen_chair(k),
        GondolaTower => built::gondola_tower(k),
        Cabin => built::cabin(k),
    }
    kit.mesh
}
/// The ropes of a lift, from its lowest post.
pub fn cable(rope: &firn_world::scenery::Rope, start: glam::DVec3) -> PropMesh {
    let mut m = PropMesh::default();
    let along = rope.along();
    let side = glam::DVec3::new(-along.y, 0., along.x);
    let long = rope.length();
    let steps = (long / 11.).ceil() as usize;
    const N: u32 = 4;
    for s in [-1., 1.] {
        let first = m.vertices.len() as u32;
        for k in 0..=steps {
            let at = |k: f64| rope.point((k / steps as f64 * long).clamp(0., long));
            let p = at(k as f64) + side * s * rope.gauge() - start;
            for i in 0..N {
                let a = f64::from(i) * std::f64::consts::TAU / f64::from(N);
                let normal = side * a.cos() + glam::DVec3::Y * a.sin();
                m.vertices.push(PropVertex {
                    position: (p + normal * 0.03).as_vec3().to_array(),
                    normal: normal.as_vec3().to_array(),
                    color: [0.03, 0.032, 0.045, 0.],
                });
            }
        }
        for k in 0..steps as u32 {
            for i in 0..N {
                let (a, b) = (first + k * N + i, first + k * N + (i + 1) % N);
                m.indices.extend([a, b, a + N, a + N, b, b + N]);
            }
        }
    }
    m
}
/// A bird with its wings up, level or down.
pub fn bird(pose: usize) -> PropMesh {
    let mut k = kit::Kit::new(3);
    built::bird(&mut k, [1., 0.12, -0.75][pose % 3]);
    k.mesh
}

/// A bamboo pole with a pennant towards +X that faces -Z, in metres.
pub fn flag(cloth: [f32; 3]) -> PropMesh {
    let mut m = PropMesh::default();
    let cane = [0.42, 0.25, 0.09, 0.];
    ring(&mut m, 1, 5, [0.028, -0.4], [0.02, 2.3], cane);
    let [r, g, b] = cloth;
    let cloth = [r, g, b, 0.];
    let at = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    // A bend in the cloth catches the light. The back has its own normals.
    for z in [-0.004, 0.004] {
        let (a, b) = (at(0., 2.26, z), at(0., 1.56, z));
        let (c, d) = (at(0.5, 2.18, z + 0.07), at(0.5, 1.64, z + 0.07));
        let tip = at(0.95, 1.91, z);
        for [u, v, w] in [[a, c, b], [b, c, d], [c, tip, d]] {
            if z < 0. {
                tri(&mut m, u, v, w, cloth);
            } else {
                tri(&mut m, u, w, v, cloth);
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn each_bough_is_closed_and_carries_snow_on_top() {
        let mut m = PropMesh::default();
        bough(&mut m, Vec3::X, 0.3, 0.2, 0.08, [1.; 4], [0.; 4], false);
        let mut edges = HashMap::new();
        let mut upper = Vec3::ZERO;
        for face in m.vertices.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|v| v.position.map(f32::to_bits));
            for (u, v) in [(a, b), (b, c), (c, a)] {
                *edges.entry((u.min(v), u.max(v))).or_insert(0) += 1;
            }
            if face[0].color[3] > 0. {
                upper += Vec3::from(face[0].normal);
            }
        }
        assert!(upper.y > 0.);
        assert!(edges.values().all(|&count| count == 2));
    }
}
