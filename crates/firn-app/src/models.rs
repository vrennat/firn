//! Faceted mountain props.
mod built;
mod kit;
mod plants;
mod stone;
use crate::mesh::*;
use firn_sim::{
    math::Pcg32,
    terrain::{Obstacle, ObstacleKind},
};
use firn_world::scenery::Model;
use glam::Vec3;
pub const RADII: [f32; 3] = [0.117, 0.145, 0.093];
fn tri(m: &mut PropMesh, a: Vec3, b: Vec3, c: Vec3, color: [f32; 4]) {
    let normal = (b - a).cross(c - a).normalize_or_zero().to_array();
    for v in [a, b, c] {
        m.indices.push(m.vertices.len() as u32);
        m.vertices
            .push(PropVertex::simple(v.to_array(), normal, color));
    }
}
pub(crate) fn tri_ext(
    m: &mut PropMesh,
    pos: [Vec3; 3],
    nor: [Vec3; 3],
    uv: [[f32; 2]; 3],
    color: [f32; 4],
    ao: [f32; 3],
    flex: [f32; 3],
    mat: PropMat,
    extra: f32,
) {
    let base = m.vertices.len() as u32;
    for k in 0..3 {
        m.vertices.push(PropVertex::new(
            pos[k].to_array(),
            nor[k].normalize_or(Vec3::Y).to_array(),
            color,
            uv[k],
            ao[k],
            flex[k],
            mat,
            extra,
        ));
    }
    m.indices.extend([base, base + 1, base + 2]);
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
/// Height of the wood of a bough that starts at `y` and is `r` long, `t` of the way out.
fn branch(y: f32, r: f32, t: f32) -> f32 {
    y + r * (0.24 - 0.15 * t - 0.29 * t * t)
}

/// A bough close by: a thin branch, and on it a pillow of snow unless it is `bare`. Its
/// needles are a [`foliage_card`].
fn bough(m: &mut PropMesh, dir: Vec3, y: f32, r: f32, width: f32, pine: [f32; 4], bare: bool) {
    let side = Vec3::Y.cross(dir);
    // Cross sections, each with how far out it is, half its width and its height, and the
    // corners that they have in common. `up` is how much more the surface looks up.
    let mut sweep = |outline: &[[f32; 2]], sections: &[[f32; 3]], up: f32, color, mat| {
        for ends in sections.windows(2) {
            for edge in outline.windows(2) {
                let corner = |end: usize, k: usize| {
                    let ([t, wide, high], [u, v]) = (ends[end], edge[k]);
                    let middle = dir * (r * t) + Vec3::Y * branch(y, r, t);
                    let normal = side * u + Vec3::Y * (v + up) + dir * (0.18 * t);
                    let at = middle + side * (u * wide) + Vec3::Y * (v * high);
                    let loose = 0.12 + 0.88 * t.max(0.).powi(2);
                    (at, normal, [0.5 + 0.5 * u, t], 0.44 + 0.56 * t, loose)
                };
                let [a, b, c, d] = [corner(0, 0), corner(0, 1), corner(1, 0), corner(1, 1)];
                for (tri, end) in [([a, c, b], 0), ([b, c, d], 1)] {
                    // Both ends run out into a point.
                    if ends[end][1] > 0. {
                        tri_ext(
                            m,
                            tri.map(|c| c.0),
                            tri.map(|c| c.1),
                            tri.map(|c| c.2),
                            color,
                            tri.map(|c| c.3),
                            tri.map(|c| c.4),
                            mat,
                            0.,
                        );
                    }
                }
            }
        }
    };
    let wood = [[0., 0.018], [0.42, 0.012], [1., 0.]].map(|[t, thick]| [t, r * thick, r * thick]);
    let round = [[0., -1.], [0.87, 0.5], [-0.87, 0.5], [0., -1.]];
    sweep(&round, &wood, 0., [0.075, 0.036, 0.026, 0.], PropMat::Bark);
    if !bare {
        let high = r * 0.117 + 0.005;
        let pillow = [[-0.09, 0.], [0.42, 1.], [0.82, 0.6], [1., 0.]]
            .map(|[t, size]| [t, width * size, high * size]);
        let top = [[-1., 0.], [-0.58, 0.76], [0.58, 0.76], [1., 0.]];
        sweep(&top, &pillow, 0., kit::SNOW, PropMat::Snow);
        sweep(&[[1., 0.], [-1., 0.]], &pillow, -1.5, pine, PropMat::Snow);
    }
}

/// Needles around the trunk, so that one cannot see through the crown: a cone of `n` sprays
/// that hang down from `top`. `low` is how far out and how high they end.
fn skirt(m: &mut PropMesh, seed: u64, n: usize, low: [f32; 2], top: f32, color: [f32; 4]) {
    let mut rng = Pcg32::new(seed, 457);
    let ends: Vec<Vec3> = (0..n)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / n as f32 + seed as f32;
            let dir = Vec3::new(a.cos(), 0., a.sin()) * rng.range(0.85, 1.14) as f32;
            dir * low[0] + Vec3::Y * (low[1] + low[0] * (a * 3.1).sin() * 0.21)
        })
        .collect();
    for i in 0..n {
        let (a, b) = (ends[i], ends[(i + 1) % n]);
        let out = |p: Vec3| p.with_y(0.).normalize() + Vec3::Y * 0.5;
        tri_ext(
            m,
            [a, Vec3::Y * top, b],
            [out(a), out(a + b), out(b)],
            [[0., 1.], [0.5, 0.], [1., 1.]],
            color,
            [0.28, 0.17, 0.28],
            [0.; 3],
            PropMat::Foliage,
            2.,
        );
    }
}

/// Where the edge of a spray of needles is, from the trunk out: how far along, how far of
/// the way down, how wide and how low the sides hang; how much its normal leans out and
/// down; and how much lighter and looser it is than at the trunk.
type Across = [f32; 8];
const FINE: &[Across] = &[
    [0., 0., 0.72, 0., 0., 0., 0., 0.],
    [0.52, 0.3, 1., 0.14, 0.15, 0., 0.25, 0.42],
    [1., 1., 0.58, 0.1, 0.35, 0.15, 1., 1.],
];
/// Without the bend, and as large on the whole.
const COARSE: &[Across] = &[
    [0., 0., 0.88, 0., 0., 0., 0., 0.],
    [1., 1., 0.78, 0.1, 0.35, 0.15, 1., 1.],
];

/// Curved, drooping alpha-tested foliage spray card extending along `dir`.
#[allow(clippy::too_many_arguments)]
fn foliage_card(
    m: &mut PropMesh,
    rows: &[Across],
    root: Vec3,
    dir: Vec3,
    side: Vec3,
    length: f32,
    half_width: f32,
    droop: f32,
    roll: f32,
    color: [f32; 4],
    card_layer: f32,
    base_ao: f32,
    base_flex: f32,
) {
    let up = side.cross(dir).normalize_or(Vec3::Y);
    let (sr, cr) = roll.sin_cos();
    let s_vec = (side * cr + up * sr).normalize_or(side);
    let n_base = s_vec.cross(dir).normalize_or(Vec3::Y);
    for pair in rows.windows(2) {
        let [near, far] = [pair[0], pair[1]].map(|[t, low, wide, hang, out, down, open, loose]| {
            let middle = root + dir * (length * t) - Vec3::Y * (droop * low);
            let edge = [-1., 1.]
                .map(|k| middle + s_vec * (k * half_width * wide) - Vec3::Y * (half_width * hang));
            let normal = (n_base + dir * out - Vec3::Y * down).normalize_or(Vec3::Y);
            let [ao, flex] = [base_ao + open, base_flex + loose].map(|v| v.min(1.));
            (edge, normal, t, ao, flex)
        });
        let corner = |(edge, normal, t, ao, flex): ([Vec3; 2], Vec3, f32, f32, f32), k: usize| {
            (edge[k], normal, [k as f32, t], ao, flex)
        };
        for tri in [
            [corner(near, 0), corner(near, 1), corner(far, 1)],
            [corner(near, 0), corner(far, 1), corner(far, 0)],
        ] {
            tri_ext(
                m,
                tri.map(|c| c.0),
                tri.map(|c| c.1),
                tri.map(|c| c.2),
                color,
                tri.map(|c| c.3),
                tri.map(|c| c.4),
                PropMat::Foliage,
                card_layer,
            );
        }
    }
}

/// The snow on a bough, as high and as wide as that of [`bough`]: a roof of four triangles,
/// or flat with two.
fn bough_cap(m: &mut PropMesh, dir: Vec3, y: f32, r: f32, width: f32, peaked: bool) {
    let side = Vec3::Y.cross(dir);
    let middle = dir * (r * 0.42) + Vec3::Y * (y + r * 0.126);
    let h = Vec3::Y * (r * 0.117 + 0.005);
    let lift = if peaked { Vec3::ZERO } else { h * 0.65 };
    // Place, normal, place on the material, light and how loose it is.
    let root = Vec3::Y * (y + r * 0.25) - dir * (r * 0.05);
    let root = (root, Vec3::Y, [0.5, 0.], 0.46, 0.12);
    let top = (middle + h, Vec3::Y + dir * 0.12, [0.5, 0.42], 0.68, 0.3);
    let edge = |k: f32| {
        let normal = side * (0.78 * k) + Vec3::Y * 0.62 + dir * 0.08;
        let at = middle + side * (width * k) + lift;
        (at, normal, [0.5 + 0.5 * k, 0.42], 0.68, 0.3)
    };
    let [left, right] = [edge(-1.), edge(1.)];
    let tip = dir * (r * 0.96) + Vec3::Y * (y - r * 0.17);
    let tip = (tip, dir * 0.4 + Vec3::Y * 0.9, [0.5, 1.], 1., 1.);
    let tris: &[_] = if peaked {
        &[
            [root, top, left],
            [root, right, top],
            [top, tip, left],
            [top, right, tip],
        ]
    } else {
        &[[root, tip, left], [root, right, tip]]
    };
    for tri in tris {
        tri_ext(
            m,
            tri.map(|c| c.0),
            tri.map(|c| c.1),
            tri.map(|c| c.2),
            kit::SNOW,
            tri.map(|c| c.3),
            tri.map(|c| c.4),
            PropMat::Snow,
            0.,
        );
    }
}

/// Smooth tapered bark trunk with root flare and cylindrical UVs.
fn smooth_trunk(m: &mut PropMesh, seed: u64, sides: usize) {
    let bark = [0.16, 0.078, 0.052, 0.05];
    let stations: [(f32, f32); 5] = [
        (-0.13, 0.024),
        (0.02, 0.017),
        (0.28, 0.012),
        (0.64, 0.007),
        (0.985, 0.0025),
    ];
    let mut rng = Pcg32::new(seed, 911);
    let lean = Vec3::new(
        rng.range(-0.009, 0.009) as f32,
        0.,
        rng.range(-0.009, 0.009) as f32,
    );
    let rings: Vec<Vec<(Vec3, Vec3, f32, f32)>> = stations
        .iter()
        .map(|&(y, rad)| {
            let t = ((y + 0.13) / 1.115).clamp(0.0, 1.0);
            let center = Vec3::Y * y + lean * (t * t);
            let ao = 0.42 + 0.45 * (1.0 - t) * 0.5 + 0.35 * t;
            (0..=sides)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / sides as f32;
                    let flare = if y < 0.05 {
                        1.0 + 0.18 * (a * 4.0).sin()
                    } else {
                        1.0
                    };
                    let n = Vec3::new(a.cos(), 0.04, a.sin()).normalize();
                    let p = center + Vec3::new(a.cos(), 0.0, a.sin()) * (rad * flare);
                    (p, n, i as f32 / sides as f32 * 2.0, ao)
                })
                .collect()
        })
        .collect();
    for pair in rings.windows(2) {
        let v0 = pair[0][0].0.y * 5.0;
        let v1 = pair[1][0].0.y * 5.0;
        for i in 0..sides {
            let (a0, a1) = (pair[0][i], pair[0][i + 1]);
            let (b0, b1) = (pair[1][i], pair[1][i + 1]);
            tri_ext(
                m,
                [a0.0, b0.0, a1.0],
                [a0.1, b0.1, a1.1],
                [[a0.2, v0], [b0.2, v1], [a1.2, v0]],
                bark,
                [a0.3, b0.3, a1.3],
                [0.0; 3],
                PropMat::Bark,
                0.0,
            );
            tri_ext(
                m,
                [a1.0, b0.0, b1.0],
                [a1.1, b0.1, b1.1],
                [[a1.2, v0], [b0.2, v1], [b1.2, v1]],
                bark,
                [a1.3, b0.3, b1.3],
                [0.0; 3],
                PropMat::Bark,
                0.0,
            );
        }
    }
}

/// How far the branches of a tree reach from its trunk `y` above its foot, m.
pub fn branches(tree: &Obstacle, y: f64) -> f64 {
    let share = y / tree.height.max(0.1);
    if tree.kind != ObstacleKind::Tree || !tree.is_whole() || !(0.04..1.).contains(&share) {
        return 0.;
    }
    let shape = tree.variant as usize % 3;
    let t = ((share - 0.13) / 0.845).clamp(0., 1.);
    let whorl = 1. - 0.87 * t.powf([1.18, 0.89, 1.67][shape]);
    // The longest of them are a good tenth longer than most.
    tree.height * f64::from(RADII[shape]) * whorl * 1.2
}
pub fn prop(shape: usize, lod: usize) -> PropMesh {
    let mut m = PropMesh::default();
    let n = [8, 6, 4, 4][lod];
    let seed = shape as u64 * 13;
    let ice = [0.84, 0.94, 1., 1.];
    if shape >= 3 {
        // Sculpted stratified granite forest boulders with concave facets, cavity AO, and snow caps.
        let h = [0.76, 1.32, 0.98][shape - 3];
        let mut k = kit::Kit::new(seed + 71);
        let subdiv = [2, 1, 0, 0][lod];
        k.blob = [80, 20, 8, 8][lod];
        let rock_col =
            |g: f32| kit::mix([0.042, 0.052, 0.084, 0.18], [0.22, 0.18, 0.15, 0.35], g * g);
        let dip = k.range(-0.24, 0.24);
        let roll = k.range(-0.18, 0.18);
        let pose = glam::Mat3::from_rotation_z(dip) * glam::Mat3::from_rotation_x(roll);
        k.rooted_rock(
            Vec3::new(0., h * 0.34, 0.),
            Vec3::new(1.02, h * 0.68, 0.94),
            pose,
            subdiv,
            0.22,
            &rock_col,
            ice,
            false,
        );
        if lod <= 1 {
            // Secondary interlocking shoulder boulder for organic multi-block silhouettes.
            let side_pose = glam::Mat3::from_rotation_y(1.3) * pose;
            k.rooted_rock(
                Vec3::new(0.46, h * 0.18, -0.28),
                Vec3::new(0.56, h * 0.42, 0.52),
                side_pose,
                subdiv.saturating_sub(1),
                0.15,
                &rock_col,
                ice,
                false,
            );
        }
        return k.mesh;
    } else {
        let width = RADII[shape];
        let pine = [
            [0.013, 0.076, 0.059, 0.0],
            [0.021, 0.080, 0.046, 0.0],
            [0.011, 0.057, 0.064, 0.0],
        ][shape];
        if lod == 3 {
            // A sheet for the picture of the tree. The shader gives it its size and turns it.
            let corner = |[u, v]: [f32; 2]| Vec3::new(2. * u - 1., 2. * v - 1., 0.);
            for uv in [
                [[0., 0.], [1., 0.], [0., 1.]],
                [[0., 1.], [1., 0.], [1., 1.]],
            ] {
                let at = uv.map(corner);
                tri_ext(
                    &mut m,
                    at,
                    [Vec3::Z; 3],
                    uv,
                    pine,
                    [1.; 3],
                    [0.; 3],
                    PropMat::Plain,
                    0.,
                );
            }
        } else {
            smooth_trunk(&mut m, seed, [8, 6, 4][lod]);
            // Use exactly the same whorls and broken twigs at each LOD.
            // Simplify the cross section, never the outline of the crown.
            let layers = [17, 15, 19][shape];
            let mut rng = Pcg32::new(seed, 85);
            for i in 0..layers {
                let t = i as f32 / layers as f32;
                // From where the snow lies up to the tip. Below the widest a tree is as wide:
                // see [`branches`].
                let y = 0.05 + t * 0.925;
                let taper = ((y - 0.13) / 0.845).max(0.);
                let r = width
                    * (1. - 0.87 * taper.powf([1.18, 0.89, 1.67][shape]))
                    * rng.range(0.85, 1.10) as f32;
                let outer_shade = 0.78 + 0.28 * t;
                let bough_pine = [
                    pine[0] * outer_shade,
                    pine[1] * outer_shade,
                    pine[2] * outer_shade,
                    0.0,
                ];
                let count = 8 - i / 5;
                for j in 0..count {
                    let phi = j as f32 * std::f32::consts::TAU / count as f32
                        + i as f32 * 2.4
                        + rng.range(-0.18, 0.18) as f32;
                    let dir = Vec3::new(phi.cos(), 0., phi.sin());
                    let side = dir.cross(Vec3::Y);
                    let y = y + r * rng.range(-0.23, 0.23) as f32;
                    let r = r * rng.range(0.74, 1.13) as f32;
                    let w = r * rng.range(0.21, 0.35) as f32;
                    let bare = rng.unit() < [0.18, 0.31, 0.12][shape];
                    let first = m.vertices.len();
                    let card_layer = if bare {
                        2.0
                    } else if shape == 1 {
                        1.0
                    } else {
                        0.0
                    };
                    let base_ao = 0.48 + 0.34 * t;
                    match lod {
                        0 => bough(&mut m, dir, y, r, w, bough_pine, bare),
                        _ if bare => {}
                        _ => bough_cap(&mut m, dir, y, r, w, lod == 1),
                    }
                    // How far the snow has to sink into the branch when it falls.
                    for v in &mut m.vertices[first..] {
                        if v.meta[2] == f32::from(PropMat::Snow as u8) {
                            let out = dir.dot(v.position.into()) / r;
                            v.meta[3] = branch(y, r, out) - v.position[1];
                        }
                    }
                    // Two crossed sprays of needles, or one that leans to either side in turns.
                    let rows = if lod == 0 { FINE } else { COARSE };
                    let root = Vec3::Y * (y + r * 0.14) + dir * (r * 0.16);
                    // How far below the root, long, wide, drooping, rolled, dark and loose.
                    let two = [
                        [0., 1.06, 1.48, 0.24, 0.44, 1., 0.22],
                        [0.04, 1.02, 1.38, 0.32, -0.48, 0.92, 0.25],
                    ];
                    let roll = if (i + j) % 2 == 0 { 0.44 } else { -0.46 };
                    let one = [[0., 1.06, 1.66, 0.26, roll, 1., 0.22]];
                    let cards: &[_] = if lod < 2 { &two } else { &one };
                    for &[low, long, wide, droop, roll, dark, loose] in cards {
                        foliage_card(
                            &mut m,
                            rows,
                            root - Vec3::Y * (r * low),
                            dir,
                            side,
                            r * long,
                            w * wide,
                            r * droop,
                            roll,
                            bough_pine,
                            card_layer,
                            base_ao * dark,
                            loose,
                        );
                    }
                    crate::branches::hinge(&mut m.vertices[first..], dir, y + 0.24 * r);
                }
                let low = [r * 0.5, y - r * 0.12];
                skirt(
                    &mut m,
                    seed + i as u64,
                    n,
                    low,
                    (y + 0.112).min(1.),
                    bough_pine,
                );
            }
            ring(&mut m, seed, 5, [0.009, 0.94], [0., 1.], ice);
        }
    }
    m
}

/// How many different meshes a model has.
pub fn shapes(model: Model) -> usize {
    use Model::*;
    match model {
        // Drawn with the forest.
        Fir | Sapling => 0,
        Crag | Lava | Fin | Needle | Chalk | Bush | Snag | Birch | Dwarf | Lumps => 3,
        OldPine | Icefall | Serac | Chalet => 2,
        _ => 1,
    }
}
/// How far off each coarser mesh takes over, m for a model of size 1.
pub fn edges(model: Model) -> &'static [f32] {
    use Model::*;
    match model {
        Birch => &[5., 16., 30.],
        Crag | Lava => &[30., 90.],
        Fin => &[45.],
        Dwarf => &[14., 45., 90.],
        Bush => &[60.],
        Snag => &[14., 45., 100.],
        OldPine => &[14., 28., 75., 120.],
        _ => &[],
    }
}
/// A mesh of a piece of scenery. `lod` counts from the finest.
pub fn scenery(model: Model, shape: usize, lod: usize) -> PropMesh {
    use Model::*;
    let mut kit = kit::Kit::new(model as u64 * 31 + shape as u64);
    let k = &mut kit;
    match model {
        Fir | Sapling => {}
        Dwarf => plants::dwarf(k, lod),
        Bush => plants::bush(k, lod),
        Straw => plants::straw(k),
        Snag => plants::snag(k, lod),
        OldPine => plants::old_pine(k, lod),
        Birch => plants::birch(k, lod),
        Log => plants::log(k),
        Stump => plants::stump(k),
        Crag => stone::crag(k, false, lod),
        Lava => stone::crag(k, true, lod),
        Fin => stone::fin(k, shape, lod),
        Needle => stone::needle(k, false),
        Chalk => stone::needle(k, true),
        Icefall => stone::icefall(k),
        Serac => stone::serac(k),
        Lumps => stone::lumps(k, shape),
        Hut => built::hut(k, false),
        RimeHut => built::hut(k, true),
        Refuge => built::refuge(k),
        Barn => built::barn(k),
        Chalet => built::chalet(k, [kit::TIMBER, kit::PLANK][shape % 2]),
        Church => built::church(k),
        Bell => built::bell(k),
        Mast => built::mast(k),
        Cairn => stone::cairn(k, 0.),
        Cross => built::cross(k),
        Sign => built::sign(k),
        Pole => built::pole(k),
        Lantern => built::lantern(k),
        Floodlight => built::floodlight(k),
        PaperLantern => built::paper_lantern(k),
        SnowBridge => built::snow_bridge(k),
        SlatFence => built::slat_fence(k),
        Footbridge => built::footbridge(k),
        Station => built::station(k),
        Pylon => built::pylon(k),
        Chair => built::chair(k),
        FallenChair => built::fallen_chair(k),
        GondolaTower => built::gondola_tower(k),
        Cabin => built::cabin(k),
    }
    kit.mesh
}
/// The ropes of a lift, from its lowest post.
pub fn cable(rope: &firn_world::scenery::Rope, start: glam::DVec3) -> PropMesh {
    let mut m = PropMesh::default();
    let along = rope.along();
    let side = glam::DVec3::new(-along.y, 0., along.x);
    const N: u32 = 4;
    for s in [-1., 1.] {
        let first = m.vertices.len() as u32;
        for point in rope.cable(s) {
            let p = point - start;
            for i in 0..N {
                let a = f64::from(i) * std::f64::consts::TAU / f64::from(N);
                let normal = side * a.cos() + glam::DVec3::Y * a.sin();
                m.vertices.push(PropVertex::new(
                    (p + normal * 0.03).as_vec3().to_array(),
                    normal.as_vec3().to_array(),
                    [0.03, 0.032, 0.045, 2.3],
                    [0., 0.],
                    1.0,
                    0.0,
                    PropMat::Metal,
                    0.35,
                ));
            }
        }
        let steps = (m.vertices.len() as u32 - first) / N - 1;
        for k in 0..steps {
            for i in 0..N {
                let (a, b) = (first + k * N + i, first + k * N + (i + 1) % N);
                m.indices.extend([a, b, a + N, a + N, b, b + N]);
            }
        }
    }
    m
}
/// A bird with its wings up, level or down.
pub fn bird(pose: usize) -> PropMesh {
    let mut k = kit::Kit::new(3);
    built::bird(&mut k, [1., 0.12, -0.75][pose % 3]);
    k.mesh
}

/// Bamboo marker pole for kicker and cliff lips, in metres. Its cloth pennant is
/// simulated by `flags::WorldFlags`.
pub fn flag_pole() -> PropMesh {
    let mut m = PropMesh::default();
    let cane = [0.42, 0.25, 0.09, 0.];
    ring(&mut m, 1, 5, [0.028, -0.4], [0.02, 2.3], cane);
    m
}

/// Dark timber Expedition gate post seated in a snow mound, 2.2 units high (drawn at
/// scale 3). Its alpine red-white-red pennant cloth is simulated by `flags::WorldFlags`.
pub fn gate_pole() -> PropMesh {
    let mut m = PropMesh::default();
    ring(
        &mut m,
        5,
        7,
        [0.045, -0.4],
        [0.032, 2.2],
        [0.045, 0.022, 0.014, 0.],
    );
    ring(&mut m, 6, 9, [0.4, -0.3], [0., 0.13], [0.87, 0.95, 1., 1.]);
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::terrain::Terrain;
    use std::collections::HashMap;

    /// A connected component and the vertices of each triangle in it.
    fn parts(mesh: &PropMesh) -> Vec<(usize, [PropVertex; 3])> {
        fn root(part: &mut [usize], mut i: usize) -> usize {
            while part[i] != i {
                part[i] = part[part[i]];
                i = part[i];
            }
            i
        }
        let (mut ids, mut part) = (HashMap::new(), vec![]);
        let faces: Vec<_> = (mesh.indices.as_chunks::<3>().0.iter())
            .map(|f| f.map(|i| mesh.vertices[i as usize]))
            .collect();
        let corners: Vec<_> = (faces.iter())
            .map(|f| {
                f.map(|v| {
                    let key = v.position.map(|x| (x * 4096.).round() as i32);
                    *ids.entry(key).or_insert_with(|| {
                        part.push(part.len());
                        part.len() - 1
                    })
                })
            })
            .collect();
        for c in &corners {
            for i in 1..3 {
                let (a, b) = (root(&mut part, c[0]), root(&mut part, c[i]));
                part[a] = b;
            }
        }
        faces
            .into_iter()
            .zip(corners)
            .map(|(face, c)| (root(&mut part, c[0]), face))
            .collect()
    }

    /// Undersides of the parts that reach the ground, in units of the model: their
    /// faces that look down. Icicles, boughs and eaves may well
    /// hang over the snow, so only the lowest of them count, but of rock all that
    /// belong to a slanting underside.
    fn soles(mesh: &PropMesh, rock: bool) -> Vec<[Vec3; 3]> {
        let faces = parts(mesh);
        let mut low = HashMap::new();
        for (piece, f) in &faces {
            let low = low.entry(*piece).or_insert(f32::MAX);
            *low = f.iter().fold(*low, |low, v| low.min(v.position[1]));
        }
        let mut soles = vec![];
        for (piece, f) in faces {
            let low = low[&piece];
            let face = f.map(|v| Vec3::from(v.position));
            let most = low + if rock { 0.35 } else { 0.03 };
            if low < 0.05 && f[0].normal[1] < -0.5 && face.iter().any(|p| p.y < most) {
                soles.push(face);
            }
        }
        soles
    }

    /// Test the centres of the separate stones, snow chunks and branches as
    /// drawn. A single volume round the middle of the model would miss these.
    #[test]
    fn the_small_parts_of_the_mesh_have_contacts() {
        use Model::*;
        use firn_sim::terrain::ContactKind;
        let mut seen = std::collections::HashSet::new();
        let mut feet = HashMap::new();
        let models = [
            Crag, Fin, Lava, Lumps, Dwarf, Bush, Straw, Pole, Needle, Chalk, Serac,
        ];
        for id in ["firn", "cinderbank"] {
            let mut w = firn_world::World::build(firn_world::mountain(id).unwrap()).unwrap();
            w.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
            w.things(0., 0., 1e4, &mut |t| {
                // Each shape and level of detail must reach the ground on a slope.
                if shapes(t.model) > 0 {
                    let shape = t.variant as usize % shapes(t.model);
                    let soles = feet.entry((t.model as usize, shape)).or_insert_with(|| {
                        let rock = matches!(
                            t.model,
                            Crag | Lava | Fin | Needle | Chalk | Icefall | Serac | Lumps
                        );
                        (0..=edges(t.model).len())
                            .flat_map(|lod| soles(&scenery(t.model, shape, lod), rock))
                            .collect::<Vec<_>>()
                    });
                    for face in &*soles {
                        let gap = face
                            .map(|p| {
                                let at = t.point(p.as_dvec3());
                                at.y - w.height(at.x, at.z)
                            })
                            .into_iter()
                            .fold(f64::MAX, f64::min);
                        assert!(
                            gap <= 0.1,
                            "{id}: {:?} at {:?} hangs {gap} m above ground",
                            t.model,
                            t.position
                        );
                    }
                }
                if !models.contains(&t.model) {
                    return;
                }
                let shape = t.variant as usize % shapes(t.model);
                if !seen.insert((t.model, shape)) {
                    return;
                }
                let mesh = scenery(t.model, shape, 0);
                let mut bounds = HashMap::new();
                // The snow on a stone is a skin of its own, and what one hits is the stone.
                let skin = |face: &[PropVertex; 3]| {
                    let snow = f32::from(PropMat::Snow as u8);
                    matches!(t.model, Crag | Fin | Needle | Chalk)
                        && face.iter().all(|v| v.meta[2] == snow)
                };
                for (piece, face) in parts(&mesh) {
                    if skin(&face) {
                        continue;
                    }
                    let (low, high) = bounds.entry(piece).or_insert((Vec3::MAX, Vec3::MIN));
                    for v in face {
                        let p = Vec3::from(v.position);
                        *low = low.min(p);
                        *high = high.max(p);
                    }
                }
                let kind = match t.model {
                    Lumps => Some(ContactKind::Crust),
                    Pole => Some(ContactKind::Marker),
                    Dwarf | Bush | Straw => Some(ContactKind::Foliage),
                    _ => None,
                };
                let mut checked = 0;
                for (low, high) in bounds.into_values() {
                    if high.y < 0. {
                        continue;
                    }
                    // Leave the buried roots out of the bounding box.
                    let mid = low.with_y(low.y.max(0.)).midpoint(high);
                    let p = t.point(mid.as_dvec3());
                    let mut hit = false;
                    if let Some(kind) = kind {
                        w.contacts(p.x, p.z, 0., 0., &mut |c| {
                            let [a, b] = c.axis;
                            let d = b - a;
                            let u = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
                            hit |= c.kind == kind && p.distance(a + d * u) <= c.radius;
                        });
                    } else {
                        w.obstacles(p.x, p.z, 0., &mut |o| {
                            hit |= o.kind == ObstacleKind::Rock
                                && !o.is_whole()
                                && p.distance(o.position) <= o.radius;
                        });
                    }
                    assert!(hit, "{:?} {shape} misses {mid:?}", t.model);
                    checked += 1;
                }
                assert!(checked > 0);
                println!("{:?} {shape}: {checked} pieces", t.model);
            });
        }
        for model in models {
            for shape in 0..shapes(model) {
                assert!(seen.contains(&(model, shape)), "untested {model:?} {shape}");
            }
        }
    }

    #[test]
    fn stone_pine_keeps_its_crown_when_the_camera_moves() {
        let model = Model::OldPine;
        for shape in 0..shapes(model) {
            // The same crown viewed from twelve angles at every distance.
            let profile = |lod| {
                let tree = scenery(model, shape, lod);
                let mut base = 0.0_f32;
                let mut height = 0.0_f32;
                let mut outline = [0.0_f32; 12];
                for vertex in &tree.vertices {
                    let [x, y, z] = vertex.position;
                    height = height.max(y);
                    if y <= 0.05 && vertex.meta[2] == PropMat::Bark as u8 as f32 {
                        base = base.max(x.hypot(z));
                    }
                    for (i, extent) in outline.iter_mut().enumerate() {
                        let (s, c) = (i as f32 * std::f32::consts::TAU / 12.).sin_cos();
                        *extent = extent.max(x * c + z * s);
                    }
                }
                (base, height, outline)
            };
            let (_, top, near) = profile(0);
            let [firn_world::scenery::Solid::Post(_, _, radius, _)] = model.solids() else {
                panic!("expected a trunk");
            };
            for lod in 0..=edges(model).len() {
                let (base, height, outline) = profile(lod);
                assert!(
                    (0.02..0.05).contains(&base) && (base - *radius as f32).abs() < 0.006,
                    "shape {shape} lod {lod} trunk {base}"
                );
                assert!((0.9..1.1).contains(&height) && (top - height).abs() < 0.04);
                for (a, b) in outline.into_iter().zip(near) {
                    assert!(
                        (a - b).abs() < 0.055,
                        "shape {shape} lod {lod} changed from {b} to {a}"
                    );
                }
            }
        }
    }

    /// Places grow thousands of these, and most of them stand hundreds of metres away.
    /// Old pines with 3304 triangles each once took 45 of 60 ms at the Sawtooth.
    #[test]
    fn plants_far_away_cost_little() {
        use Model::*;
        for model in [Dwarf, Bush, Snag, OldPine, Birch] {
            for shape in 0..shapes(model) {
                let count = |lod| scenery(model, shape, lod).indices.len() / 3;
                let counts: Vec<_> = (0..=edges(model).len()).map(count).collect();
                assert!(counts.is_sorted_by(|a, b| a > b), "{model:?} {counts:?}");
                assert!(*counts.last().unwrap() <= 400, "{model:?} {counts:?}");
            }
        }
    }

    /// Bell House (`Refuge` & `Bell`) and sibling alpine buildings must have finite
    /// geometry, deeply grounded foundations, a single chimney on `Refuge`, recessed
    /// glazing well clear of wall planes (no Z-fighting/pop-in), and smooth bell casting.
    #[test]
    fn bell_house_and_alpine_buildings_are_grounded_and_well_formed() {
        use Model::*;
        for model in [Bell, Refuge, Hut, RimeHut, Barn, Chalet, Church, Station] {
            for shape in 0..shapes(model) {
                let mesh = scenery(model, shape, 0);
                assert!(!mesh.vertices.is_empty(), "{model:?} empty");
                assert_eq!(mesh.indices.len() % 3, 0, "{model:?} bad index count");
                let mut min_y = f32::INFINITY;
                for v in &mesh.vertices {
                    assert!(
                        v.position.iter().all(|x| x.is_finite()),
                        "{model:?} NaN pos"
                    );
                    assert!(
                        v.normal.iter().all(|x| x.is_finite()),
                        "{model:?} NaN normal"
                    );
                    min_y = min_y.min(v.position[1]);
                }
                assert!(
                    min_y <= -1.2,
                    "{model:?} foundation must root deeply into slopes, min_y={min_y}"
                );
                assert!(
                    mesh.indices
                        .iter()
                        .all(|&i| (i as usize) < mesh.vertices.len()),
                    "{model:?} index out of bounds"
                );
            }
        }

        // Bell has high-resolution smooth cast bronze lathe + hollow interior.
        let bell = scenery(Bell, 0, 0);
        let bronze_verts = bell
            .vertices
            .iter()
            .filter(|v| {
                v.meta[2] == PropMat::Metal as u8 as f32
                    && v.position[1] > 2.7
                    && v.position[1] < 4.3
            })
            .count();
        assert!(
            bronze_verts >= 800,
            "bell casting should be high-resolution lathed bronze, got {bronze_verts} verts"
        );

        // Refuge has a single sensible chimney at x ≈ +3.8 (no second chimney around x ≈ -4.6;
        // roof ridge snow cap peaks at y ≈ 9.64 m, chimney rises to y ≈ 11.4 m)
        // and every recessed window plane sits cleanly clear of wall planes (no Z-fighting).
        let refuge = scenery(Refuge, 0, 0);
        let left_chimney = refuge
            .vertices
            .iter()
            .any(|v| v.position[0] < -2.0 && v.position[1] > 9.9);
        assert!(
            !left_chimney,
            "Refuge should have only one chimney (at x=+3.8)"
        );
        let right_chimney = refuge
            .vertices
            .iter()
            .any(|v| (v.position[0] - 3.8).abs() < 0.9 && v.position[1] > 10.5);
        assert!(right_chimney, "Refuge single chimney missing at x=+3.8");

        let mut windows = 0usize;
        for v in &refuge.vertices {
            if v.meta[2] == PropMat::Window as u8 as f32 {
                windows += 1;
                let [x, y, z] = v.position;
                // Gable windows sit >= 0.06 m proud of upper (7.25) or stone (7.50) wall faces.
                if v.normal[0].abs() > 0.9 {
                    let wall_x = if y < 2.8 { 7.50 } else { 7.25 };
                    assert!(
                        x.abs() - wall_x >= 0.06,
                        "gable window too close to wall (risk of pop-in): x={x}, wall={wall_x}"
                    );
                } else if v.normal[2].abs() > 0.9 {
                    let wall_z = if y < 2.8 { 4.05 } else { 3.80 };
                    assert!(
                        z.abs() - wall_z >= 0.06,
                        "wall window too close to wall (risk of pop-in): z={z}, wall={wall_z}"
                    );
                }
            }
        }
        assert!(
            windows >= 60,
            "expected recessed Refuge windows, got {windows} verts"
        );

        // Wall triangles on Refuge must be subdivided (<= 2.5 m edges) so curved Panini
        // wide-angle lens projection never bows a wall forward across recessed windows.
        for tri in refuge.indices.as_chunks::<3>().0 {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| refuge.vertices[i as usize]);
            if a.meta[2] == PropMat::Timber as u8 as f32
                || a.meta[2] == PropMat::Masonry as u8 as f32
            {
                let pa = Vec3::from(a.position);
                let pb = Vec3::from(b.position);
                let pc = Vec3::from(c.position);
                let max_e = pa.distance(pb).max(pb.distance(pc)).max(pc.distance(pa));
                assert!(
                    max_e <= 2.6,
                    "wall triangle edge {max_e:.2}m is too long for curved lens projection"
                );
            }
        }
    }
}
