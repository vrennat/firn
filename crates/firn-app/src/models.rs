//! Faceted mountain props.
use crate::mesh::*;
use firn_sim::math::Pcg32;
use glam::Vec3;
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
