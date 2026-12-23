//! Faceted silhouettes for Test Hill and the temporary joint display.
use crate::mesh::*;
use firn_sim::{math::Pcg32, snapshot::Snapshot};
use glam::{Mat4, Quat, Vec3};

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
// A drooping branch carries a wedge of snow. The leading third
// bends under the load and exposes a strip of dark needles below it.
fn bough(
    m: &mut PropMesh,
    dir: Vec3,
    height: f32,
    radius: f32,
    tip: f32,
    pine: [f32; 4],
    ice: [f32; 4],
) {
    let out = dir * radius;
    let side = out.cross(Vec3::Y) * 0.38;
    let root = Vec3::Y * height;
    let nose = root + out;
    let peak = Vec3::Y * tip;
    let a = nose - out * 0.32 - side;
    let b = nose - out * 0.32 + side;
    let fold = nose + Vec3::Y * 0.035 - out * 0.11;
    let lower = nose - Vec3::Y * 0.024 - out * 0.035;
    let heel = root - Vec3::Y * 0.029;
    tri(m, a, peak, fold, ice);
    tri(m, b, fold, peak, ice);
    tri(m, a, fold, nose, ice);
    tri(m, b, nose, fold, ice);
    tri(m, a, nose, lower, pine);
    tri(m, b, lower, nose, pine);
    tri(m, a, lower, heel, pine);
    tri(m, b, heel, lower, pine);
}
pub fn prop(shape: usize, lod: usize) -> PropMesh {
    let mut m = PropMesh::default();
    let n = [10, 7, 5, 4][lod];
    let seed = shape as u64 * 13;
    let ice = [0.84, 0.94, 1., 1.];
    let pine = [0.006, 0.066, 0.081, 0.045];
    let stone = [0.083, 0.095, 0.16, 0.];
    if shape >= 3 {
        let h = [0.72, 1.35, 0.96][shape - 3];
        ring(&mut m, seed, n, [1., -1.], [0.85, h * 0.53], stone);
        ring(&mut m, seed, n, [0.89, h * 0.46], [0.55, h * 0.91], ice);
        ring(&mut m, seed, n, [0.55, h * 0.91], [0., h], ice);
    } else {
        let width = [0.18, 0.243, 0.138][shape];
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
                [0.027, -0.1],
                [0.014, 0.6],
                [0.13, 0.06, 0.045, 0.],
            );
            let layers = [7, 5, 4][lod] + shape;
            let mut rng = Pcg32::new(seed, 85);
            for i in 0..layers {
                let t = i as f32 / layers as f32;
                let y = 0.075 + t * 0.85;
                let r = width * (1. - t * 0.8) * (0.91 + 0.13 * (i as f32 * 3.8).sin());
                let tip = if i + 1 == layers {
                    1.
                } else {
                    y + (1.7 / layers as f32).min(0.34)
                };
                let seed = seed + i as u64;
                if lod < 2 && i + 1 < layers {
                    let count = if lod == 0 { 8 } else { 5 };
                    for j in 0..count {
                        let phi = j as f32 * std::f32::consts::TAU / count as f32 + seed as f32;
                        let dir = Vec3::new(phi.cos(), 0., phi.sin());
                        let len = r * rng.range(0.88, 1.35) as f32;
                        bough(
                            &mut m,
                            dir,
                            y + r * rng.range(-0.22, 0.22) as f32,
                            len,
                            tip - 0.04,
                            pine,
                            ice,
                        );
                    }
                }
                let r = r * if lod < 2 { 0.88 } else { 1. };
                ring(&mut m, seed, n, [r, y], [0., tip], pine);
                ring(
                    &mut m,
                    seed,
                    n,
                    [r * 1.02, y + 0.045],
                    [r * 0.85, y + 0.068],
                    ice,
                );
                ring(
                    &mut m,
                    seed,
                    n,
                    [r * 0.85, y + 0.068],
                    [0., tip + 0.018],
                    ice,
                );
            }
        }
    }
    m
}
fn block(m: &mut SkinMesh, joint: u16, size: Vec3, centre: Vec3, color: [f32; 4]) {
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let n = Vec3::AXES[axis] * sign;
            let a = Vec3::AXES[(axis + 1) % 3] * sign;
            let b = Vec3::AXES[(axis + 2) % 3];
            let i = m.vertices.len() as u32;
            for v in [n - a - b, n + a - b, n + a + b, n - a + b] {
                m.vertices.push(SkinVertex {
                    position: (centre + v * size * 0.5).to_array(),
                    normal: n.to_array(),
                    color,
                    material: [0.46, 0., 0.65, 0.],
                    joints: [joint, 0, 0, 0],
                    weights: [1., 0., 0., 0.],
                });
            }
            m.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        }
    }
}
pub fn mannequin() -> SkinMesh {
    let mut m = SkinMesh::default();
    let navy = [0.012, 0.019, 0.074, 1.];
    let red = [1.3, 0.039, 0.013, 1.];
    let gold = [1.37, 0.52, 0.014, 1.];
    for i in 0..2 {
        let side = 1. - 2. * i as f32;
        block(
            &mut m,
            i,
            Vec3::new(0.119, 0.052, 1.79),
            Vec3::Y * 0.03,
            gold,
        );
        block(&mut m, i + 2, Vec3::new(0.15, 0.24, 0.31), Vec3::ZERO, navy);
        block(
            &mut m,
            i + 6,
            Vec3::new(0.179, 1., 0.19),
            Vec3::ZERO,
            [0.028, 0.054, 0.16, 1.],
        );
        block(
            &mut m,
            5,
            Vec3::new(0.17, 0.19, 0.21),
            Vec3::new(side * 0.295, 0.098, 0.),
            red,
        );
        block(
            &mut m,
            5,
            Vec3::new(0.16, 0.43, 0.18),
            Vec3::new(side * 0.346, -0.1, 0.02),
            red,
        );
        block(
            &mut m,
            5,
            Vec3::new(0.16, 0.16, 0.19),
            Vec3::new(side * 0.346, -0.34, 0.045),
            navy,
        );
    }
    block(&mut m, 4, Vec3::new(0.43, 0.3, 0.29), Vec3::ZERO, navy);
    block(
        &mut m,
        5,
        Vec3::new(0.51, 0.6, 0.32),
        Vec3::Y * (-0.053),
        red,
    );
    block(
        &mut m,
        5,
        Vec3::new(0.525, 0.077, 0.33),
        Vec3::Y * 0.095,
        gold,
    );
    block(
        &mut m,
        5,
        Vec3::new(0.293, 0.292, 0.31),
        Vec3::Y * 0.39,
        navy,
    );
    block(
        &mut m,
        5,
        Vec3::new(0.3, 0.103, 0.1),
        Vec3::new(0., 0.378, 0.137),
        gold,
    );
    m
}
pub fn pose(s: &Snapshot) -> SkinPose {
    let mut bones = Vec::new();
    for p in [
        s.skis[0].pose,
        s.skis[1].pose,
        s.boots[0],
        s.boots[1],
        s.pelvis,
        s.upper,
    ] {
        bones.push(Mat4::from_rotation_translation(
            p.q.as_quat(),
            (p.p - s.com).as_vec3(),
        ));
    }
    for i in 0..2 {
        let ankle = (s.boots[i].p - s.com).as_vec3();
        let hip = (s.pelvis.point(glam::DVec3::X * (0.119 - i as f64 * 0.238)) - s.com).as_vec3();
        let v = hip - ankle;
        bones.push(Mat4::from_scale_rotation_translation(
            Vec3::new(1., v.length(), 1.),
            Quat::from_rotation_arc(Vec3::Y, v.normalize_or_zero()),
            (hip + ankle) * 0.5,
        ));
    }
    SkinPose {
        origin: s.com,
        bones,
        snow_cling: s.skis[0].sinkage as f32,
    }
}
