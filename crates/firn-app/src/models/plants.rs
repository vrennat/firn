//! Trees and undergrowth, one metre high unless it says otherwise.
use super::kit::*;
use crate::mesh::PropMat;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

fn level(a: f32) -> Vec3 {
    v(a.cos(), 0., a.sin())
}

/// A gnarled wind-swept alpine krummholz pine, leaning leeward with dense 3D
/// multi-angled needle clusters and soft organic snow pillows.
pub fn dwarf(k: &mut Kit, lod: usize) {
    k.blob = [80, 20, 20, 8][lod];
    // Gnarled curving multi-segment trunk leaning gently leeward (+X).
    let spine = [
        (v(0.0, -0.25, 0.0), 0.058),
        (v(0.06, 0.14, 0.01), 0.048),
        (v(0.15, 0.42, -0.02), 0.036),
        (v(0.22, 0.66, 0.01), 0.024),
        (v(0.26, 0.84, 0.0), 0.012),
    ];
    let far = [spine[0], spine[4]];
    let stem = if lod == 3 { &far[..] } else { &spine[..] };
    for pair in stem.windows(2) {
        k.smooth_bar(
            pair[0].0,
            pair[1].0,
            pair[0].1,
            pair[1].1,
            if lod == 3 { 3 } else { 6 },
            BARK,
            PropMat::Bark,
            [0.0, 0.25],
        );
    }

    // Sweeping gnarled primary limbs fanning mostly leeward (+X) and outward.
    let limbs: [(usize, f32, f32, f32); 9] = [
        (1, 0.0, 0.56, 0.10),
        (1, 0.78, 0.48, 0.08),
        (1, -0.82, 0.50, 0.08),
        (1, 2.35, 0.28, 0.06),
        (2, 0.28, 0.50, 0.12),
        (2, -0.35, 0.46, 0.11),
        (2, 1.35, 0.34, 0.10),
        (2, -1.40, 0.32, 0.10),
        (3, 0.12, 0.34, 0.12),
    ];

    for (idx, &(node, base_ang, base_len, lift)) in limbs.iter().enumerate() {
        let root = spine[node].0;
        let a = base_ang + k.range(-0.22, 0.22);
        let len = base_len * k.range(0.86, 1.14);
        let dir = level(a);
        let elbow = root + dir * (len * 0.55) + Vec3::Y * (lift * 0.7 + k.range(-0.03, 0.04));
        let tip = root + dir * len + Vec3::Y * (lift * 0.35 + k.range(-0.04, 0.05));
        let r0 = spine[node].1 * 0.58;
        if lod == 3 {
            // As wide as the clump with its needles.
            let mid = elbow.lerp(tip, 0.55);
            k.blob(mid, v(len * 0.5, len * 0.14, len * 0.46), SNOW, PINE);
            continue;
        }
        k.smooth_bar(
            root,
            elbow,
            r0,
            r0 * 0.62,
            5,
            BARK,
            PropMat::Bark,
            [0.1, 0.45],
        );
        if lod == 2 {
            // One clump for the whole limb.
            let mid = elbow.lerp(tip, 0.55);
            k.blob(mid, v(len * 0.4, len * 0.11, len * 0.36), SNOW, PINE);
            for turn in [-0.8, 0.8] {
                let out = level(a + turn);
                let (root, tip) = (mid - out * len * 0.2, mid + out * len * 0.62);
                k.foliage_card(root, tip, len * 0.26, turn * 0.7, PINE, 0.0, [0.35, 1.0]);
            }
            continue;
        }
        k.smooth_bar(
            elbow,
            tip,
            r0 * 0.62,
            r0 * 0.22,
            4,
            BARK,
            PropMat::Bark,
            [0.45, 0.85],
        );

        // Place natural bushy 3D bough clusters at mid-limb and tip (crossed rolls & varied pitches).
        for &(center, sz) in &[(elbow, len * 0.42), (tip, len * 0.52)] {
            // Subtle flat inner needle core + thin draped snow drift (no round muffin domes).
            k.blob(
                center - Vec3::Y * (sz * 0.04),
                v(sz * 0.44, sz * 0.14, sz * 0.38),
                PINE,
                PINE,
            );
            if idx % 3 != 2 {
                k.blob(
                    center + Vec3::Y * (sz * 0.07),
                    v(sz * 0.46, sz * 0.085, sz * 0.38),
                    SNOW,
                    PINE,
                );
            }
            let sprays = if lod == 0 { 6 } else { 3 };
            for s in 0..sprays {
                let sa = a + (s as f32 / sprays as f32 - 0.5) * 2.8 + k.range(-0.32, 0.32);
                let pitch = k.range(-0.22, 0.22);
                let s_dir = (level(sa) + Vec3::Y * pitch).normalize();
                let s_len = sz * k.range(0.95, 1.48);
                let roll = if s % 2 == 0 {
                    k.range(0.32, 0.95)
                } else {
                    k.range(-0.95, -0.32)
                };
                let layer = if (idx + s) % 4 == 0 { 2.0 } else { 0.0 };
                k.foliage_card(
                    center - s_dir * (s_len * 0.22),
                    center + s_dir * s_len,
                    sz * 0.48,
                    roll,
                    PINE,
                    layer,
                    [0.35, 1.0],
                );
            }
        }
    }

    // Wind-flagged crown tuft at top of trunk.
    let top = spine[4].0;
    k.blob(top + v(0.02, 0.02, 0.0), v(0.11, 0.045, 0.09), SNOW, PINE);
    if lod == 3 {
        return;
    }
    for s in 0..5 {
        let sa = -1.2 + s as f32 * 0.62 + k.range(-0.2, 0.2);
        let tip = top + level(sa) * k.range(0.20, 0.30) + Vec3::Y * k.range(-0.04, 0.09);
        let roll = if s % 2 == 0 { 0.55 } else { -0.55 };
        k.foliage_card(top - Vec3::Y * 0.03, tip, 0.14, roll, PINE, 0.0, [0.4, 1.0]);
    }
}

// Stem count, spread, height and lean. The whole clump turns with its placement.
pub(super) const ALDERS: [(usize, f32, f32, f32); 5] = [
    (8, 0.62, 0.74, 0.04),
    (11, 0.43, 0.94, -0.10),
    (9, 0.56, 0.86, -0.06),
    (7, 0.30, 1.05, 0.06),
    (9, 0.39, 0.86, 0.21),
];

/// Bare alder twigs that the snow has not buried — high flex so skiers sweep straight through them.
pub fn bush(k: &mut Kit, shape: usize, lod: usize) {
    let (stems, spread, height, lean) = ALDERS[shape];
    for i in 0..stems {
        let a = i as f32 * 2.4 + k.range(-0.3, 0.3);
        let reach = level(a) * k.range(0.4 * spread, spread);
        let tip = reach + v(lean, height * k.range(0.60, 1.), 0.);
        let bend = reach * 0.35 + v(lean * 0.6, tip.y * 0.55, 0.);
        k.smooth_bar(
            level(a) * 0.05 - Vec3::Y * 0.3,
            bend,
            0.022,
            0.015,
            4,
            TWIG,
            PropMat::Bark,
            [0.0, 0.5],
        );
        k.smooth_bar(bend, tip, 0.015, 0., 4, TWIG, PropMat::Bark, [0.5, 1.0]);
        // Keep the following stems in place when the fine twigs drop out.
        let roll = k.range(-0.5, 0.5);
        if lod == 0 {
            k.foliage_card(
                bend,
                tip + Vec3::Y * 0.08,
                0.22,
                roll,
                TWIG,
                3.0,
                [0.45, 1.0],
            );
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
    let sides = [7, 7, 3, 3][lod];
    let foot = v(0., -0.1, 0.);
    let tip = top + v(0.012, 0.05, 0.);
    let trunk = [
        (foot, crook, 0.05, 0.034, sides),
        (crook, top, 0.034, 0.016, sides),
        (top - Vec3::Y * 0.02, tip, 0.014, 0., sides.min(5)),
    ];
    let whole = [(foot, top, 0.05, 0.012, sides)];
    for &(from, to, r, s, sides) in if lod == 3 { &whole[..] } else { &trunk } {
        k.smooth_bar(from, to, r, s, sides, SILVER, PropMat::Bark, [0.0, 0.0]);
    }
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
        if lod >= 2 {
            // Upright, as it is looked at from the side.
            if lod == 2 || i % 2 == 0 {
                let half = Vec3::Y * [0.016, 0.022][lod - 2];
                k.face(-level(a), [from + half, from - half, elbow], SILVER);
            }
            continue;
        }
        k.smooth_bar(
            from,
            elbow,
            0.011,
            0.007,
            4,
            SILVER,
            PropMat::Bark,
            [0.0, 0.2],
        );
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
    k.blob = [80, 20, 20, 20, 8][lod];
    // Round enough for the size it is seen at.
    let sides = [8, 6, 4, 3, 3][lod];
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
        if lod < 4 {
            k.smooth_bar(
                at,
                next,
                r,
                r * 0.76,
                sides,
                BARK,
                PropMat::Bark,
                [0.0, 0.0],
            );
        }
        if i > 0 {
            for j in 0..4 {
                let a = j as f32 * TAU / 4. + i as f32 * 0.9 + k.range(-0.3, 0.3);
                let long = k.range(0.2, 0.36) * (1.2 - 0.25 * i as f32);
                let from = at.lerp(next, k.range(0.1, 0.9));
                let tip = from + level(a) * long + Vec3::Y * long * k.range(0.05, 0.4);
                if lod >= 2 {
                    if lod == 2 || j % 2 == 0 {
                        clump(k, from.lerp(tip, 0.8), long * 0.62, lod);
                    }
                    continue;
                }
                k.smooth_bar(
                    from,
                    tip,
                    r * 0.34,
                    r * 0.16,
                    5,
                    BARK,
                    PropMat::Bark,
                    [0.0, 0.35],
                );
                tuft(k, tip, long * 0.54, lod);
                let near = from.lerp(tip, 0.55) + Vec3::Y * 0.03;
                tuft(k, near, long * 0.38, lod);
            }
        }
        at = next;
        r *= 0.76;
    }
    if lod >= 2 {
        clump(k, at + v(0., 0.13, 0.), 0.24, lod);
        if lod == 4 {
            // The trunk in one piece.
            let foot = v(0., -0.12, 0.);
            k.smooth_bar(foot, at, 0.075, r, 3, BARK, PropMat::Bark, [0.0, 0.0]);
        }
        return;
    }
    k.smooth_bar(
        at,
        at + v(0., 0.14, 0.),
        r,
        r * 0.4,
        6,
        BARK,
        PropMat::Bark,
        [0.0, 0.1],
    );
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
/// What is left of a whole bough from afar.
fn clump(k: &mut Kit, at: Vec3, s: f32, lod: usize) {
    k.blob(at, v(s * 0.86, s * 0.42, s * 0.78), SNOW, PINE);
    if lod == 2 {
        for i in 0..3 {
            let a = i as f32 * TAU / 3. + s * 40.;
            let tip = at + level(a) * (s * 1.2) - Vec3::Y * s * 0.12;
            k.foliage_card(at, tip, s * 0.6, 0.7, PINE, 1.0, [0.3, 1.0]);
        }
    }
}

/// Needles in a clump with soft snow cushion and multi-angled 3D pine spray clusters.
fn tuft(k: &mut Kit, at: Vec3, s: f32, lod: usize) {
    k.blob(at, v(s * 0.78, s * 0.36, s * 0.70), PINE, PINE);
    k.blob(
        at + Vec3::Y * s * 0.24,
        v(s * 0.72, s * 0.22, s * 0.64),
        SNOW,
        PINE,
    );
    let cards = if lod == 0 { 6 } else { 3 };
    for i in 0..cards {
        let a = i as f32 * TAU / cards as f32 + s * 40.;
        let root = at + level(a) * s * 0.16;
        let pitch = k.range(-0.18, 0.22);
        let tip = at + (level(a) + Vec3::Y * pitch).normalize() * (s * 1.18);
        let roll = if i % 2 == 0 {
            k.range(0.4, 0.95)
        } else {
            k.range(-0.95, -0.4)
        };
        k.foliage_card(root, tip, s * 0.56, roll, PINE, 1.0, [0.3, 1.0]);
    }
}

/// White bark with dark marks, bare frosted winter birch twigs.
pub fn birch(k: &mut Kit, lod: usize) {
    let bark = [0.74, 0.72, 0.68, 0.3];
    let mark = [0.05, 0.045, 0.05, 0.];
    if lod == 3 {
        // A whole hillside of them: a stem and frosted twig cards.
        k.smooth_bar(
            v(0., -0.05, 0.),
            v(0., 0.96, 0.),
            0.032,
            0.008,
            4,
            bark,
            PropMat::Bark,
            [0.0, 0.2],
        );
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
            k.smooth_bar(
                at(next),
                at(next + 0.007),
                r,
                r,
                sides,
                mark,
                PropMat::Bark,
                [0.0, 0.0],
            );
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
        k.smooth_bar(
            from,
            elbow,
            0.0055 * fat,
            0.0035 * fat,
            4,
            mark,
            PropMat::Bark,
            [0.15, 0.55],
        );
        k.smooth_bar(
            elbow,
            tip,
            0.0035 * fat,
            0.,
            3,
            TWIG,
            PropMat::Bark,
            [0.55, 1.0],
        );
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
    let log = firn_world::scenery::fallen_log();
    let [a, b] = log.trunk.map(|p| p.as_vec3());
    k.smooth_bar(a, b, 0.34, 0.2, 9, BARK, PropMat::Bark, [0.0, 0.0]);
    let drift = [v(-3.2, 0.42, 0.), v(3.2, 0.32, 0.)];
    k.smooth_bar(
        drift[0],
        drift[1],
        0.27,
        0.16,
        7,
        SNOW,
        PropMat::Snow,
        [0.0, 0.0],
    );
    for out in log.roots {
        k.smooth_bar(
            a,
            out.as_vec3(),
            0.13,
            0.02,
            5,
            TWIG,
            PropMat::Bark,
            [0.0, 0.1],
        );
    }
    for [from, tip] in log.limbs {
        k.smooth_bar(
            from.as_vec3(),
            tip.as_vec3(),
            0.05,
            0.01,
            4,
            SILVER,
            PropMat::Bark,
            [0.0, 0.25],
        );
    }
}

/// Sawn off, half a metre high at size 1.
pub fn stump(k: &mut Kit) {
    k.smooth_bar(
        v(0., -0.4, 0.),
        v(0., 0.45, 0.),
        0.42,
        0.33,
        9,
        BARK,
        PropMat::Bark,
        [0.0, 0.0],
    );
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
