//! Trees and undergrowth, one metre high unless it says otherwise.
use super::kit::*;
use crate::mesh::PropMat;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

fn level(a: f32) -> Vec3 {
    v(a.cos(), 0., a.sin())
}

/// A squat fir that the wind has bent to one side, half buried.
pub fn dwarf(k: &mut Kit, lod: usize) {
    k.smooth_bar(v(0., -0.3, 0.), v(0.1, 0.8, 0.), 0.05, 0.02, 6, BARK, PropMat::Bark, [0.0, 0.35]);
    for i in 0..7 {
        let t = i as f32 / 6.;
        let y = 0.1 + 0.68 * t;
        let r = 0.62 * (1. - 0.78 * t) * k.range(0.85, 1.15);
        let lee = 0.34 * (1. - 0.5 * t);
        let mid = v(lee * r + 0.1 * t, y, 0.);
        // Recessed inner snow/needle core so feathery alpha-tested spruce fronds define the silhouette.
        let size = v(r * 0.68, 0.13, r * 0.52);
        k.blob(mid, size, if i % 3 == 1 { PINE } else { SNOW }, PINE);
        // Flexible spruce sprays fanning leeward so skiers brush right through krummholz.
        let cards = if lod == 0 { 6 } else { 3 };
        for c in 0..cards {
            let a = -1.6 + 3.2 * (c as f32 + 0.5) / cards as f32 + k.range(-0.22, 0.22);
            let reach = r * if a.abs() < 1.0 { k.range(1.15, 1.55) } else { k.range(0.82, 1.10) };
            let tip = mid + level(a) * reach - Vec3::Y * 0.06;
            let roll = k.range(-0.4, 0.4);
            k.foliage_card(mid, tip, r * 0.48, roll, PINE, 0.0, [0.35, 1.0]);
        }
    }
    k.blob(v(0.13, 0.86, 0.), v(0.09, 0.11, 0.09), SNOW, PINE);
}

/// Bare alder twigs that the snow has not buried — high flex so skiers sweep straight through them.
pub fn bush(k: &mut Kit, lod: usize) {
    for i in 0..11 {
        let a = i as f32 * 2.4 + k.range(-0.3, 0.3);
        let out = k.range(0.12, 0.62);
        let tip = level(a) * out + v(0., k.range(0.55, 1.05), 0.);
        let bend = level(a) * out * 0.35 + v(0., tip.y * 0.55, 0.);
        k.smooth_bar(level(a) * 0.05 - Vec3::Y * 0.3, bend, 0.022, 0.015, 4, TWIG, PropMat::Bark, [0.0, 0.5]);
        k.smooth_bar(bend, tip, 0.015, 0., 4, TWIG, PropMat::Bark, [0.5, 1.0]);
        if lod == 0 {
            let roll = k.range(-0.5, 0.5);
            k.foliage_card(bend, tip + Vec3::Y * 0.08, 0.22, roll, TWIG, 3.0, [0.45, 1.0]);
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
        k.foliage_card(from, tip, 0.09, a, STRAW, 3.0, [0.15, 1.0]);
    }
}

/// A dead trunk, silver with age, broken off at the top.
pub fn snag(k: &mut Kit, lod: usize) {
    let crook = v(k.range(-0.05, 0.05), 0.5, k.range(-0.05, 0.05));
    let top = v(crook.x * 2.2, 0.97, crook.z * 2.2);
    k.smooth_bar(v(0., -0.1, 0.), crook, 0.05, 0.034, 7, SILVER, PropMat::Bark, [0.0, 0.0]);
    k.smooth_bar(crook, top, 0.034, 0.016, 7, SILVER, PropMat::Bark, [0.0, 0.0]);
    k.smooth_bar(
        top - Vec3::Y * 0.02,
        top + v(0.012, 0.05, 0.),
        0.014,
        0.,
        5,
        SILVER,
        PropMat::Bark,
        [0.0, 0.0],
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
        k.smooth_bar(from, elbow, 0.011, 0.007, 4, SILVER, PropMat::Bark, [0.0, 0.2]);
        let end = elbow + level(a + 0.7) * long * 0.5 + Vec3::Y * long * 0.5;
        if lod > 0 {
            continue;
        }
        k.smooth_bar(elbow, end, 0.007, 0., 4, SILVER, PropMat::Bark, [0.2, 0.45]);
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
        k.smooth_bar(at, next, r, r * 0.76, 8, BARK, PropMat::Bark, [0.0, 0.0]);
        if i > 0 {
            for j in 0..4 {
                let a = j as f32 * TAU / 4. + i as f32 * 0.9 + k.range(-0.3, 0.3);
                let long = k.range(0.2, 0.36) * (1.2 - 0.25 * i as f32);
                let from = at.lerp(next, k.range(0.1, 0.9));
                let tip = from + level(a) * long + Vec3::Y * long * k.range(0.05, 0.4);
                k.smooth_bar(from, tip, r * 0.34, r * 0.16, 5, BARK, PropMat::Bark, [0.0, 0.35]);
                tuft(k, tip, long * 0.54, lod);
                let near = from.lerp(tip, 0.55) + Vec3::Y * 0.03;
                tuft(k, near, long * 0.38, lod);
            }
        }
        at = next;
        r *= 0.76;
    }
    k.smooth_bar(at, at + v(0., 0.14, 0.), r, r * 0.4, 6, BARK, PropMat::Bark, [0.0, 0.1]);
    for (x, y, z, s) in [
        (0., 0.18, 0., 0.16),
        (0.12, 0.08, 0.05, 0.14),
        (-0.11, 0.1, -0.04, 0.15),
    ] {
        tuft(k, at + v(x, y, z), s, lod);
    }
    // One dead limb low down.
    k.smooth_bar(
        v(0.01, 0.17, 0.),
        v(-0.22, 0.24, 0.1),
        0.02,
        0.006,
        5,
        SILVER,
        PropMat::Bark,
        [0.0, 0.2],
    );
}
/// Needles in a clump with snow lying on it and radiating airy pine spray cards.
fn tuft(k: &mut Kit, at: Vec3, s: f32, lod: usize) {
    k.blob(at, v(s * 0.85, s * 0.42, s * 0.74), PINE, PINE);
    k.blob(
        at + Vec3::Y * s * 0.28,
        v(s * 0.78, s * 0.28, s * 0.68),
        SNOW,
        SNOW,
    );
    let cards = if lod == 0 { 6 } else { 3 };
    for i in 0..cards {
        let a = i as f32 * TAU / cards as f32 + s * 40.;
        let root = at + level(a) * s * 0.25;
        let tip = at + level(a) * s * 1.25 - Vec3::Y * s * 0.14;
        let roll = k.range(-0.35, 0.35);
        k.foliage_card(root, tip, s * 0.58, roll, PINE, 1.0, [0.3, 1.0]);
    }
}

/// White bark with dark marks, bare frosted winter birch twigs.
pub fn birch(k: &mut Kit, lod: usize) {
    let bark = [0.74, 0.72, 0.68, 0.3];
    let mark = [0.05, 0.045, 0.05, 0.];
    if lod == 3 {
        // A whole hillside of them: a stem and frosted twig cards.
        k.smooth_bar(v(0., -0.05, 0.), v(0., 0.96, 0.), 0.032, 0.008, 4, bark, PropMat::Bark, [0.0, 0.2]);
        for i in 0..4 {
            let side = level(i as f32 * 1.57 + k.range(-0.3, 0.3));
            let root = Vec3::Y * k.range(0.32, 0.44);
            let tip = side * k.range(0.20, 0.26) + Vec3::Y * k.range(0.86, 0.98);
            k.foliage_card(root, tip, 0.18, 0.2, TWIG, 3.0, [0.25, 0.95]);
        }
        return;
    }
    let sides = [7, 5, 4][lod];
    let fat = [1., 1.25, 1.55][lod];
    let lean = v(k.range(-0.06, 0.06), 0., k.range(-0.06, 0.06));
    let at = |t: f32| v(0., t, 0.) + lean * t * t * 1.6;
    let thick = |t: f32| 0.017 * (1. - 0.82 * t);
    let mut t = -0.08;
    while t < 0.93 {
        let next = t + if lod == 2 {
            0.51
        } else {
            k.range(0.06, 0.12) * [1., 1.8][lod]
        };
        k.smooth_bar(
            at(t),
            at(next),
            thick(t.max(0.)),
            thick(next.min(1.)),
            sides,
            bark,
            PropMat::Bark,
            [0.0, 0.15 * next.max(0.0)],
        );
        t = next;
        if lod < 2 {
            let r = thick(next) * 1.04;
            k.smooth_bar(at(next), at(next + 0.007), r, r, sides, mark, PropMat::Bark, [0.0, 0.0]);
            t += 0.007;
        }
    }
    let count = [15, 12, 8][lod];
    for i in 0..count {
        let t = 0.28 + 0.64 * i as f32 / (count - 1) as f32;
        let a = i as f32 * 2.4 + k.range(-0.3, 0.3);
        let long = (0.31 * (1.12 - t)).max(0.08) * k.range(0.75, 1.2);
        let from = at(t);
        let elbow = from + level(a) * long * 0.55 + Vec3::Y * long * 0.68;
        let tip = elbow + level(a) * long * 0.55 + Vec3::Y * long * 0.28;
        if lod == 2 {
            let roll = k.range(-0.4, 0.4);
            k.foliage_card(from, tip, long * 0.42, roll, TWIG, 3.0, [0.25, 0.95]);
            continue;
        }
        k.smooth_bar(from, elbow, 0.0055 * fat, 0.0035 * fat, 4, mark, PropMat::Bark, [0.15, 0.55]);
        k.smooth_bar(elbow, tip, 0.0035 * fat, 0., 3, TWIG, PropMat::Bark, [0.55, 1.0]);
        // Fine frosted birch twig cards give dense delicate winter branch filigree.
        let roll = k.range(-0.6, 0.6);
        k.foliage_card(
            from.lerp(elbow, 0.4),
            tip + Vec3::Y * 0.04,
            long * 0.46,
            roll,
            TWIG,
            3.0,
            [0.35, 1.0],
        );
    }
}

/// A fallen trunk, seven metres long at size 1, with its roots in the air.
pub fn log(k: &mut Kit) {
    let (a, b) = (v(-3.4, 0.25, 0.), v(3.4, 0.22, 0.));
    k.smooth_bar(a, b, 0.34, 0.2, 9, BARK, PropMat::Bark, [0.0, 0.0]);
    let drift = [v(-3.2, 0.42, 0.), v(3.2, 0.32, 0.)];
    k.smooth_bar(drift[0], drift[1], 0.27, 0.16, 7, SNOW, PropMat::Snow, [0.0, 0.0]);
    for i in 0..7 {
        let t = i as f32 * TAU / 7.;
        let out = v(
            -3.5 - k.range(0.1, 0.5),
            0.25 + t.sin() * 0.9,
            t.cos() * 0.9,
        );
        k.smooth_bar(a, out, 0.13, 0.02, 5, TWIG, PropMat::Bark, [0.0, 0.1]);
    }
    for i in 0..6 {
        let from = a.lerp(b, 0.35 + 0.1 * i as f32);
        let side = if i % 2 == 0 { 1. } else { -1. };
        let tip = from + v(0.3, k.range(0.5, 1.1), side * k.range(0.3, 0.9));
        k.smooth_bar(from, tip, 0.05, 0.01, 4, SILVER, PropMat::Bark, [0.0, 0.25]);
    }
}

/// Sawn off, half a metre high at size 1.
pub fn stump(k: &mut Kit) {
    k.smooth_bar(v(0., -0.4, 0.), v(0., 0.45, 0.), 0.42, 0.33, 9, BARK, PropMat::Bark, [0.0, 0.0]);
    k.blob(v(0., 0.52, 0.), Vec3::new(0.38, 0.17, 0.38), SNOW, SNOW);
    for i in 0..4 {
        let d = Vec2::from_angle(i as f32 * 1.6);
        k.smooth_bar(
            v(0., 0.2, 0.),
            v(d.x * 0.7, -0.2, d.y * 0.7),
            0.13,
            0.05,
            5,
            BARK,
            PropMat::Bark,
            [0.0, 0.0],
        );
    }
}
