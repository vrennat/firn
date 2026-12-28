//! Rock and ice, one metre high.
use super::kit::*;
use crate::mesh::PropMat;
use glam::Mat3;

/// The colours of the mountain's own cliffs, from its dark beds to its warm ones.
fn stone(grain: f32) -> Colour {
    mix(
        [0.03, 0.04, 0.066, 0.3],
        [0.21, 0.155, 0.118, 0.4],
        grain * grain,
    )
}
fn chalk(grain: f32) -> Colour {
    mix([0.36, 0.37, 0.42, 0.3], [0.8, 0.75, 0.64, 0.3], grain)
}
fn lava(grain: f32) -> Colour {
    mix(
        [0.012, 0.011, 0.016, 0.1],
        [0.085, 0.04, 0.032, 0.14],
        grain * grain,
    )
}
fn ice(grain: f32) -> Colour {
    mix([0.14, 0.40, 0.62, 0.08], [0.64, 0.86, 0.96, 0.15], grain)
}

/// Turned to `yaw`, its beds dipping by `dip` along x and `roll` along z.
fn pose(yaw: f32, dip: f32, roll: f32) -> Mat3 {
    Mat3::from_rotation_z(dip) * Mat3::from_rotation_x(roll) * Mat3::from_rotation_y(yaw)
}
pub fn crag(k: &mut Kit, black: bool, lod: usize) {
    let paint: fn(f32) -> Colour = if black { lava } else { stone };
    let snow = if black {
        [0.05, 0.045, 0.05, 0.5]
    } else {
        SNOW
    };
    // All its blocks come from one bed and dip the same way.
    let (dip, roll) = (k.range(-0.3, 0.3), k.range(-0.2, 0.2));
    let subdiv: usize = [2, 1, 0][lod];
    k.blob = [80, 20, 8][lod];
    let blocks = [
        (0., 0., 0.58, 0.52, 0.44),
        (-0.52, 0.06, 0.32, 0.38, 0.32),
        (0.5, -0.05, 0.38, 0.44, 0.32),
        (0.18, 0.4, 0.28, 0.22, 0.22),
        (-0.3, 0.42, 0.20, 0.16, 0.18),
    ];
    for (idx, (x, z, w, h, d)) in blocks
        .into_iter()
        .take(if lod == 0 { 5 } else { 3 })
        .enumerate()
    {
        let grow = k.range(0.85, 1.12);
        let turn = pose(k.range(-0.5, 0.5), dip, roll);
        let mid = v(x + k.range(-0.05, 0.05), h * 0.78 * grow, z);
        let s = if idx < 2 { subdiv } else { subdiv.min(1) };
        k.rooted_rock(mid, v(w, h * grow, d), turn, s, 0.18, &paint, snow, false);
    }
}
/// A split fin, with broken shoulders and scree at its foot.
pub fn fin(k: &mut Kit, shape: usize, lod: usize) {
    let subdiv = 1 - lod;
    k.blob = [80, 20][lod];
    let dip = k.range(0.16, 0.34) * if k.range(0., 1.) < 0.5 { -1. } else { 1. };
    for (x, z, width, height) in [
        (-0.58, 0.03, 0.26, 0.21),
        (-0.31, -0.09, 0.28, 0.4),
        (0.02, 0.00, 0.34, 0.57),
        (0.32, 0.11, 0.23, 0.34),
        (0.54, -0.09, 0.29, 0.29),
    ] {
        let tall = height * k.range(0.84, 1.1);
        let half = v(width, tall, k.range(0.13, 0.23));
        let turn = pose(
            k.range(-0.4, 0.4),
            dip + k.range(-0.1, 0.14),
            k.range(-0.22, 0.18),
        );
        let mid = v(x, tall * 0.8, z);
        let split = k.range(0.45, 0.83);
        k.rooted_rock(mid, half, turn, subdiv, split, &stone, SNOW, false);
    }
    for (at, half) in firn_world::scenery::scree(shape) {
        let turn = pose(k.range(-0.65, 0.65), dip * 0.6, k.range(-0.26, 0.26));
        k.rooted_rock(
            at.as_vec3(),
            half.as_vec3(),
            turn,
            subdiv,
            0.28,
            &stone,
            SNOW,
            false,
        );
    }
}
/// A tower that thins to a point.
pub fn needle(k: &mut Kit, white: bool) {
    let paint: fn(f32) -> Colour = if white { chalk } else { stone };
    let dip = k.range(-0.09, 0.09);
    // Block on block, each a little narrower and turned.
    let mut y = -0.12;
    let count = if white { 6 } else { 5 };
    for i in 0..count {
        let t = i as f32 / count as f32;
        let h = 0.12 * k.range(0.85, 1.15) * if white { 0.84 } else { 1. };
        let w = 0.18 * (1. - 0.72 * t);
        let turn = pose(k.range(0., 1.5), dip, k.range(-0.05, 0.05));
        let x = -dip * (y + h) + k.range(-0.012, 0.012);
        k.rooted_rock(
            v(x, y + h, 0.),
            v(w, h * 1.12, w * 0.9),
            turn,
            1,
            0.22,
            &paint,
            SNOW,
            false,
        );
        y += 2. * h;
    }
    for (x, z, h) in [
        (0.13, 0.06, 0.26),
        (-0.13, -0.03, 0.17),
        (0.02, -0.13, 0.12),
    ] {
        let h = h * k.range(0.8, 1.2);
        let turn = pose(k.range(0., 1.5), dip, 0.);
        k.rooted_rock(
            v(x, h * 0.75, z),
            v(0.09, h, 0.085),
            turn,
            1,
            0.45,
            &paint,
            SNOW,
            false,
        );
    }
}
/// A frozen waterfall over a band of rock 1.7 m wide. It looks along +z.
pub fn icefall(k: &mut Kit) {
    // The rock leans back into the slope and runs on at both ends.
    let blocks = [
        (-0.66, -0.08, 0.3, 0.56, 0.24),
        (-0.2, -0.08, 0.3, 0.6, 0.24),
        (0.26, -0.08, 0.3, 0.56, 0.24),
        (0.7, -0.08, 0.28, 0.52, 0.24),
        (-0.98, -0.14, 0.26, 0.38, 0.28),
        (1., -0.16, 0.26, 0.3, 0.28),
        (-0.5, -0.45, 0.4, 0.44, 0.32),
        (0.2, -0.48, 0.44, 0.46, 0.32),
        (0.72, -0.44, 0.34, 0.34, 0.3),
        (-0.1, -0.85, 0.5, 0.26, 0.34),
    ];
    for (x, z, w, h, d) in blocks {
        let half = v(w, h * k.range(0.94, 1.06), d);
        let turn = pose(k.range(-0.25, 0.25), 0.08, k.range(-0.05, 0.05));
        k.rooted_rock(v(x, h * 0.72, z), half, turn, 1, 0.1, &stone, SNOW, false);
    }
    let from = k.mesh.vertices.len();
    let bow = |x: f32| 0.2 + 0.13 * (1. - (x / 0.75).powi(2));
    // The lip it runs over is uneven and falls away to both sides.
    let lean = k.range(0., 6.);
    let lip = |x: f32| 0.99 - 0.16 * (x / 0.7).powi(4) - 0.07 * (1. + (x * 6. + lean).sin());
    // The curtain: columns grown into each other, thick where water ran for long.
    for i in 0..15 {
        let x = -0.68 + 1.36 * (i as f32 + k.range(-0.35, 0.35)) / 14.;
        let front = bow(x) + k.range(-0.05, 0.02);
        let wide = k.range(0.05, 0.095);
        let mut at = v(x, lip(x) + k.range(-0.04, 0.03), front - 0.12);
        let mut r = wide * 0.7;
        for (y, out) in [(0.72, 0.), (0.5, 0.04), (0.26, 0.05), (-0.12, 0.06)] {
            let low = v(
                x + k.range(-0.015, 0.015),
                y + k.range(-0.09, 0.09),
                front + out,
            );
            let s = wide * k.range(0.75, 1.3);
            k.smooth_bar(at, low, r, s, 8, SNOW, PropMat::Ice, [0.0, 0.0]);
            (at, r) = (low, s);
        }
    }
    // Icicles hang off the lip and off shoulders of the curtain, in clusters.
    for i in 0..30 {
        let x = -0.62 + 0.31 * (i % 5) as f32 + k.range(-0.09, 0.09);
        let high = if i < 18 { lip(x) } else { k.range(0.45, 0.7) };
        let front = bow(x) + k.range(0.02, 0.09);
        let (r, long) = (k.range(0.014, 0.032), k.range(0.12, 0.48));
        let tip = v(x, high - long, front + 0.01);
        k.smooth_bar(
            v(x, high, front - 0.03),
            tip,
            r,
            0.,
            6,
            SNOW,
            PropMat::Ice,
            [0.0, 0.0],
        );
    }
    // Where it drips, cones grow back up from the snow.
    for i in 0..6 {
        let x = -0.55 + 0.22 * i as f32 + k.range(-0.06, 0.06);
        let foot = v(x, -0.12, bow(x) + 0.1);
        let top = foot + v(0., k.range(0.22, 0.42), -0.05);
        let r = k.range(0.09, 0.14);
        k.smooth_bar(foot, top, r, r * 0.3, 8, SNOW, PropMat::Ice, [0.0, 0.0]);
    }
    // Deep in the cracks the ice is blue; what stands out is white with frost.
    for p in &mut k.mesh.vertices[from..] {
        let [x, y, z] = p.position;
        let out = ((z - bow(x) + 0.06) / 0.17).clamp(0., 1.);
        let run = 0.12 * (x * 23.).sin() * (y * 7. + x * 5.).cos();
        let frost = [0.86, 0.93, 0.98, 0.3];
        let bare = ice((0.25 + 0.6 * out + run).clamp(0., 1.));
        p.color = mix(bare, frost, (0.7 * out + run).clamp(0., 0.75));
    }
    // The frozen apron at its foot and a lip of snow over the edge.
    for i in 0..7 {
        let x = -0.6 + 0.2 * i as f32;
        let tint = mix(ice(0.8), SNOW, 0.6);
        let size = v(0.17, k.range(0.04, 0.1), 0.17);
        k.blob(v(x, -0.02, 0.4), size, tint, tint);
        let x = x * 0.8;
        let cap = v(0.15, k.range(0.05, 0.07), k.range(0.1, 0.13));
        k.blob(v(x, lip(x) - 0.03, 0.06), cap, SNOW, SNOW);
    }
}

/// Blocks broken from a glacier along its cracks: steep walls, flat tops with snow, and
/// one that has sunk and leans on the tallest.
pub fn serac(k: &mut Kit) {
    let from = k.mesh.vertices.len();
    let wall = |g: f32| mix(ice(0.2), [0.75, 0.9, 1., 0.5], g);
    let (yaw, lean) = (k.range(-0.3, 0.3), k.range(-0.08, 0.08));
    let blocks = [
        (v(-0.1, 0.46, 0.), v(0.3, 0.52, 0.29), 0., 5),
        (v(0.3, 0.26, 0.04), v(0.25, 0.36, 0.27), 0.26, 4),
        (v(-0.42, 0.16, 0.08), v(0.2, 0.24, 0.22), -0.2, 4),
        (v(0.12, 0.08, 0.36), v(0.2, 0.15, 0.13), 0.12, 3),
    ];
    for (mid, half, dip, cuts) in blocks {
        let half = half * v(1., k.range(0.9, 1.06), 1.);
        let turn = pose(yaw + k.range(-0.35, 0.35), dip + lean, k.range(-0.1, 0.1));
        k.rooted(mid, half, turn, cuts, 0.16, &wall, SNOW);
    }
    for p in &mut k.mesh.vertices[from..] {
        if p.color != SNOW {
            p.meta[2] = PropMat::Ice as u8 as f32;
        }
    }
}

/// A wind-scoured crust breaks into low flakes. The unbroken end disappears
/// into the slope and the raised end shows a thin, freshly fractured face.
pub fn lumps(k: &mut Kit, shape: usize) {
    for (at, half, yaw) in firn_world::scenery::lumps(shape) {
        let (at, half) = (at.as_vec3(), half.as_vec3());
        let turn = Mat3::from_rotation_y(yaw as f32);
        let place = |x, y, z| at + turn * (half * v(x, y, z));
        let lift = k.range(0.68, 0.96);
        let tilt = k.range(-0.21, 0.21);
        let lip = k.range(0.2, 0.47);
        let mut cap = vec![place(lip, lift, 0.)];
        let mut foot = Vec::new();
        let mut faces = Vec::new();
        // Keep the same footprint and scale as the individual crust contacts.
        const N: usize = 7;
        for i in 0..N {
            let a = (i as f32 + k.range(-0.25, 0.25)) * std::f32::consts::TAU / N as f32;
            let x = a.cos() * k.range(0.78, 1.03);
            let z = a.sin() * k.range(0.64, 1.);
            let y = lift - 0.24 - (lip - x).max(0.) * 0.74 + tilt * z + k.range(-0.13, 0.13);
            cap.push(place(x, y, z));
            foot.push(place(x * 1.1, -1.25, z * 1.18));
            faces.push([0, 1 + (i + 1) % N, 1 + i]);
        }
        k.snow(&cap, &faces, |i| cap[i].y < 0.);
        let inside = place(0., -0.65, 0.);
        for i in 0..N {
            let j = (i + 1) % N;
            let shade = mix([0.70, 0.80, 0.88, 0.6], SNOW, k.range(0.1, 0.7));
            k.quad(inside, [cap[i + 1], foot[i], foot[j], cap[j + 1]], shade);
            k.face(inside, [place(0., -1.25, 0.), foot[i], foot[j]], SNOW);
        }
    }
}

/// Flat stones piled up by hand, 1.3 m high in metres.
pub fn cairn(k: &mut Kit, sunk: f32) {
    let grey = |g: f32| mix(MASONRY, SILVER, g);
    let mut y = -0.25 - sunk;
    let mut r = 0.8;
    while r > 0.16 {
        let n = if r > 0.5 {
            4
        } else if r > 0.32 {
            3
        } else {
            1
        };
        let h = k.range(0.12, 0.17);
        for i in 0..n {
            let a = (i as f32 + k.range(-0.15, 0.15)) * std::f32::consts::TAU / n as f32 + y * 5.;
            let out = if n == 1 { 0. } else { r * 0.52 };
            let turn = pose(a, k.range(-0.09, 0.09), k.range(-0.09, 0.09));
            let half = v(r * 0.62, h, r * 0.5);
            let mid = v(a.cos() * out, y + h, a.sin() * out);
            if y < 0.1 {
                k.rooted(mid, half, turn, 6, 0., &grey, SNOW);
            } else {
                k.chunk(mid, half, turn, 6, 0., &grey, SNOW);
            }
        }
        y += 1.8 * h;
        r *= 0.8;
    }
}
