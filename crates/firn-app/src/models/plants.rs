//! Trees and undergrowth, one metre high unless it says otherwise.
use super::kit::*;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

fn level(a: f32) -> Vec3 {
    v(a.cos(), 0., a.sin())
}

/// A squat fir that the wind has bent to one side, half buried.
pub fn dwarf(k: &mut Kit, lod: usize) {
    k.bar(v(0., -0.3, 0.), v(0.1, 0.8, 0.), 0.05, 0.02, 5, BARK);
    for i in 0..7 {
        let t = i as f32 / 6.;
        let y = 0.1 + 0.68 * t;
        let r = 0.62 * (1. - 0.78 * t) * k.range(0.85, 1.15);
        let lee = 0.34 * (1. - 0.5 * t);
        let mid = v(lee * r + 0.1 * t, y, 0.);
        let size = v(r, 0.17, r * 0.72);
        k.blob(mid, size, if i % 3 == 1 { PINE } else { SNOW }, PINE);
        // Twigs that stick out on the lee side.
        for _ in 0..if lod == 0 { 3 } else { 0 } {
            let a = k.range(-1.1, 1.1);
            let tip = mid + level(a) * r * k.range(1.1, 1.45) - Vec3::Y * 0.05;
            k.bar(mid, tip, 0.05, 0., 3, PINE);
        }
    }
    k.blob(v(0.13, 0.88, 0.), v(0.12, 0.14, 0.11), SNOW, PINE);
}

/// Bare alder twigs that the snow has not buried.
pub fn bush(k: &mut Kit, lod: usize) {
    for i in 0..11 {
        let a = i as f32 * 2.4 + k.range(-0.3, 0.3);
        let out = k.range(0.12, 0.62);
        let tip = level(a) * out + v(0., k.range(0.55, 1.05), 0.);
        let bend = level(a) * out * 0.35 + v(0., tip.y * 0.55, 0.);
        k.bar(level(a) * 0.05 - Vec3::Y * 0.3, bend, 0.022, 0.016, 3, TWIG);
        k.bar(bend, tip, 0.016, 0., 3, TWIG);
        for _ in 0..if lod == 0 { 2 } else { 0 } {
            let b = a + k.range(-1.4, 1.4);
            let from = bend.lerp(tip, k.range(0., 0.5));
            let end = from + level(b) * 0.2 + Vec3::Y * k.range(0.1, 0.26);
            k.bar(from, end, 0.012, 0., 3, TWIG);
        }
    }
    k.blob(v(0., 0.02, 0.), v(0.42, 0.16, 0.42), SNOW, SNOW);
}

pub fn straw(k: &mut Kit) {
    for i in 0..13 {
        let a = i as f32 * 2.4;
        let from = level(a) * k.range(0.02, 0.24);
        let lean = level(a + k.range(-0.6, 0.6)) * k.range(0.1, 0.5) + v(0.18, 0., 0.);
        let tip = from + lean + v(0., k.range(0.5, 1.), 0.);
        let side = level(a + 1.57) * 0.022;
        k.sheet([from - side, from + side, tip, tip], STRAW);
    }
}

/// A dead trunk, silver with age, broken off at the top.
pub fn snag(k: &mut Kit, lod: usize) {
    let crook = v(k.range(-0.05, 0.05), 0.5, k.range(-0.05, 0.05));
    let top = v(crook.x * 2.2, 0.97, crook.z * 2.2);
    k.bar(v(0., -0.1, 0.), crook, 0.05, 0.034, 6, SILVER);
    k.bar(crook, top, 0.034, 0.016, 6, SILVER);
    k.bar(
        top - Vec3::Y * 0.02,
        top + v(0.012, 0.05, 0.),
        0.014,
        0.,
        4,
        SILVER,
    );
    for i in 0..9 {
        let t = 0.24 + 0.075 * i as f32;
        let from = if t < 0.5 {
            crook * (t / 0.5)
        } else {
            crook.lerp(top, (t - 0.5) / 0.47)
        };
        let a = i as f32 * 2.4 + k.range(-0.4, 0.4);
        let long = k.range(0.05, 0.24) * (1.15 - t);
        let elbow = from + level(a) * long * 0.7 + Vec3::Y * long * k.range(-0.2, 0.35);
        k.bar(from, elbow, 0.011, 0.007, 4, SILVER);
        let end = elbow + level(a + 0.7) * long * 0.5 + Vec3::Y * long * 0.5;
        if lod > 0 {
            continue;
        }
        k.bar(elbow, end, 0.007, 0., 3, SILVER);
        if i % 2 == 0 {
            k.blob(
                from.lerp(elbow, 0.6) + Vec3::Y * 0.012,
                v(long * 0.3, 0.009, 0.013),
                SNOW,
                SNOW,
            );
        }
    }
}

/// An old stone pine that stands alone: thick, crooked, with a broad, open crown.
pub fn old_pine(k: &mut Kit, lod: usize) {
    let mut at = v(0., -0.12, 0.);
    let mut r = 0.075;
    for (i, step) in [
        v(0.03, 0.3, 0.01),
        v(-0.05, 0.24, 0.03),
        v(0.04, 0.22, -0.03),
    ]
    .into_iter()
    .enumerate()
    {
        let next = at + step;
        k.bar(at, next, r, r * 0.76, 7, BARK);
        if i > 0 {
            for j in 0..4 {
                let a = j as f32 * TAU / 4. + i as f32 * 0.9 + k.range(-0.3, 0.3);
                let long = k.range(0.2, 0.36) * (1.2 - 0.25 * i as f32);
                let from = at.lerp(next, k.range(0.1, 0.9));
                let tip = from + level(a) * long + Vec3::Y * long * k.range(0.05, 0.4);
                k.bar(from, tip, r * 0.34, r * 0.16, 4, BARK);
                tuft(k, tip, long * 0.5, lod);
                let near = from.lerp(tip, 0.55) + Vec3::Y * 0.03;
                tuft(k, near, long * 0.36, lod);
            }
        }
        at = next;
        r *= 0.76;
    }
    k.bar(at, at + v(0., 0.14, 0.), r, r * 0.4, 5, BARK);
    for (x, y, z, s) in [
        (0., 0.18, 0., 0.15),
        (0.12, 0.08, 0.05, 0.13),
        (-0.11, 0.1, -0.04, 0.14),
    ] {
        tuft(k, at + v(x, y, z), s, lod);
    }
    // One dead limb low down.
    k.bar(
        v(0.01, 0.17, 0.),
        v(-0.22, 0.24, 0.1),
        0.02,
        0.006,
        4,
        SILVER,
    );
}
/// Needles in a clump with snow lying on it.
fn tuft(k: &mut Kit, at: Vec3, s: f32, lod: usize) {
    k.blob(at, v(s, s * 0.5, s * 0.86), PINE, PINE);
    k.blob(
        at + Vec3::Y * s * 0.3,
        v(s * 0.82, s * 0.32, s * 0.7),
        SNOW,
        SNOW,
    );
    for i in 0..if lod == 0 { 5 } else { 0 } {
        let a = i as f32 * TAU / 5. + s * 40.;
        let from = at + level(a) * s * 0.7;
        k.bar(
            from,
            from + level(a) * s * 0.5 - Vec3::Y * s * 0.16,
            s * 0.14,
            0.,
            3,
            PINE,
        );
    }
}

/// White bark with dark marks, bare twigs with snow on them.
pub fn birch(k: &mut Kit, lod: usize) {
    let bark = [0.74, 0.72, 0.68, 0.3];
    let mark = [0.05, 0.045, 0.05, 0.];
    if lod == 3 {
        // A whole hillside of them: a stem and four frosted fans.
        k.bar(v(0., -0.05, 0.), v(0., 0.96, 0.), 0.034, 0.008, 3, bark);
        for i in 0..4 {
            let side = level(i as f32 * 1.57 + k.range(-0.3, 0.3));
            let low = k.range(0.28, 0.4);
            let tip = side * k.range(0.17, 0.22) + Vec3::Y * k.range(0.62, 0.72);
            let top = Vec3::Y * k.range(0.9, 1.);
            let hidden = side.cross(Vec3::Y);
            for s in [-1., 1.] {
                k.face(hidden * s, [Vec3::Y * low, tip, top], mix(TWIG, SNOW, 0.35));
            }
        }
        return;
    }
    // From afar twigs, snow and marks blend into one tone each.
    let sides = [6, 4, 3][lod];
    let fat = [1., 1.25, 1.6][lod];
    let lean = v(k.range(-0.06, 0.06), 0., k.range(-0.06, 0.06));
    let at = |t: f32| v(0., t, 0.) + lean * t * t * 1.6;
    let thick = |t: f32| 0.017 * (1. - 0.82 * t);
    let mut t = -0.08;
    while t < 0.93 {
        let next = t + if lod == 2 {
            0.51
        } else {
            k.range(0.05, 0.1) * [1., 2.][lod]
        };
        k.bar(
            at(t),
            at(next),
            thick(t.max(0.)),
            thick(next.min(1.)),
            sides,
            bark,
        );
        t = next;
        if lod < 2 {
            let r = thick(next) * 1.05;
            k.bar(at(next), at(next + 0.006), r, r, sides, mark);
            t += 0.006;
        }
    }
    let count = [15, 13, 8][lod];
    for i in 0..count {
        let t = 0.3 + 0.62 * i as f32 / (count - 1) as f32;
        let a = i as f32 * 2.4 + k.range(-0.3, 0.3);
        let long = (0.3 * (1.12 - t)).max(0.07) * k.range(0.75, 1.2);
        let from = at(t);
        let elbow = from + level(a) * long * 0.55 + Vec3::Y * long * 0.7;
        let tip = elbow + level(a) * long * 0.5 + Vec3::Y * long * 0.25;
        if lod == 2 {
            let side = level(a + 1.57) * long * 0.24;
            k.face(
                from - side,
                [from, elbow + side, tip],
                mix(TWIG, SNOW, 0.35),
            );
            k.face(
                from + side,
                [from, tip, elbow - side],
                mix(TWIG, SNOW, 0.35),
            );
            continue;
        }
        k.bar(from, elbow, 0.0055 * fat, 0.0035 * fat, 3, mark);
        k.bar(elbow, tip, 0.0035 * fat, 0., 3, TWIG);
        for (turn, reach, rise) in [(0.9, 0.45, -0.08), (-0.8, 0.4, 0.2)] {
            let end = elbow + level(a + turn) * long * reach + Vec3::Y * long * rise;
            k.bar(elbow, end, 0.003 * fat, 0., 3, TWIG);
        }
        if lod == 0 {
            let mid = from.lerp(elbow, 0.75) + Vec3::Y * 0.006;
            k.blob(mid, v(long * 0.24, 0.006, 0.008), SNOW, SNOW);
            let end = elbow.lerp(tip, 0.6) + Vec3::Y * 0.005;
            k.blob(end, v(long * 0.2, 0.006, 0.01), SNOW, SNOW);
        }
    }
}

/// A fallen trunk, seven metres long at size 1, with its roots in the air.
pub fn log(k: &mut Kit) {
    let (a, b) = (v(-3.4, 0.25, 0.), v(3.4, 0.22, 0.));
    k.bar(a, b, 0.34, 0.2, 7, BARK);
    let drift = [v(-3.2, 0.42, 0.), v(3.2, 0.32, 0.)];
    k.bar(drift[0], drift[1], 0.27, 0.16, 6, SNOW);
    for i in 0..7 {
        let t = i as f32 * TAU / 7.;
        let out = v(
            -3.5 - k.range(0.1, 0.5),
            0.25 + t.sin() * 0.9,
            t.cos() * 0.9,
        );
        k.bar(a, out, 0.13, 0.02, 4, TWIG);
    }
    for i in 0..6 {
        let from = a.lerp(b, 0.35 + 0.1 * i as f32);
        let side = if i % 2 == 0 { 1. } else { -1. };
        let tip = from + v(0.3, k.range(0.5, 1.1), side * k.range(0.3, 0.9));
        k.bar(from, tip, 0.05, 0.01, 4, SILVER);
    }
}

/// Sawn off, half a metre high at size 1.
pub fn stump(k: &mut Kit) {
    k.bar(v(0., -0.4, 0.), v(0., 0.45, 0.), 0.42, 0.33, 7, BARK);
    k.blob(v(0., 0.52, 0.), Vec3::new(0.38, 0.17, 0.38), SNOW, SNOW);
    for i in 0..4 {
        let d = Vec2::from_angle(i as f32 * 1.6);
        k.bar(
            v(0., 0.2, 0.),
            v(d.x * 0.7, -0.2, d.y * 0.7),
            0.13,
            0.05,
            4,
            BARK,
        );
    }
}
