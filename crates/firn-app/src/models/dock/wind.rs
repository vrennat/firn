//! A stand-alone wind hut under a scoured, broken ridge.
use super::{
    IRON, LARCH, RED, SNOW, STEEL, block,
    folded::{lip, slab},
    quad,
};
use crate::{
    mesh::PropMat,
    models::kit::{Kit, v},
};
use firn_world::scenery::hut::{PROFILE, height};
use glam::Vec3;

// Wind strips the point bare. Keep the four corners at the same heights
// across detail changes, with the soft lip only on the closest roof.
pub(super) fn depth(x: f32) -> f32 {
    0.025 + 0.13 * ((x + 1.86).abs() / 1.35).min(1.)
}

fn cap(k: &mut Kit, span: [f32; 2], tin: [f32; 2]) {
    let n = if span[1] - span[0] > 2. { 13 } else { 4 };
    let section = |i: i32, z: f32| {
        let t = i as f32 / n as f32;
        let x = span[0] + (span[1] - span[0]) * t;
        let y = tin[0] + (tin[1] - tin[0]) * t;
        let wave = (x * 4.64 + z * 1.7).sin() * (1. - (x * 2.7).cos());
        let h = depth(x) * (1. + 1.45 * wave * t * (1. - t));
        let sag = (h - 0.11).max(0.);
        [v(x, y - sag, z + z.signum() * sag * 0.48), v(x, y + h, z)]
    };
    for i in 0..n {
        let [p, q, r, t] = [
            section(i, -2.1),
            section(i + 1, -2.1),
            section(i, 2.1),
            section(i + 1, 2.1),
        ];
        let mid = (p[0] + q[1] + r[1] + t[0]) * 0.25;
        for [a, b] in [[p, q], [r, t]] {
            quad(k, mid, [a[0], b[0], b[1], a[1]], SNOW);
        }
        quad(k, mid, [p[1], q[1], t[1], r[1]], SNOW);
        if i == 0 && span[0] == -2.85 {
            lip(k, p, r, -1.);
        }
        if i + 1 == n && span[1] == 2.85 {
            lip(k, q, t, 1.);
        }
    }
}

// Shallow skirts at the sills meet the real snow, leaving the door clear.
fn drifts(k: &mut Kit) {
    // Start and end at snow level beside the door. Turn the drift
    // around each corner before letting it spread out on the bench.
    let rim = [
        (-1.62, 1.74, 0.),
        (-2.18, 1.74, 0.21),
        (-2.49, 1.74, 0.33),
        (-2.49, 1.46, 0.41),
        (-2.49, 0.39, 0.46),
        (-2.49, -0.72, 0.56),
        (-2.49, -1.44, 0.52),
        (-2.49, -1.74, 0.46),
        (-2.20, -1.74, 0.42),
        (-1.35, -1.74, 0.33),
        (-0.48, -1.74, 0.44),
        (0.86, -1.74, 0.26),
        (2.20, -1.74, 0.29),
        (2.49, -1.74, 0.28),
        (2.49, -1.45, 0.24),
        (2.49, -0.6, 0.14),
        (2.49, 1.45, 0.18),
        (2.49, 1.74, 0.19),
        (2.20, 1.74, 0.22),
        (1.69, 1.74, 0.32),
        (0.96, 1.74, 0.23),
        (0.42, 1.74, 0.17),
        (-0.30, 1.74, 0.),
    ];
    let ridge = |(x, z, h): (f32, f32, f32)| {
        let out = v(
            if x.abs() > 2.4 { x.signum() } else { 0. },
            0.,
            if z.abs() > 1.7 { z.signum() } else { 0. },
        )
        .normalize();
        let foot = v(x, 0., z);
        let spread = out * (0.29 + 1.15 * h);
        [
            foot + Vec3::Y * h,
            foot + spread * 0.23 + Vec3::Y * (h * 0.69),
            foot + spread * 0.71 + Vec3::Y * (h * 0.10),
            foot + spread - Vec3::Y * 0.025,
        ]
    };
    let points: Vec<_> = rim.into_iter().flat_map(ridge).collect();
    let mut faces = Vec::with_capacity((rim.len() - 1) * 6);
    for row in 0..rim.len() - 1 {
        for i in 4 * row..4 * row + 3 {
            faces.extend([[i, i + 4, i + 5], [i, i + 5, i + 1]]);
        }
    }
    k.snow(&points, &faces, |i| i.is_multiple_of(4));
}

pub(crate) fn build(k: &mut Kit, lod: usize) {
    let start = k.mesh.vertices.len();
    let mid = v(0., 1., 0.);
    let roof = |x: f32| height(f64::from(x)) as f32;
    for &[(x, y), (u, h)] in PROFILE.array_windows() {
        let span = [x as f32, u as f32];
        let bottom = [y as f32, h as f32];
        let top = [0, 1].map(|i| bottom[i] + 0.18 + depth(span[i]));
        if lod == 0 {
            let tin = bottom.map(|b| b + 0.18);
            slab(k, span, bottom, tin, [-2.1, 2.1], RED);
            cap(k, span, tin);
        } else {
            let [a, b] = span;
            for z in [-2.1, 2.1] {
                quad(
                    k,
                    mid,
                    [
                        v(a, bottom[0], z),
                        v(b, bottom[1], z),
                        v(b, top[1], z),
                        v(a, top[0], z),
                    ],
                    RED,
                );
            }
            quad(
                k,
                mid,
                [
                    v(a, top[0], -2.1),
                    v(a, top[0], 2.1),
                    v(b, top[1], 2.1),
                    v(b, top[1], -2.1),
                ],
                SNOW,
            );
        }
        let wall = span.map(|x| x.clamp(-2.5, 2.5));
        for z in [-1.75, 1.75] {
            if z > 0. && lod == 0 {
                continue;
            }
            let [a, b] = wall;
            quad(
                k,
                mid,
                [
                    v(a, -0.4, z),
                    v(b, -0.4, z),
                    v(b, roof(b), z),
                    v(a, roof(a), z),
                ],
                LARCH,
            );
        }
    }
    for x in [-2.5, 2.5] {
        let h = roof(x);
        quad(
            k,
            mid,
            [
                v(x, -0.4, -1.75),
                v(x, -0.4, 1.75),
                v(x, h, 1.75),
                v(x, h, -1.75),
            ],
            LARCH,
        );
        // The close roof is already closed by the curled snow lip.
        if lod == 0 {
            continue;
        }
        let a = x.signum() * 2.85;
        quad(
            k,
            mid,
            [
                v(a, roof(a), -2.1),
                v(a, roof(a), 2.1),
                v(a, roof(a) + 0.18 + depth(a), 2.1),
                v(a, roof(a) + 0.18 + depth(a), -2.1),
            ],
            RED,
        );
    }
    if lod == 0 {
        drifts(k);
        for (span, base) in [
            ([-2.5, -1.86], -0.4),
            ([-1.86, -1.6], -0.4),
            ([-1.6, -1.32], 2.30),
            ([-1.32, -0.4], 2.30),
            ([-0.4, 0.28], -0.4),
            ([0.28, 1.88], 1.53),
            ([1.88, 2.5], -0.4),
        ] {
            slab(k, span, [base; 2], span.map(roof), [1.59, 1.75], LARCH);
        }
        block(k, v(1.08, 0.375, 1.67), v(1.60, 1.55, 0.16), LARCH);
        block(k, v(-1., 1.15, 1.615), v(1.20, 2.30, 0.05), RED);
        block(k, v(-0.55, 1.08, 1.72), v(0.05, 0.27, 0.16), IRON);
        for x in [-1.6, -0.4] {
            block(k, v(x, 1.15, 1.73), v(0.085, 2.30, 0.10), STEEL);
        }
        block(k, v(-1., 2.30, 1.73), v(1.29, 0.09, 0.12), STEEL);
        for x in [0.28, 1.88] {
            block(k, v(x, 1.34, 1.74), v(0.05, 0.38, 0.13), IRON);
        }
        for y in [1.15, 1.53] {
            block(k, v(1.08, y, 1.74), v(1.65, 0.05, 0.14), IRON);
        }
        for x in [-2.12, -1.98] {
            let tip = v(x, 1.74, 1.78);
            k.bar(v(x, 0., 1.95), tip, 0.055, 0.058, 4, STEEL.0);
            k.bar(tip, tip + v(0., 0.13, 0.05), 0.058, 0.026, 4, RED.0);
            block(k, v(x, 0.73, 1.88), v(0.105, 0.22, 0.10), IRON);
        }
    } else {
        quad(
            k,
            mid,
            [
                v(-1.6, 0., 1.77),
                v(-0.4, 0., 1.77),
                v(-0.4, 2.3, 1.77),
                v(-1.6, 2.3, 1.77),
            ],
            RED,
        );
    }
    let z = if lod == 0 { 1.69 } else { 1.77 };
    quad(
        k,
        mid,
        [
            v(0.28, 1.15, z),
            v(1.88, 1.15, z),
            v(1.88, 1.53, z),
            v(0.28, 1.53, z),
        ],
        ([0.81, 0.39, 0.11, -0.7], PropMat::Plain),
    );
    for p in &mut k.mesh.vertices[start..] {
        if p.meta[2] == PropMat::Timber as u8 as f32 && p.normal[1].abs() < 0.1 {
            let across = if p.normal[0].abs() > 0.5 {
                p.position[2]
            } else {
                p.position[0]
            };
            p.uv = [p.position[1] * 0.09, across * 0.68];
        }
    }
}
