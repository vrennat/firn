//! West Dock. The drive sits between the cabins, with a clear view
//! through the frame to the meeting place at the back.
pub(super) mod folded;
pub(super) mod wind;
use super::kit::{Colour, Kit, v};
use crate::mesh::PropMat;
use firn_world::scenery::dock::{DECK_EDGE, FEET, LANE_HALF, cap, ceiling, guards, support};
use glam::Vec3;

type Finish = (Colour, PropMat);
const STEEL: Finish = ([0.024, 0.047, 0.069, 2.15], PropMat::Plain);
const IRON: Finish = ([0.018, 0.038, 0.054, 2.13], PropMat::Plain);
const RED: Finish = ([0.30, 0.032, 0.018, 2.11], PropMat::Plain);
const SNOW: Finish = ([0.776, 0.863, 0.922, 1.], PropMat::Snow);
const FOOT: Finish = ([0.141, 0.191, 0.242, 0.25], PropMat::Stone);
const LARCH: Finish = ([0.491, 0.216, 0.078, 0.04], PropMat::Timber);
const GLASS: Finish = ([0.871, 0.485, 0.117, -0.78], PropMat::Plain);

fn quad(k: &mut Kit, centre: Vec3, points: [Vec3; 4], finish: Finish) {
    let (color, mat) = finish;
    let [a, b, c, d] = points;
    let along = (b - a).normalize();
    let up = (d - a).normalize();
    for face in [[a, b, c], [a, c, d]] {
        let uv = face.map(|p| {
            if mat == PropMat::Timber {
                // A continuous course, including across adjacent wall panels.
                let n = along.cross(up).abs();
                if n.y > 0.8 {
                    [p.z * 0.026, p.x * 0.21]
                } else {
                    [
                        if n.x > n.z { p.z * 0.026 } else { p.x * 0.026 },
                        p.y * 0.21,
                    ]
                }
            } else {
                [p.dot(along) * 0.45, p.dot(up) * 0.45]
            }
        });
        let ao = face.map(|p| {
            if p.y < 0. {
                0.68
            } else if p.y < centre.y {
                0.86
            } else {
                1.
            }
        });
        k.face_mat(centre, face, uv, color, ao, [0.; 3], mat, 0.);
    }
}

enum Skin {
    Solid,
    Roof,
    Open,
}

/// The end elevation is in (z,y). Leave off the buried ends of the far
/// V legs rather than losing their outline when the lift is far away.
fn section(k: &mut Kit, x: [f32; 2], profile: [(f32, f32); 4], finish: Finish, skin: Skin) {
    let [a, b] = x.map(|x| profile.map(|(z, y)| v(x, y, z)));
    let centre = (a[0] + a[1] + b[2] + b[3]) * 0.25;
    for face in [a, b] {
        quad(k, centre, face, finish);
    }
    for i in 0..4 {
        if matches!(skin, Skin::Open) && i % 2 == 0 {
            continue;
        }
        let j = (i + 1) % 4;
        let mat = if i == 0 && matches!(skin, Skin::Roof) {
            LARCH
        } else {
            finish
        };
        quad(k, centre, [a[i], a[j], b[j], b[i]], mat);
    }
}

fn block(k: &mut Kit, at: Vec3, size: Vec3, f: Finish) {
    let a = at - size * 0.5;
    let b = at + size * 0.5;
    section(
        k,
        [a.x, b.x],
        [(a.z, a.y), (b.z, a.y), (b.z, b.y), (a.z, b.y)],
        f,
        Skin::Solid,
    );
}

fn under(z: f32) -> f32 {
    ceiling(f64::from(z)) as f32
}
fn top(z: f32) -> f32 {
    cap(f64::from(z)) as f32
}

fn timber(k: &mut Kit, x: [f32; 2], z: [f32; 2], base: f32) {
    let [a, b] = z;
    section(
        k,
        x,
        [(a, base), (b, base), (b, under(b)), (a, under(a))],
        LARCH,
        Skin::Solid,
    );
}

/// A wind-softened lip, deepest at the low eave. The middle follows
/// the measured slope. Only the exposed edges vary from bay to bay.
fn drift(k: &mut Kit, steps: usize) {
    let at = |i: usize| {
        let z = -16. + 20. * i as f32 / steps as f32;
        let base = under(z) + 0.50;
        let h = top(z);
        let edge = |side: f32| {
            let wave = (z * 1.87 + side).sin() * 0.027 + (z * 0.89 - side).cos() * 0.034;
            let x = side * (6.24 + wave);
            [
                v(side * 6.20, base, z),
                v(x, h - 0.16 + wave, z),
                v(x - side * 0.06, h - 0.05 + wave, z),
                v(side * 5.94, h, z),
            ]
        };
        let [a, b, c, d] = edge(-1.);
        let [h, g, f, e] = edge(1.);
        [a, b, c, d, e, f, g, h]
    };
    for i in 0..steps {
        let (a, b) = (at(i), at(i + 1));
        let centre = (a[0] + a[7] + b[3] + b[4]) * 0.25;
        for j in 0..7 {
            quad(k, centre, [a[j], a[j + 1], b[j + 1], b[j]], SNOW);
        }
        if i == 0 || i + 1 == steps {
            let end = if i == 0 { a } else { b };
            for j in 1..7 {
                k.face_mat(
                    centre,
                    [end[0], end[j], end[j + 1]],
                    [[0.; 2]; 3],
                    SNOW.0,
                    [1.; 3],
                    [0.; 3],
                    PropMat::Snow,
                    0.,
                );
            }
        }
    }
}

fn wing(k: &mut Kit, lod: usize) {
    let span = [-6.2, 6.2];
    let tin = |z| under(z) + 0.50;
    section(
        k,
        span,
        [
            (-16., under(-16.)),
            (4., under(4.)),
            (4., tin(4.)),
            (-16., tin(-16.)),
        ],
        RED,
        Skin::Roof,
    );
    if lod == 2 {
        section(
            k,
            span,
            [
                (-16., tin(-16.)),
                (4., tin(4.)),
                (4., top(4.)),
                (-16., top(-16.)),
            ],
            SNOW,
            Skin::Solid,
        );
    } else {
        drift(k, if lod == 0 { 16 } else { 7 });
    }
    // Suspend the wheel on four hangers, leaving the sky visible
    // between the drive and the thin timber lining of the wing.
    block(k, v(0., 5.54, 0.), v(3.84, 0.36, 4.40), STEEL);
    for x in [-1.7, 1.7] {
        for z in [-1.9, 1.9] {
            let base = v(x, 5.54, z);
            let high = v(x, under(z), z);
            if lod == 2 {
                let w = Vec3::Z * 0.16;
                quad(
                    k,
                    base - Vec3::X * x,
                    [base - w, base + w, high + w, high - w],
                    STEEL,
                );
            } else {
                block(
                    k,
                    (base + high) * 0.5,
                    v(0.30, high.y - base.y, 0.30),
                    STEEL,
                );
            }
        }
    }
    if lod == 0 {
        block(k, v(0., 3.19, -16.01), v(12.30, 0.11, 0.07), IRON);
    }
    for side in [-1., 1.] {
        let x = side * 5.35;
        section(
            k,
            [x - 0.21, x + 0.21],
            [(-3.8, 7.38), (2.6, 7.38), (4., 10.6), (-3.8, under(-3.8))],
            LARCH,
            Skin::Solid,
        );
        if lod < 2 {
            section(
                k,
                [x - 0.21, x + 0.21],
                [
                    (-8., 5.74),
                    (-3.8, under(-3.8) - 0.36),
                    (-3.8, under(-3.8)),
                    (-8., 6.10),
                ],
                LARCH,
                Skin::Solid,
            );
        }
        if lod == 0 {
            let drain = side * 5.74;
            block(k, v(drain, 1.54, -15.90), v(0.10, 3.25, 0.10), STEEL);
            block(k, v(drain, 3.15, -15.99), v(0.12, 0.11, 0.27), STEEL);
            for z in (-15..4).step_by(2) {
                let z = z as f32;
                block(
                    k,
                    v(6.205 * side, under(z) + 0.25, z),
                    v(0.03, 0.055, 0.055),
                    IRON,
                );
            }
        }
        for z in FEET {
            let z = z as f32;
            for sign in [-1., 1.] {
                let q = z + sign * 1.05;
                let high = if lod == 2 && z < 0. {
                    under(q)
                } else {
                    support(f64::from(q)) as f32 + 0.05
                };
                // Without the granite pads, carry the V into the buried mesh.
                let foot = if lod == 2 { -0.40 } else { 0.32 };
                section(
                    k,
                    [x - 0.16, x + 0.16],
                    [
                        (z - 0.16, foot),
                        (z + 0.16, foot),
                        (q + 0.16, high),
                        (q - 0.16, high),
                    ],
                    STEEL,
                    if lod == 2 { Skin::Open } else { Skin::Solid },
                );
            }
            if lod < 2 {
                block(k, v(x, 0.03, z), v(0.80, 0.86, 1.), FOOT);
            }
            if lod == 0 {
                block(k, v(x, 0.49, z), v(0.55, 0.06, 0.68), IRON);
                for dz in [-0.25, 0.25] {
                    block(
                        k,
                        v(x + side * 0.22, 0.535, z + dz),
                        Vec3::splat(0.055),
                        STEEL,
                    );
                }
            }
        }
    }
}

fn decks(k: &mut Kit, lod: usize) {
    let width = (DECK_EDGE - LANE_HALF) as f32;
    let mid = (DECK_EDGE + LANE_HALF) as f32 * 0.5;
    for side in [-1., 1.] {
        block(k, v(mid * side, 0.15, 0.), v(width, 0.30, 6.70), STEEL);
        if lod == 0 {
            block(k, v(2.07 * side, 0.281, 0.), v(0.26, 0.04, 1.10), FOOT);
            for end in [-1., 1.] {
                block(
                    k,
                    v(side * 2.15, 0.303, 1.94 * end),
                    v(0.07, 0.006, 2.70),
                    RED,
                );
                block(
                    k,
                    v(side * mid, 0.296, 3.08 * end),
                    v(width - 0.01, 0.032, 0.50),
                    SNOW,
                );
            }
        }
    }
    if lod < 2 {
        for (mid, size) in guards() {
            block(k, mid.as_vec3(), size.as_vec3(), STEEL);
        }
    }
}

fn drive(k: &mut Kit, lod: usize, height: f32) {
    let n = [16, 10, 6][lod];
    let ring = |i: usize, r: f32| {
        let (s, c) = (std::f32::consts::TAU * (i % n) as f32 / n as f32).sin_cos();
        v(s * r, 4.63, c * r)
    };
    let centre = v(0., 4.63, 0.);
    let dy = Vec3::Y * 0.13;
    for i in 0..n {
        let (a, b) = (ring(i, 2.05), ring(i + 1, 2.05));
        quad(k, centre, [a - dy, b - dy, b + dy, a + dy], IRON);
        if lod == 0 {
            let (c, d) = (ring(i, 1.86), ring(i + 1, 1.86));
            quad(k, (a + b) * 0.5, [c - dy, d - dy, d + dy, c + dy], STEEL);
            for h in [dy, -dy] {
                quad(k, centre, [a + h, b + h, d + h, c + h], STEEL);
            }
        } else {
            for h in [dy, -dy] {
                k.face(centre, [centre + h, a + h, b + h], IRON.0);
            }
        }
    }
    if lod == 2 {
        return;
    }
    k.bar(
        v(0., 4.44, 0.),
        v(0., height, 0.),
        0.32,
        0.32,
        if lod == 0 { 10 } else { 6 },
        STEEL.0,
    );
    if lod == 0 {
        for i in 0..6 {
            let (s, c) = (std::f32::consts::TAU * i as f32 / 6.).sin_cos();
            k.bar(
                v(0., 4.62, 0.),
                v(1.98 * s, 4.62, 1.98 * c),
                0.055,
                0.055,
                4,
                STEEL.0,
            );
        }
    }
    for side in [-1., 1.] {
        block(k, v(side * 2.64, 4.63, -1.90), v(2.16, 0.64, 0.64), IRON);
        block(
            k,
            v(side * 1.70, (4.95 + height) * 0.5, -1.90),
            v(0.24, height - 4.95, 0.24),
            STEEL,
        );
    }
}

fn windows(k: &mut Kit, start: Vec3, along: Vec3, out: Vec3, panes: i32, height: f32) {
    let span = along / panes as f32;
    let up = Vec3::Y * height;
    for i in 0..panes {
        let a = start + span * i as f32;
        let first = k.mesh.vertices.len();
        quad(k, a - out, [a, a + span, a + span + up, a + up], GLASS);
        // Frosted glazing lights the whole room evenly, fading towards the lintel.
        for v in &mut k.mesh.vertices[first..] {
            if v.position[1] > a.y {
                v.color[3] = -0.36;
                for channel in &mut v.color[..3] {
                    *channel *= 0.74;
                }
            }
        }
        if panes > 1 {
            block(
                k,
                a + up * 0.5 + out * 0.027,
                Vec3::new(0.04, height, 0.04) + out.abs() * 0.03,
                IRON,
            );
        }
    }
    if panes > 1 {
        block(
            k,
            start + along + up * 0.5 + out * 0.027,
            Vec3::new(0.04, height, 0.04) + out.abs() * 0.03,
            IRON,
        );
        for y in [0., height] {
            block(
                k,
                start + along * 0.5 + Vec3::Y * y + out * 0.032,
                along.abs() + out.abs() * 0.12 + Vec3::Y * 0.06,
                IRON,
            );
        }
    }
}

fn rooms(k: &mut Kit, lod: usize) {
    let inset = if lod == 0 { 0.06 } else { -0.025 };
    for side in [-1., 1.] {
        let x = |a, b| [side * a, side * b];
        if lod == 0 {
            timber(k, x(1.6, 5.6), [-15., -14.84], -0.4);
            let outer = x(5.44, 5.60);
            for z in [[-14.84, -14.50], [-8.50, -8.16]] {
                timber(k, outer, z, -0.4);
            }
            timber(k, outer, [-14.50, -8.50], 3.40);
            block(k, v(side * 5.52, 0.24, -11.5), v(0.16, 1.28, 6.), LARCH);
            let inner = x(1.6, 1.76);
            if side > 0. {
                timber(k, inner, [-14.84, -11.60], -0.4);
                timber(k, inner, [-11.60, -10.40], 2.30);
                timber(k, inner, [-10.40, -8.16], -0.4);
            } else {
                timber(k, inner, [-14.84, -8.16], -0.4);
            }
            let (a, b, h) = if side > 0. {
                (2., 5.20, 3.40)
            } else {
                (3., 4.20, 2.30)
            };
            for (lo, hi, base) in [(1.6, a, -0.4), (a, b, h), (b, 5.6, -0.4)] {
                timber(k, x(lo, hi), [-8.16, -8.], base);
            }
            if side > 0. {
                block(k, v(3.6, 0.24, -8.08), v(3.2, 1.28, 0.16), LARCH);
            }
            block(k, v(side * 3.6, -0.05, -11.5), v(3.68, 0.1, 6.68), IRON);
        } else {
            timber(k, x(1.60, 5.60), [-15., -8.], -0.40);
        }
        windows(
            k,
            v(side * (5.6 - inset), 0.88, -14.5),
            Vec3::Z * 6.,
            Vec3::X * side,
            if lod == 0 { 6 } else { 1 },
            2.52,
        );
    }
    windows(
        k,
        v(2., 0.88, -8. - inset),
        Vec3::X * 3.20,
        Vec3::Z,
        if lod == 0 { 3 } else { 1 },
        2.52,
    );
    if lod == 2 {
        return;
    }
    block(k, v(-3.60, 1.15, -8.025 - inset), v(1.20, 2.30, 0.05), RED);
    block(k, v(1.625 + inset, 1.15, -11.), v(0.05, 2.30, 1.20), RED);
    block(k, v(3.60, 0.45, -7.575), v(3.20, 0.10, 0.45), LARCH);
    for x in [2.08, 5.12] {
        block(k, v(x, 0.15, -7.575), v(0.16, 0.50, 0.45), STEEL);
    }
    if lod == 0 {
        block(k, v(-3.15, 1.08, -7.99), v(0.055, 0.36, 0.15), STEEL);
        block(k, v(1.59, 1.08, -10.54), v(0.15, 0.36, 0.055), STEEL);
        block(k, v(3.6, 0.52, -7.72), v(3.16, 0.04, 0.135), SNOW);
        for x in [-2.47, -2.33] {
            let tip = v(x, 1.73, -7.94);
            k.bar(v(x, 0., -7.60), tip, 0.052, 0.058, 4, RED.0);
            k.bar(tip, tip + v(0., 0.12, 0.06), 0.058, 0.03, 4, RED.0);
            block(k, v(x, 0.79, -7.75), v(0.105, 0.22, 0.10), IRON);
        }
    }
}

pub(super) fn build(k: &mut Kit, lod: usize) {
    wing(k, lod);
    drive(k, lod, 5.36);
    decks(k, lod);
    rooms(k, lod);
}

#[test]
fn west_dock_keeps_the_wing_and_clears_both_carriers_at_every_distance() {
    for (lod, budget) in [2544, 896, 216].into_iter().enumerate() {
        let m = super::scenery(firn_world::scenery::Model::WestDock, 0, lod);
        let triangles = m.indices.len() / 3;
        eprintln!("dock {lod}: {triangles} triangles");
        assert!(triangles <= budget);
        for (z, y) in [(-16., 4.06), (4., 11.36)] {
            assert!(
                m.vertices
                    .iter()
                    .any(|p| p.position[2] == z && (p.position[1] - y).abs() < 0.001)
            );
        }
        // Negative vertices follow the low side of an uneven pad.
        for x in [-5.35, 5.35] {
            for z in FEET {
                assert!(m.vertices.iter().any(|p| (p.position[0] - x).abs() <= 0.41
                    && (p.position[2] - z as f32).abs() <= 0.51
                    && p.position[1] < -0.30));
            }
        }
        for vert in m.vertices {
            let [x, y, z] = vert.position;
            if vert.color == RED.0 {
                assert!(y < top(z) - 0.20, "exposed metal at {x} {y} {z}");
            }
            assert!(
                z < -1.305 || x.abs() < 2.2375 || x.abs() > 4.5625 || y > 5.285 + z.max(0.),
                "{x} {y} {z}"
            );
            assert!(Vec3::from(vert.normal).is_normalized());
        }
    }
}
