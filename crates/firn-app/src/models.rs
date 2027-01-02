//! Faceted mountain props.
mod boulder;
mod built;
mod dock;
mod groomer;
mod kit;
mod lift;
mod lodge;
mod park_chair;
mod plants;
mod stone;
use crate::mesh::*;
pub(crate) use boulder::bounds as rock_bounds;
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
/// Layer of the spruce snow mask in the foliage atlas (see objects.wgsl).
const BOUGH_SNOW: f32 = 4.;

/// Height of the wood of a bough that starts at `y` and is `r` long, `t` of the way out.
fn branch(y: f32, r: f32, t: f32) -> f32 {
    y + r * (0.24 - 0.15 * t - 0.29 * t * t)
}

fn pine_drift(reach: f32, dir: Vec3) -> f32 {
    (0.005 + 0.17 * reach) * (1. + 0.38 * (dir.x * 8. + dir.z * 3.).sin())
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
                    let at = middle + side * (u * wide) + Vec3::Y * (v * high);
                    let loose = 0.12 + 0.88 * t.max(0.).powi(2);
                    let light = 0.44 + 0.56 * t;
                    let mut normal = side * u + Vec3::Y * (v + up) + dir * (0.18 * t);
                    if mat == PropMat::Snow {
                        // The shoulder turns down towards the tip. Both sides
                        // meet on the spine of the mask at each pointed end.
                        let across = if wide > 0. { u } else { 0. };
                        let uv = [0.5 + 0.5 * across, t.max(0.)];
                        normal += dir * (0.68 * t.powi(3));
                        let open = light * (1. - 0.32 * across * across - 0.22 * t.powi(6));
                        (at, normal, uv, open, loose)
                    } else {
                        (at, normal, [0.5 + 0.5 * u, t], light, loose)
                    }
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
                            if mat == PropMat::Snow { BOUGH_SNOW } else { 0. },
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
        let high = pine_drift(r, dir);
        let pillow = [[-0.09, 0.], [0.42, 1.], [0.74, 0.76], [1., 0.]]
            .map(|[t, size]| [t, width * size, high * size]);
        let top = [[-1., 0.], [-0.38, 0.92], [0.38, 0.92], [1., 0.]];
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

/// Follow the loaded branch with two cross sections, or one in the distance.
/// The same mask as the close mesh supplies the scalloped edges.
fn bough_cap(m: &mut PropMesh, dir: Vec3, y: f32, r: f32, width: f32, bent: bool) {
    let side = Vec3::Y.cross(dir);
    let h = pine_drift(r, dir);
    let root = Vec3::Y * (y + r * 0.25) - dir * (r * 0.05);
    let root = (root, Vec3::Y, [0.5, 0.], 0.46, 0.12);
    let section = |t: f32, span: f32, lift: f32| {
        let middle = dir * (r * t) + Vec3::Y * (branch(y, r, t) + h * lift);
        [-1., 1.].map(|k| {
            let normal = side * k + Vec3::Y + dir * (0.15 + 0.58 * t);
            let at = middle + side * (width * span * k);
            let uv = [0.5 + 0.46 * k, t];
            (at, normal, uv, 0.44 + 0.52 * t, 0.12 + 0.88 * t * t)
        })
    };
    let tip = dir * (r * 0.96) + Vec3::Y * (y - r * 0.17);
    let tip = (tip, dir + Vec3::Y * 0.4, [0.5, 1.], 0.78, 1.);
    let tris: &[_] = if bent {
        let [a, b] = section(0.31, 1., 0.58);
        let [c, d] = section(0.72, 0.87, 0.52);
        &[[root, a, b], [a, c, b], [b, c, d], [c, tip, d]]
    } else {
        let [a, b] = section(0.49, 1.13, 0.64);
        &[[root, a, b], [a, tip, b]]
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
            BOUGH_SNOW,
        );
    }
}

/// Smooth tapered bark trunk with root flare and cylindrical UVs.
fn smooth_trunk(m: &mut PropMesh, seed: u64, sides: usize) {
    let bark = [0.125, 0.081, 0.059, 0.035];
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
                    let flutes = 1. + 0.075 * (3. * a + y * 1.4 + seed as f32).cos();
                    let p = center + Vec3::new(a.cos(), 0.0, a.sin()) * (rad * flare * flutes);
                    (p, n, i as f32 / sides as f32, ao)
                })
                .collect()
        })
        .collect();
    for pair in rings.windows(2) {
        let v0 = pair[0][0].0.y * 13.0;
        let v1 = pair[1][0].0.y * 13.0;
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
        return boulder::rock(shape - 3, lod);
    } else {
        // The outer sprays define the silhouette. RADII measures the
        // denser wood that brushes a skier underneath them.
        let width = [0.153, 0.222, 0.119][shape];
        let pine = [
            [0.013, 0.076, 0.059, 0.0],
            [0.021, 0.080, 0.046, 0.0],
            [0.011, 0.057, 0.064, 0.0],
        ][shape];
        if lod == 3 {
            // Skip transparent sides of the atlas in both the shadow and
            // colour passes. Trim the positions and UVs together so even a
            // narrow spruce keeps its scale and the same wind exposure.
            let left = [0.125, 0., 0.1875][shape];
            let right = 1. - left;
            let corner = |[u, v]: [f32; 2]| Vec3::new(2. * u - 1., 2. * v - 1., 0.);
            for uv in [
                [[left, 0.], [right, 0.], [left, 1.]],
                [[left, 1.], [right, 0.], [right, 1.]],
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
            // The long tiers carry the outline. Shorter, recessed fans
            // between them darken the core without filling in the notches.
            let layers = [13, 11, 15][shape];
            let mut rng = Pcg32::new(seed, 85);
            for i in 0..layers {
                let t = i as f32 / (layers - 1) as f32;
                let y = 0.17 + (t + 0.28 * t * (1. - t)) * 0.795;
                let tier = if i % 2 == 0 { 1. } else { 0.72 };
                let taper = 1. - 0.81 * t.powf([1.35, 1.33, 1.54][shape]);
                let r = width * taper * tier * rng.range(0.90, 1.04) as f32;
                let outer_shade = 0.78 + 0.28 * t;
                let bough_pine = [
                    pine[0] * outer_shade,
                    pine[1] * outer_shade,
                    pine[2] * outer_shade,
                    0.0,
                ];
                // Neighbouring fans catch the same drift. The short tiers
                // under their eaves and some exposed arms stay nearly bare.
                let shelter = if i % 2 == 1 { 0.26 } else { 1. };
                let count = 9 - i / 4 - 2 * (i % 2);
                for j in 0..count {
                    let phi = j as f32 * std::f32::consts::TAU / count as f32
                        + i as f32 * 2.4
                        + rng.range(-0.18, 0.18) as f32;
                    let dir = Vec3::new(phi.cos(), 0., phi.sin());
                    let y = y + r * rng.range(-0.075, 0.075) as f32;
                    let r = r * rng.range(0.83, 1.06) as f32;
                    let w = r * rng.range(0.31, 0.41) as f32;
                    let catch = 0.91 + 0.38 * (phi + i as f32 * 1.7).cos();
                    let load = shelter * catch * rng.range(0.62, 1.27) as f32;
                    let bare = load < 0.28;
                    let limb = plants::spruce::Limb {
                        dir,
                        root: y,
                        lowest: i == 0,
                        load,
                        slope: [0.29, 0.07, 0.53][shape],
                        reach: r,
                        width: w,
                        needles: bough_pine,
                        layer: if bare { 2 } else { usize::from(shape == 1) },
                    };
                    limb.draw(&mut m, lod);
                }
                plants::spruce::shoots(&mut m, seed + i as u64, n / 2, y, r, bough_pine);
            }
            ring(&mut m, seed, 5, [0.007, 0.972], [0., 1.], ice);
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
        Bush => plants::ALDERS.len(),
        // An empty quad and one quad per uphill party.
        Chair => 1 + crate::net::local::CABIN_PARTIES.len(),
        Crag | Fin => firn_world::scenery::granite::shapes(model),
        Needle | Chalk | Snag | Dwarf | Lumps => 3,
        Birch => firn_world::scenery::trunk::BIRCHES,
        Icefall => 4,
        OldPine => firn_world::scenery::trunk::PINES,
        Serac | Chalet | Refuge => 2,
        _ => 1,
    }
}
/// How far off each coarser mesh takes over, m for a model of size 1.
pub fn edges(model: Model) -> &'static [f32] {
    use Model::*;
    match model {
        Birch => &[5., 16., 30.],
        Crag => &[30.],
        Fin => &[45.],
        PerchRock => &[20., 70.],
        Serac => &[74.],
        Dwarf => &[14., 45., 90.],
        Bush => &[60.],
        Chair => &[150.],
        GondolaTower => &[68., 215.],
        Cabin => &[110., 260.],
        Groomer => &[38., 112.],
        CrowbarHut => &[55., 180.],
        m if m.has_platforms() => &[70., 260.],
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
        Bush => plants::bush(k, shape, lod),
        Straw => plants::straw(k),
        Snag => plants::snag(k, lod),
        OldPine => plants::old_pine(k, lod),
        Birch => plants::birch(k, lod),
        Log => plants::log(k),
        Crag | Fin => stone::granite::build(k, model, shape, lod),
        Needle => stone::needle(k, false),
        Chalk => stone::needle(k, true),
        PerchRock => stone::perch::build(k, lod),
        Icefall => stone::icefall(k),
        Serac => stone::serac(k, lod),
        Lumps => stone::lumps(k, shape),
        Hut => built::hut(k, false),
        RimeHut => built::hut(k, true),
        Refuge if shape == 1 => lodge::build(k),
        Refuge => built::refuge(k),
        Barn => built::barn(k),
        Chalet => built::chalet(k, [kit::TIMBER, kit::PLANK][shape % 2]),
        Church => built::church(k),
        Mast => built::mast(k),
        Cairn => stone::cairn(k, 0.),
        Cross => built::cross(k),
        Sign => built::sign(k),
        Pole => built::pole(k),
        Lantern => built::lantern(k),
        Floodlight => built::floodlight(k),
        PaperLantern => built::paper_lantern(k),
        Station => built::station(k),
        WestDock => dock::build(k, lod),
        EastDock => dock::folded::build(k, lod, &firn_world::scenery::head::EAST_DOCK),
        Icehouse => dock::folded::build(k, lod, &firn_world::scenery::head::ICEHOUSE),
        Crowbar => dock::folded::build(k, lod, &firn_world::scenery::head::CROWBAR),
        CrowbarHut => dock::wind::build(k, lod),
        Sugarhouse => dock::folded::build(k, lod, &firn_world::scenery::head::SUGARHOUSE),
        Chair => park_chair::build(k, shape.checked_sub(1), lod == 0),
        GondolaTower if lod > 0 => lift::tower(k, lod == 2),
        Cabin if lod > 0 => lift::cabin(k, lod == 2),
        GondolaTower => built::gondola_tower(k),
        Cabin => built::cabin(k),
        Groomer => groomer::build(k, lod),
    }
    kit.mesh
}
/// The ropes of a lift, from its lowest post.
pub fn cable(rope: &firn_world::scenery::Rope, line: &[glam::DVec3]) -> PropMesh {
    let mut m = PropMesh::default();
    let start = rope.posts[0];
    let along = rope.along();
    let side = glam::DVec3::new(-along.y, 0., along.x);
    const N: u32 = 4;
    for s in [-1., 1.] {
        let first = m.vertices.len() as u32;
        let offset = side * (s * firn_world::scenery::Rope::GAUGE);
        for &point in line {
            let p = point + offset - start;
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

    // The rigid decks start just above zero so that only their piers stretch
    // down the slope. Exempt a deck only where every bearing meets a deep pier.
    fn supported_decks(faces: &[(usize, [PropVertex; 3])]) -> Vec<usize> {
        let mut bounds = HashMap::new();
        for (piece, face) in faces {
            let (lo, hi) = bounds.entry(*piece).or_insert((Vec3::MAX, Vec3::MIN));
            for v in face {
                let p = Vec3::from(v.position);
                *lo = lo.min(p);
                *hi = hi.max(p);
            }
        }
        let post = firn_world::scenery::STATION_POST as f32;
        let spans = |lo: Vec3, hi: Vec3, (x, z)| lo.x < x && x < hi.x && lo.z < z && z < hi.z;
        let mut decks = vec![];
        for seats in [
            &[(-post, -2.6), (-post, 2.6)][..],
            &[(post, -2.6), (post, 2.6)],
            &[(3.6, -3.8)],
        ] {
            for (&piece, &(lo, hi)) in &bounds {
                if (0.0..0.05).contains(&lo.y)
                    && seats.iter().all(|&seat| {
                        spans(lo, hi, seat)
                            && bounds.values().any(|&(foot, top)| {
                                foot.y < -1. && top.y >= lo.y && spans(foot, top, seat)
                            })
                    })
                {
                    assert!(!decks.contains(&piece));
                    decks.push(piece);
                    break;
                }
            }
        }
        decks
    }

    /// Undersides of the parts that reach the ground, in units of the model: their
    /// faces that look down. Icicles, boughs and eaves may well
    /// hang over the snow, so only the lowest of them count, but of rock all that
    /// belong to a slanting underside.
    fn soles(mesh: &PropMesh, model: Model) -> Vec<[Vec3; 3]> {
        use Model::*;
        let rock = matches!(
            model,
            Crag | Fin | Needle | Chalk | PerchRock | Icefall | Serac | Lumps
        );
        let faces = parts(mesh);
        let decks = if model == Station {
            supported_decks(&faces)
        } else {
            vec![]
        };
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
            if low < 0.05
                && f[0].normal[1] < -0.5
                && face.iter().any(|p| p.y < most)
                && !decks.contains(&piece)
            {
                soles.push(face);
            }
        }
        soles
    }

    #[test]
    fn station_decks_need_both_platform_piers_and_the_cabin_base() {
        let mesh = scenery(Model::Station, 0, 0);
        let decks = supported_decks(&parts(&mesh));
        assert_eq!(decks.len(), 3);
        assert!(
            soles(&mesh, Model::Station)
                .iter()
                .flatten()
                .all(|p| p.y < 0.)
        );

        // Lift each foot in turn. Both it and the deck it supported
        // must now be checked against the snow.
        let post = firn_world::scenery::STATION_POST as f32;
        for (x, z) in [
            (-post, -2.6),
            (-post, 2.6),
            (post, -2.6),
            (post, 2.6),
            (3.6, -3.8),
        ] {
            let mut loose = scenery(Model::Station, 0, 0);
            for v in &mut loose.vertices {
                let [a, y, b] = v.position;
                if (a - x).hypot(b - z) < 1.5 && y < -1. {
                    v.position[1] = 0.03;
                }
            }
            assert_eq!(supported_decks(&parts(&loose)).len(), 2);
            let feet = soles(&loose, Model::Station);
            assert!(feet.iter().flatten().any(|p| p.y == 0.03));
            assert!(feet.iter().flatten().any(|p| (0.0..0.02).contains(&p.y)));
        }
    }

    #[test]
    fn alder_stems_stay_put_across_detail_levels() {
        for shape in 0..shapes(Model::Bush) {
            let stems = |lod| {
                scenery(Model::Bush, shape, lod)
                    .vertices
                    .into_iter()
                    .filter(|v| v.meta[2] == f32::from(PropMat::Bark as u8))
                    .map(|v| v.position)
                    .collect::<Vec<_>>()
            };
            let near = stems(0);
            assert!(!near.is_empty());
            assert_eq!(near, stems(1), "alder shape {shape}");
        }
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
            Crag, Fin, Lumps, Dwarf, Bush, Straw, Pole, Needle, Chalk, Serac,
        ];
        let mut w = firn_world::World::build(firn_world::home()).unwrap();
        w.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        // Look for the pieces where the ground is the most level first. What
        // lies on a slope is skewed along it, and its contacts are not.
        let mut things = vec![];
        w.things(0., 0., 1e4, &mut |t| things.push(*t));
        things.sort_by(|a, b| a.tilt.length().total_cmp(&b.tilt.length()));
        for t in &things {
            // Each shape and level of detail must reach the ground on a slope.
            if shapes(t.model) > 0 {
                let shape = t.variant as usize % shapes(t.model);
                let (soles, low) = feet.entry((t.model as usize, shape)).or_insert_with(|| {
                    let soles: Vec<_> = (0..=edges(t.model).len())
                        .flat_map(|lod| soles(&scenery(t.model, shape, lod), t.model))
                        .collect();
                    let points = scenery(t.model, shape, 0).vertices;
                    let low = points.iter().map(|v| v.position[1]).fold(0., f32::min);
                    (soles, low)
                });
                // As it is drawn, with the legs of a raised tower down to the snow.
                let t = crate::scenery::seat_tower(*t, *low);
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
                        "{:?} at {:?} hangs {gap} m above ground",
                        t.model,
                        t.position
                    );
                }
            }
            if !models.contains(&t.model) {
                continue;
            }
            let shape = t.variant as usize % shapes(t.model);
            if !seen.insert((t.model, shape)) {
                continue;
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
                } else if matches!(t.model, Crag | Fin) {
                    w.rock_blocks(p.x, p.z, 0., &mut |block| {
                        hit |= block
                            .iter()
                            .all(|plane| (p - plane.point).dot(plane.normal) <= 0.);
                    });
                } else {
                    // The middle of the box around a leaning block can be just outside it.
                    let near = 0.03 * t.size;
                    w.obstacles(p.x, p.z, near, &mut |o| {
                        hit |= o.kind == ObstacleKind::Rock
                            && !o.is_whole()
                            && p.distance(o.position) <= o.radius + near;
                    });
                }
                assert!(hit, "{:?} {shape} misses {mid:?}", t.model);
                checked += 1;
            }
            assert!(checked > 0);
            println!("{:?} {shape}: {checked} pieces", t.model);
        }
        for model in models {
            for shape in 0..shapes(model) {
                assert!(seen.contains(&(model, shape)), "untested {model:?} {shape}");
            }
        }
    }

    #[test]
    fn birch_keeps_three_separate_stems_above_the_fork() {
        for shape in 0..shapes(Model::Birch) {
            for lod in 0..=edges(Model::Birch).len() {
                let tree = scenery(Model::Birch, shape, lod);
                // Intersect the stems above the common fork and below the
                // first side branch. Count clusters in the horizontal plane.
                let mut stems = Vec::<Vec3>::new();
                for tri in tree.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| Vec3::from(tree.vertices[i as usize].position));
                    for (p, q) in [(a, b), (b, c), (c, a)] {
                        if (p.y < 0.42) == (q.y < 0.42) {
                            continue;
                        }
                        let at = p.lerp(q, (0.42 - p.y) / (q.y - p.y));
                        if stems.iter().all(|s| s.distance(at) > 0.035) {
                            stems.push(at);
                        }
                    }
                }
                assert_eq!(stems.len(), 3, "shape {shape}, lod {lod}: {stems:?}");
            }
        }
    }

    #[test]
    fn stone_pine_snow_has_a_cutout_and_faces_up_at_each_distance() {
        for shape in 0..shapes(Model::OldPine) {
            for lod in 0..=edges(Model::OldPine).len() {
                let mesh = scenery(Model::OldPine, shape, lod);
                let mut caps = 0;
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let v = tri.map(|i| mesh.vertices[i as usize]);
                    if v[0].meta[2] != PropMat::Snow as u8 as f32 {
                        continue;
                    }
                    assert!(v.iter().all(|p| p.meta[3] == BOUGH_SNOW));
                    // The shader shades the back of a cap as dark needles.
                    let [a, b, c] = v.map(|p| Vec3::from(p.position));
                    let n = v.map(|p| Vec3::from(p.normal)).into_iter().sum::<Vec3>();
                    assert!((b - a).cross(c - a).dot(n) > 0.);
                    caps += 1;
                }
                assert!(caps > 0);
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
    #[test]
    fn plants_far_away_cost_little() {
        use Model::*;
        for model in [Dwarf, Bush, Snag, OldPine, Birch] {
            for shape in 0..shapes(model) {
                let count = |lod| scenery(model, shape, lod).indices.len() / 3;
                let counts: Vec<_> = (0..=edges(model).len()).map(count).collect();
                assert!(counts.is_sorted_by(|a, b| a > b), "{model:?} {counts:?}");
                let budget = match model {
                    Birch => 16,
                    OldPine => 120,
                    _ => 400,
                };
                assert!(*counts.last().unwrap() <= budget, "{model:?} {counts:?}");
            }
        }
    }

    #[test]
    fn bell_house_snow_cap_clears_the_skiable_deck() {
        let refuge = scenery(Model::Refuge, 0, 0);
        // The backup cap sits above the timber coping but below the
        // skiable snow at y = 0.23 (Scenery::deck).
        let mut top = f32::NEG_INFINITY;
        for vertex in &refuge.vertices {
            let [_, y, z] = vertex.position;
            if z > 4.35 && y < 0.5 && vertex.meta[2] == PropMat::Snow as u8 as f32 {
                top = top.max(y);
            }
        }
        assert!(top > 0.16 && top <= 0.21, "snow cap at {top}");
    }

    #[test]
    fn bell_house_ground_floor_window_frames_are_timber() {
        let refuge = scenery(Model::Refuge, 0, 0);
        let mut pieces = std::collections::HashSet::new();
        for (piece, tri) in parts(&refuge) {
            // Outward faces proud of the recessed glass, below the belt
            // course. Exclude the porch, rack backs, corner stones and snow.
            let v = tri[0];
            let centre = tri.iter().map(|v| Vec3::from(v.position)).sum::<Vec3>() / 3.;
            let [x, y, z] = centre.to_array();
            let along = v.normal[2] * z.signum() > 0.99
                && (1.9..6.5).contains(&x.abs())
                && (4.14..4.32).contains(&z.abs());
            let gable =
                v.normal[0] * x.signum() > 0.99 && (7.59..7.77).contains(&x.abs()) && z.abs() < 3.;
            if (along || gable)
                && (0.8..2.65).contains(&y)
                && v.meta[2] != PropMat::Snow as u8 as f32
            {
                assert_eq!(
                    v.meta[2],
                    PropMat::Timber as u8 as f32,
                    "frame at {:?}",
                    v.position
                );
                pieces.insert(piece);
            }
        }
        // Two jambs, a lintel, a sill and both inset bars per opening.
        assert_eq!(pieces.len(), 12 * 6);
    }

    /// Alpine buildings need grounded foundations and recessed glazing.
    #[test]
    fn bell_house_and_alpine_buildings_are_grounded_and_well_formed() {
        use Model::*;
        for model in [Refuge, Hut, RimeHut, Barn, Chalet, Church, Station] {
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

    /// Check both directions. The chips can move a few centimetres off
    /// a plane but the corners must stay put through the changes of mesh.
    #[test]
    fn jagged_rocks_are_hit_where_they_are_drawn() {
        use firn_world::scenery::granite;
        for model in [Model::Crag, Model::Fin] {
            for shape in 0..shapes(model) {
                let mut blocks = Vec::new();
                granite::blocks(model, shape, &mut |b| blocks.push(b.to_vec()));
                assert!((1..=4).contains(&blocks.len()));
                for lod in 0..=edges(model).len() {
                    let mesh = scenery(model, shape, lod);
                    let mut corners = vec![];
                    for vertex in &mesh.vertices {
                        let p = Vec3::from(vertex.position).as_dvec3();
                        assert!(
                            blocks.iter().any(|planes| planes
                                .iter()
                                .filter(|f| f.normal.y == 0.)
                                .all(|f| (p - f.point).dot(f.normal) <= 1e-6)),
                            "{model:?} {shape} {lod} overhangs the footprint at {p}"
                        );
                        if vertex.meta[2] == PropMat::Snow as u8 as f32 {
                            continue;
                        }
                        assert!(
                            blocks.iter().any(|planes| planes
                                .iter()
                                .all(|f| (p - f.point).dot(f.normal) <= 0.0051)),
                            "{model:?} {shape} {lod} outside {p}"
                        );
                        corners.push(p);
                    }
                    assert!(!corners.is_empty());
                    for planes in &blocks {
                        for face in planes {
                            let on_face = corners
                                .iter()
                                .filter(|&&v| {
                                    (v - face.point).dot(face.normal).abs() < 0.0046
                                        && planes
                                            .iter()
                                            .all(|f| (v - f.point).dot(f.normal) < 0.0046)
                                })
                                .count();
                            assert!(on_face >= 3, "{model:?} {shape} {lod} missing {face:?}");
                        }
                    }
                }
            }
        }
    }
}
