//! A folded head over two lanes and a waiting room behind the drive.
use super::*;
use firn_world::scenery::head::{Roof, Room, Station};

/// A closed prism swept from the front elevation along Z.
pub(super) fn slab(
    k: &mut Kit,
    x: [f32; 2],
    bottom: [f32; 2],
    top: [f32; 2],
    z: [f32; 2],
    finish: Finish,
) {
    let [a, b] = x;
    let [back, front] = z.map(|z| {
        [
            v(a, bottom[0], z),
            v(b, bottom[1], z),
            v(b, top[1], z),
            v(a, top[0], z),
        ]
    });
    let centre = (back[0] + back[1] + front[2] + front[3]) * 0.25;
    for end in [back, front] {
        quad(k, centre, end, finish);
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        quad(k, centre, [back[i], back[j], front[j], front[i]], finish);
    }
}

fn frame(k: &mut Kit, lod: usize) {
    for x in [-5.15, 5.15] {
        for z in [-3.25, 0.80] {
            block(k, v(x, 3.30, z), v(0.32, 7.60, 0.32), STEEL);
            if lod < 2 {
                block(k, v(x, 0.245, z), v(0.62, 0.79, 0.62), FOOT);
            }
            if lod == 0 {
                for y in [0.67, 7.06] {
                    block(k, v(x, y, z), v(0.49, 0.06, 0.49), IRON);
                }
            }
        }
    }
}

fn truss(k: &mut Kit, lod: usize, roof: Roof) {
    if lod == 2 {
        return;
    }
    for z in [-3.25, 0.80] {
        block(k, v(0., 6.91, z), v(10.63, 0.40, 0.42), STEEL);
    }
    block(k, v(0., 6.91, -1.225), v(0.45, 0.4, 4.05), STEEL);
    if roof != Roof::Twin {
        // A pair of knees transfer the wheel load into the outer posts.
        for x in [-5.15, 5.15] {
            block(k, v(x, 7.16, -1.225), v(0.34, 0.32, 4.44), STEEL);
        }
        if lod == 0 {
            for x in [-1., 1.] {
                let from = v(5.15 * x, 6.55, 0.80);
                let to = v(4.05 * x, 6.95, 0.80);
                k.bar(from, to, 0.16, 0.16, 4, STEEL.0);
                block(k, v(x * 5.15, 6.92, 1.04), v(0.55, 0.46, 0.07), IRON);
            }
        }
        return;
    }
    for (x, peak, h) in [(-5.15, -2.92, 12.45), (5.15, 3.08, 10.96)] {
        let brace = |k: &mut Kit, a: f32, b: f32, y: f32, w: f32, thickness: f32, f| {
            let (x, y) = if a < b {
                ([a, b], [y, w])
            } else {
                ([b, a], [w, y])
            };
            slab(
                k,
                x,
                y.map(|v| v - thickness),
                y.map(|v| v + thickness),
                [0.63, 0.97],
                f,
            );
        };
        brace(k, x, 0.47, 6.52, 7.70, 0.18, STEEL);
        if lod == 0 {
            brace(k, x, peak, 7.15, h - 0.28, 0.23, LARCH);
            brace(k, peak, 0.47, h - 0.28, 7.69, 0.23, LARCH);
            block(
                k,
                v(peak, (h + 6.82) * 0.5, 0.80),
                v(0.28, h - 7.32, 0.31),
                LARCH,
            );
        }
    }
    if lod == 0 {
        for x in [-2.92, 3.08] {
            block(k, v(x, 7.80, -3.45), v(0.26, 1.76, 0.39), STEEL);
        }
        block(k, v(0., 6.64, 0.), v(0.92, 0.18, 0.92), IRON);
        block(k, v(0., 4.92, 0.), v(0.80, 0.20, 0.80), IRON);
    }
}

fn bank(k: &mut Kit, s: &Station, x: [f32; 2], tin: [f32; 2]) {
    // Split the exposed lip at each drift, keeping the valley well filled.
    for [a, b] in [[0., 0.17], [0.17, 0.51], [0.51, 0.83], [0.83, 1.]] {
        let at = |t: f32, z: f32| {
            let x = x[0] + (x[1] - x[0]) * t;
            let y = tin[0] + (tin[1] - tin[0]) * t;
            let drift = (x * 4.64 + z * 1.7).sin();
            let d = s.depth(x.into()) as f32
                + 0.038 * drift
                + (s.snow as f32).min(0.17) * (1. - (x * 2.7).cos()) * (t * (1. - t) * 4.);

            [v(x, y, z), v(x, y + d, z)]
        };
        let [p, q, r, t] = [at(a, -4.), at(b, -4.), at(a, 1.5), at(b, 1.5)];
        let mid = (p[0] + q[1] + r[1] + t[0]) * 0.25;
        for [u, w] in [[p, q], [r, t]] {
            quad(k, mid, [u[0], w[0], w[1], u[1]], SNOW);
        }
        quad(k, mid, [p[1], q[1], t[1], r[1]], SNOW);
        if a == 0. && x[0] == -5.66 {
            lip(k, p, r, -1.);
        }
        if b == 1. && x[1] == 5.66 {
            lip(k, q, t, 1.);
        }
    }
}

// Packed snow curls over the red drip edge between the roof corners.
pub(super) fn lip(k: &mut Kit, back: [Vec3; 2], front: [Vec3; 2], side: f32) {
    let centre = back[0] - Vec3::X * side;
    let mut last = [back[1], back[0] + Vec3::X * (side * 0.17)];
    let knots = if side > 0. {
        [0.21, 0.05, 0.28, 0.]
    } else {
        [0.08, 0.27, 0.09, 0.]
    };
    for (i, sag) in knots.into_iter().enumerate() {
        let t = (i + 1) as f32 * 0.25;
        let top = back[1].lerp(front[1], t);
        let toe = back[0].lerp(front[0], t) + v(side * (0.17 + 0.42 * sag), -sag, 0.);
        quad(k, centre, [last[0], top, toe, last[1]], SNOW);
        quad(
            k,
            centre,
            [last[1], toe, toe.with_x(top.x), last[1].with_x(top.x)],
            SNOW,
        );
        last = [top, toe];
    }
    for [p, q] in [back, front] {
        k.face(
            centre.with_z(-1.25),
            [p, q, p + Vec3::X * (side * 0.17)],
            SNOW.0,
        );
    }
}

// A glazed lantern under its own shallow cap. Keep a dark reveal
// around the light so the uprights survive a view against bright sky.
fn lantern(k: &mut Kit, lod: usize) {
    let mid = v(0., 10.6, -1.25);
    for x in [-1.7, 1.7] {
        quad(
            k,
            mid,
            [
                v(x, 9.10, -3.76),
                v(x, 9.10, 1.26),
                v(x, 10.26, 1.26),
                v(x, 10.26, -3.76),
            ],
            LARCH,
        );
    }
    if lod < 2 {
        block(k, mid.with_y(10.74), v(3.30, 1.12, 4.52), IRON);
    }
    for side in [-1., 1.] {
        for front in [false, true] {
            let (across, along, width) = if front {
                (Vec3::Z, Vec3::X, 1.65)
            } else {
                (Vec3::X, Vec3::Z, 2.51)
            };
            let n = if lod == 0 {
                if front { 3 } else { 5 }
            } else {
                1
            };
            let inset = if front { 2.27 } else { 1.66 };
            let plane = mid + across * (side * inset);
            let glass = ([0.76, 0.375, 0.105, -0.63], PropMat::Plain);
            for i in 0..n {
                let end = |i: i32| plane + along * ((2. * i as f32 / n as f32 - 1.) * width);
                let a = end(i) + along * 0.05;
                let b = end(i + 1) - along * 0.05;
                quad(
                    k,
                    mid,
                    [
                        a.with_y(10.26),
                        b.with_y(10.26),
                        b.with_y(11.18),
                        a.with_y(11.18),
                    ],
                    glass,
                );
            }
        }
    }
}

fn head(k: &mut Kit, lod: usize, s: &Station) {
    if s.roof == Roof::Lantern {
        lantern(k, lod);
    }
    let snow = s.depth(5.66) as f32;
    let centre = v(0., 7.17, -1.25);
    for &[(x, y), (u, w)] in s.profile.array_windows() {
        let (x, y, u, w) = (x as f32, y as f32, u as f32, w as f32);
        if s.roof == Roof::Lantern && u - x < 0.1 {
            continue;
        }
        let upper = s.roof == Roof::Lantern && y > 11. && w > 11.;
        let (span, rise) = ([x, u], [y, w]);
        let tin = rise.map(|h| h + 0.22);
        let cap = [
            tin[0] + s.depth(x.into()) as f32,
            tin[1] + s.depth(u.into()) as f32,
        ];
        if lod == 0 {
            if s.roof != Roof::Twin {
                // Set the larch ends inside the folded sheet so the red
                // edge casts a deep shadow across the face of the vault.
                for z in [[-3.76, -3.42], [0.69, 1.03]] {
                    if upper {
                        slab(k, span, [11.22; 2], rise, z, LARCH);
                        slab(
                            k,
                            [x * 1.7 / 1.63, u * 1.7 / 1.63],
                            [7.10; 2],
                            [10.26; 2],
                            z,
                            LARCH,
                        );
                    } else {
                        slab(k, span, [7.10; 2], rise, z, LARCH);
                    }
                }
            } else {
                // The back gable stops above the truss so daylight reaches
                // the machinery through both peaks.
                let cut = |a: f32, b: f32, h: f32, w: f32| {
                    if h > 8.52 {
                        a
                    } else {
                        a + (b - a) * (8.52 - h) / (w - h)
                    }
                };
                let gable = [cut(x, u, y, w), cut(u, x, w, y)];
                slab(
                    k,
                    gable,
                    [8.42; 2],
                    rise.map(|h| h.max(8.52)),
                    [-3.76, -3.42],
                    LARCH,
                );
            }
            slab(k, span, rise.map(|h| h - 0.11), rise, [-4., 1.50], LARCH);
            slab(k, span, rise, tin, [-4., 1.5], RED);
            bank(k, s, span, tin);
        } else {
            // At distance keep the whole coloured elevation. Only the
            // near roof needs the reveal against the wooden soffit.
            for z in [-4., 1.5] {
                let mut panel = |a: [f32; 2], b: [f32; 2], f| {
                    quad(
                        k,
                        centre,
                        [v(x, a[0], z), v(u, a[1], z), v(u, b[1], z), v(x, b[0], z)],
                        f,
                    )
                };
                if lod == 2 || z < 0. || s.roof != Roof::Twin {
                    if upper {
                        panel([7.1; 2], [10.26; 2], LARCH);
                        panel([11.22; 2], rise, LARCH);
                    } else {
                        panel([7.10; 2], rise, LARCH);
                    }
                }
                if lod == 1 {
                    panel(rise, tin, RED);
                    panel(tin, cap, SNOW);
                } else {
                    panel(rise, cap, RED);
                }
            }
            quad(
                k,
                v(x, 7.1, -1.),
                [
                    v(x, cap[0], -4.),
                    v(u, cap[1], -4.),
                    v(u, cap[1], 1.5),
                    v(x, cap[0], 1.5),
                ],
                SNOW,
            );
        }
    }
    let eave = s.profile[0].1 as f32;
    if lod > 0 {
        quad(
            k,
            centre,
            [
                v(-5.66, 7.1, -4.),
                v(5.66, 7.1, -4.),
                v(5.66, 7.1, 1.5),
                v(-5.66, 7.1, 1.5),
            ],
            LARCH,
        );
        for x in [-5.66, 5.66] {
            let high = eave + 0.22 + snow;
            quad(
                k,
                centre,
                [
                    v(x, 7.10, -4.),
                    v(x, 7.10, 1.5),
                    v(x, high, 1.5),
                    v(x, high, -4.),
                ],
                RED,
            );
        }
    }
    if lod < 2 {
        for x in [-5.73, 5.73] {
            let base = if s.roof != Roof::Twin { 7.10 } else { eave };
            let height = eave - base + if lod == 0 { 0.22 } else { snow + 0.32 };
            block(
                k,
                v(x, base + height * 0.5, -1.25),
                v(0.14, height, 5.50),
                RED,
            );
        }
    }
}

fn room(k: &mut Kit, lod: usize, s: &Room) {
    let edge = s.room_edge() as f32;
    let back = -6. - s.room_depth as f32;
    let roof = |x: f32| s.room_roof(x.into()) as f32;
    let x = [2.15, edge + 0.45];
    let z = [back - 0.45, -5.55];
    let tin = x.map(|x| roof(x) + 0.22);
    slab(k, x, x.map(roof), tin, z, RED);
    slab(k, x, tin, tin.map(|y| y + s.room_snow as f32), z, SNOW);
    let end = edge - 0.65;
    let width = end - 5.10;
    let mid = 5.10 + width * 0.5;
    let wall = |k: &mut Kit, x: [f32; 2], z: [f32; 2], low: f32| {
        slab(k, x, [low; 2], x.map(roof), z, LARCH)
    };
    if lod == 0 {
        wall(k, [2.60, edge], [back, back + 0.16], -0.40);
        for x in [2.60, edge - 0.16] {
            wall(k, [x, x + 0.16], [back + 0.16, -6.16], -0.40);
        }
        for (x, base) in [
            ([2.6, 3.2], -0.4),
            ([3.2, 4.4], 2.30),
            ([4.4, 5.10], -0.4),
            ([5.1, end], 2.15),
            ([end, edge], -0.4),
        ] {
            wall(k, x, [-6.16, -6.], base);
        }
        block(k, v(mid, 0.325, -6.08), v(width, 1.45, 0.16), LARCH);
    } else {
        wall(k, [2.6, edge], [back, -6.], -0.4);
    }
    if lod == 2 {
        return;
    }
    let z = if lod == 0 { -6.142 } else { -5.97 };
    block(k, v(3.80, 1.15, z - 0.025), v(1.2, 2.3, 0.05), RED);
    // A cool reflection under the lintel, with warmer light below.
    let lights = if lod == 0 { 4 } else { 2 };
    for i in 0..lights {
        let a = 5.1 + width * i as f32 / lights as f32;
        let b = 5.1 + width * (i + 1) as f32 / lights as f32;
        let first = k.mesh.vertices.len();
        let colour = (
            [0.62, 0.286 + 0.025 * (i % 2) as f32, 0.075, -0.51],
            PropMat::Plain,
        );
        quad(
            k,
            v(mid, 1.5, z - 1.),
            [v(a, 1.05, z), v(b, 1.05, z), v(b, 2.15, z), v(a, 2.15, z)],
            colour,
        );
        for p in &mut k.mesh.vertices[first..] {
            if p.position[1] > 1.5 {
                p.color = [0.13, 0.155, 0.18, -0.18];
            }
        }
        block(k, v(a, 1.60, z + 0.075), v(0.086, 1.10, 0.198), IRON);
    }
    block(k, v(end, 1.60, z + 0.075), v(0.086, 1.10, 0.198), IRON);
    if lod == 0 {
        for h in [1.04, 2.16] {
            block(k, v(mid, h, -6.02), v(width + 0.22, 0.095, 0.30), STEEL);
        }
        for x in [5.54, mid + 0.4, end - 0.50] {
            block(k, v(x, 1.175, -6.115), v(0.45, 0.25, 0.04), IRON);
        }
    }
    block(k, v(mid, 0.45, -5.58), v(width, 0.10, 0.46), LARCH);
    for x in [5.18, end - 0.08] {
        block(k, v(x, 0.15, -5.58), v(0.16, 0.5, 0.46), STEEL);
    }
    if lod == 0 {
        block(k, v(4.25, 1.08, -6.08), v(0.055, 0.36, 0.15), STEEL);
        block(k, v(mid, 0.52, -5.735), v(width - 0.03, 0.04, 0.135), SNOW);
        for x in [edge - 0.41, edge - 0.27] {
            let tip = v(x, 1.73, -5.91);
            k.bar(v(x, 0., -5.6), tip, 0.052, 0.058, 4, RED.0);
            k.bar(tip, tip + v(0., 0.12, 0.06), 0.058, 0.03, 4, RED.0);
            block(k, v(x, 0.79, -5.69), v(0.105, 0.22, 0.10), IRON);
        }
    }
}

// The right leg carries both the gable and the walk to the waxing room.
// Meet the low eave without placing a post in front of the entrance.
fn walk(k: &mut Kit, lod: usize, s: &Room) {
    let edge = s.room_edge() as f32 + 0.45;
    let skin = |x: f32| s.walk(x.into()) as f32;
    let span = [5.15, edge];
    let bottom = span.map(skin);
    let tin = bottom.map(|y| y + 0.22);
    let cap = tin.map(|y| y + s.room_snow as f32);
    let z = [-5.55, -2.51];
    if lod == 2 {
        slab(k, span, bottom, cap, z, RED);
        for z in [-5.55, -5.46] {
            k.face(
                v(5.15, 4., -5.5),
                [
                    v(5.15, s.room_roof(5.15) as f32, z),
                    v(edge, cap[1], z),
                    v(5.15, cap[0], z),
                ],
                LARCH.0,
            );
        }
    } else {
        slab(k, span, bottom, tin, z, RED);
        slab(k, span, tin, cap, z, SNOW);
        let landing = [2.16, 5.15];
        slab(k, landing, [7.02; 2], [7.24; 2], [-5.55, -3.70], RED);
        slab(k, landing, [7.24; 2], [7.48; 2], [-5.55, -3.70], SNOW);
        let wall = |x: f32| s.room_roof(x.into()) as f32 - 0.025;
        for x in [landing, [5.15, edge - 0.02]] {
            slab(k, x, x.map(wall), x.map(skin), [-5.73, -5.41], LARCH);
        }
        block(k, v(edge - 0.55, 1.30, -2.95), v(0.23, 3.4, 0.23), STEEL);
    }
}

pub(crate) fn build(k: &mut Kit, lod: usize, s: &Station) {
    let start = k.mesh.vertices.len();
    frame(k, lod);
    let first = k.mesh.vertices.len();
    head(k, lod, s);
    if s.roof == Roof::Vault {
        // Fresh boards facing the line catch warm light below the deep eave.
        for p in &mut k.mesh.vertices[first..] {
            if p.normal[2] > 0.95 && p.position[2] > 0. && p.meta[2] == PropMat::Timber as u8 as f32
            {
                p.color = [0.69, 0.283, 0.086, LARCH.0[3]];
            }
        }
    }
    truss(k, lod, s.roof);
    drive(k, lod, 7.10);
    // The shaft remains visible against the sky between wheel and soffit.
    if lod == 2 {
        for i in 0..3 {
            let point = |j: i32| {
                let (sin, cos) = (std::f32::consts::TAU * j as f32 / 3.).sin_cos();
                v(0.4 * sin, 4.76, 0.4 * cos)
            };
            let (a, b) = (point(i), point((i + 1) % 3));
            quad(
                k,
                v(0., 5., 0.),
                [a, b, b.with_y(7.10), a.with_y(7.10)],
                STEEL,
            );
        }
    }
    decks(k, lod);
    if let Some(shed) = &s.room {
        room(k, lod, shed);
        if s.roof == Roof::Twin {
            walk(k, lod, shed);
        }
    }
    // Shorter courses and finer grain on the broad gables and room walls.
    for p in &mut k.mesh.vertices[start..] {
        if p.meta[2] == PropMat::Timber as u8 as f32 {
            if s.roof != Roof::Twin && p.position[2] < -5.35 && p.normal[1].abs() < 0.1 {
                // Vertical boards on the valley shed, horizontal on the head.
                p.uv = [p.position[1] * 0.09, p.uv[0] * 15.];
            } else {
                p.uv[0] *= 3.2;
                p.uv[1] *= 1.75;
            }
        }
    }
}

#[test]
fn folded_roof_clears_the_swept_cabins_at_every_distance() {
    use firn_world::scenery::{Model, head};
    for (model, s) in [
        (Model::EastDock, &head::EAST_DOCK),
        (Model::Icehouse, &head::ICEHOUSE),
        (Model::Sugarhouse, &head::SUGARHOUSE),
        (Model::Crowbar, &head::CROWBAR),
    ] {
        for (lod, limit) in [1756, 710, 204].into_iter().enumerate() {
            let m = crate::models::scenery(model, 0, lod);
            let count = m.indices.len() / 3;
            eprintln!("{model:?} {lod}: {count} triangles");
            assert!(count <= limit);
            if model == Model::Crowbar {
                let hut = crate::models::scenery(Model::CrowbarHut, 0, lod);
                let total = count + hut.indices.len() / 3;
                eprintln!("Crowbar and hut {lod}: {total} triangles");
                assert!(total <= [1804, 738, 248][lod]);
                for p in &hut.vertices {
                    assert!(Vec3::from(p.normal).is_normalized());
                    if p.meta[2] == PropMat::Timber as u8 as f32 && p.normal[2] > 0.95 {
                        assert!((p.uv[1] - p.position[0] * 0.68).abs() < 0.001);
                    }
                }
                for (x, y) in firn_world::scenery::hut::PROFILE {
                    let cap = y as f32 + 0.18 + super::wind::depth(x as f32);
                    assert!(
                        hut.vertices
                            .iter()
                            .any(|v| (v.position[0] - x as f32).abs() < 0.001
                                && (v.position[1] - cap).abs() < 0.001)
                    );
                }
            }
            for &(x, h) in s.profile {
                let y = (h + 0.22 + s.depth(x)) as f32;
                assert!(
                    m.vertices
                        .iter()
                        .any(|p| p.position[0] == x as f32 && (p.position[1] - y).abs() < 0.05)
                );
            }
            for p in m.vertices {
                let [x, y, z] = p.position;
                assert!(Vec3::from(p.normal).is_normalized());
                assert!(
                    z < -1.305 || x.abs() < 2.2375 || x.abs() > 4.5625 || y > 5.285 + z.max(0.),
                    "{x} {y} {z}"
                );
            }
        }
    }
}
