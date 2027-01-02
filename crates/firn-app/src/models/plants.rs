//! Trees and undergrowth, one metre high unless it says otherwise.
pub(super) mod spruce;
mod stone_pine;
use super::kit::*;
use crate::mesh::PropMat;
use glam::Vec3;
pub use stone_pine::old_pine;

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
    // A few fine blades flattened in the same direction by the wind.
    for i in 0..8 {
        let a = i as f32 * 2.4;
        let from = level(a) * k.range(0.02, 0.16) - Vec3::Y * 0.07;
        let lean = level(a + k.range(-0.6, 0.6)) * k.range(0.1, 0.34) + v(0.26, 0., 0.);
        let tip = from + lean + v(0., k.range(0.46, 0.82), 0.);
        k.foliage_card(from, tip, 0.062, a, STRAW, 3.0, [0.15, 1.0]);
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

/// A silver trunk splitting into three ascending stems. The first two
/// forks face across the slope, the third opens the crown seen end on.
pub fn birch(k: &mut Kit, lod: usize) {
    let foot = v(0., -0.08, 0.);
    use firn_world::scenery::trunk;
    let fork = trunk::FORK.as_vec3();
    birch_wood(k, lod, foot, fork, 0.019, 0.016);
    for (i, stem) in trunk::birch(&mut k.rng).into_iter().enumerate() {
        let [out, knee, split, top] =
            [stem.out, stem.knee, stem.split, stem.top].map(|p| p.as_vec3());
        let dir = out.normalize();
        let side = dir.cross(Vec3::Y);
        // Across the valley the bends are less than a pixel wide. Keep
        // each leader visible end on and anchor both side twigs to it.
        let [low, high] = if lod == 3 {
            for axis in [dir, side] {
                let span = axis * 0.016;
                k.face(
                    fork - axis.cross(top - fork),
                    [fork - span, fork + span, top],
                    [0.64, 0.61, 0.56, 0.1],
                );
            }
            [knee, split].map(|point| fork.lerp(top, (point.y - fork.y) / (top.y - fork.y)))
        } else {
            birch_wood(k, lod, fork, knee, 0.014, 0.011);
            birch_wood(k, lod, knee, split, 0.011, 0.007);
            [knee, split]
        };
        for (j, (from, tip)) in [
            (low, out + Vec3::Y * (knee.y + 0.11) - side * 0.047),
            (high, out * 1.09 + Vec3::Y * (split.y + 0.08) + side * 0.07),
            (high, top),
        ]
        .into_iter()
        .take(if lod == 3 { 2 } else { 3 })
        .enumerate()
        {
            let sign = if (i + j) % 2 == 0 { 1. } else { -1. };
            let bend = from.lerp(tip, 0.59) + v(0., 0.024, 0.);
            let off = bend + side * (sign * 0.087) + Vec3::Y * 0.09;
            let radius = if j == 0 { 0.009 } else { 0.007 };
            let snowy = j < 2 && (i + j) % 3 != 1;
            if lod >= 2 {
                // The taper stands in for the outer twigs at subpixel width.
                // Keep the same branch endpoints, fork and frosted shelves.
                let flat = (tip - from).cross(side).normalize() * radius * 1.35;
                let colour = if snowy { [0.55, 0.53, 0.51, 0.6] } else { TWIG };
                k.face(from - side, [from - flat, from + flat, tip], colour);
                if lod == 2 && j == 0 {
                    let spur = side * (radius * 0.8);
                    let base = from.lerp(tip, 0.59);
                    k.face(base - flat, [base - spur, base + spur, off], TWIG);
                }
                continue;
            }
            // Only a shelf facing the sky can hold a ridge of snow.
            let n = [5, 3][lod];
            if snowy {
                let up = Vec3::Y * radius;
                k.smooth_bar(
                    from + up,
                    bend + up,
                    radius * 0.42,
                    radius * 1.08,
                    n,
                    SNOW,
                    PropMat::Snow,
                    [0.15, 0.4],
                );
                k.smooth_bar(
                    bend + up,
                    bend.lerp(tip, 0.8) + up * 0.4,
                    radius * 1.08,
                    0.,
                    n,
                    SNOW,
                    PropMat::Snow,
                    [0.4, 0.64],
                );
            }
            k.smooth_bar(
                from,
                bend,
                radius,
                0.005,
                n,
                SILVER,
                PropMat::Bark,
                [0.15, 0.4],
            );
            for end in [off, tip] {
                k.smooth_bar(bend, end, 0.005, 0., 3, TWIG, PropMat::Bark, [0.4, 0.7]);
            }
            for end in [tip, off] {
                k.foliage_card(
                    bend,
                    end + Vec3::Y * 0.042,
                    0.073,
                    sign * 0.7,
                    TWIG,
                    3.,
                    [0.4, 1.],
                );
            }
        }
    }
}

fn birch_wood(k: &mut Kit, lod: usize, a: Vec3, b: Vec3, r: f32, s: f32) {
    let white = [0.85, 0.82, 0.76, 0.08];
    if lod >= 2 {
        let along = (b - a).normalize();
        let side = along.any_orthonormal_vector();
        let facing = side.cross(along);
        for axis in [facing, side] {
            k.quad(
                a - axis.cross(along),
                [a - axis * r, a + axis * r, b + axis * s, b - axis * s],
                white,
            );
        }
        return;
    }
    let sides = [8, 4][lod];
    k.smooth_bar(a, b, r, s, sides, white, PropMat::Bark, [0., 0.]);
    // Each broken stripe lies on a facet of the tapered stem. Leave
    // strips of white between the scars even on the back of the trunk.
    let axis = (b - a).normalize();
    let side = axis.any_orthonormal_vector();
    let up = axis.cross(side);
    let count = [18, 4][lod];
    for j in 0..count {
        let t = (j as f32 + 0.38 + 0.24 * (j as f32 * 8.1).sin()) / count as f32;
        let face = (j as f32 * 0.382 * sides as f32).floor();
        let edge = |i: f32, t: f32| {
            let angle = (face + i) * std::f32::consts::TAU / sides as f32;
            let normal = side * angle.cos() + up * angle.sin();
            a.lerp(b, t) + normal * (r + (s - r) * t + 0.00046)
        };
        let h = 0.011 + 0.009 * (j % 3) as f32;
        k.quad(
            a,
            [
                edge(0., t),
                edge(1., t + 0.008),
                edge(1., t + h),
                edge(0., t + 1.44 * h),
            ],
            [0.032, 0.022, 0.021, 0.],
        );
        if lod == 0 && j % 3 != 0 {
            k.face(
                a,
                [edge(1., t + 0.008), edge(2., t + 0.017), edge(1., t + h)],
                [0.058, 0.042, 0.037, 0.],
            );
        }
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
