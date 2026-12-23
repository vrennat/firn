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
        let center = r * dir * t + Vec3::Y * (y + r * (0.58 - 0.42 * t - 0.21 * t * t));
        let w = width * scale;
        let h = (r * 0.21 + 0.011) * scale;
        [
            (-1., 0.),
            (-0.68, 0.78),
            (0., 1.),
            (0.68, 0.78),
            (1., 0.),
            (0.65, -0.62),
            (0., -1.1),
            (-0.65, -0.62),
        ]
        .map(|(u, v)| center + side * (u * w) + Vec3::Y * (v * h))
    };
    let mut prev = row(-0.09, 0.);
    for (t, k) in [(0.42, 1.), (0.8, 0.78), (0.95, 0.45), (1., 0.)] {
        let curr = row(t, k);
        for j in 0..8 {
            let i = (j + 1) % 8;
            let color = if j < 4 && !bare { ice } else { pine };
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
                [0.022, -0.13],
                [0.009, 0.93],
                [0.13, 0.06, 0.045, 0.],
            );
            let layers = [8, 6, 4][lod] + shape;
            let mut rng = Pcg32::new(seed, 85);
            for i in 0..layers {
                let t = i as f32 / layers as f32;
                let y = 0.167 + t * 0.78;
                let r = width * (1. - t * 0.80) * rng.range(0.88, 1.08) as f32;
                let seed = seed + i as u64;
                let top = (y + 1.66 / layers as f32).min(1.);
                if lod == 0 {
                    let count = 9 - i / 3;
                    for j in 0..count {
                        let phi =
                            j as f32 * std::f32::consts::TAU / count as f32 + seed as f32 * 2.4;
                        let dir = Vec3::new(phi.cos(), 0., phi.sin());
                        bough(
                            &mut m,
                            dir,
                            y + r * rng.range(-0.13, 0.11) as f32,
                            r * rng.range(0.82, 1.21) as f32,
                            r * 3.05 / count as f32,
                            ice,
                            pine,
                            rng.unit() < 0.14,
                        );
                    }
                    ring(&mut m, seed, n, [r * 0.65, y + 0.012], [0., top], pine);
                } else {
                    ring(&mut m, seed, n, [r, y], [r * 0.89, y + 0.036], pine);
                    ring(&mut m, seed, n, [r * 0.89, y + 0.036], [0., top], ice);
                }
            }
            ring(&mut m, seed, 6, [0.034, 0.87], [0., 1.], ice);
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
