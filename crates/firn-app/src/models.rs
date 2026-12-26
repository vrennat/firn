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
// Closed branch sections with smooth radial normals, baked interior-to-tip AO,
// and cantilever flex weights so branches bend organically when brushed by the skier.
fn bough(
    m: &mut PropMesh,
    dir: Vec3,
    y: f32,
    r: f32,
    width: f32,
    ice: [f32; 4],
    pine: [f32; 4],
    bare: bool,
) {
    let side = Vec3::Y.cross(dir);
    let profile: [(f32, f32); 8] = [
        (-1., 0.),
        (-0.68, 0.62),
        (0., 1.),
        (0.68, 0.62),
        (1., 0.),
        (0.65, -0.62),
        (0., -1.1),
        (-0.65, -0.62),
    ];
    let row = |t: f32, scale: f32| {
        let center = r * dir * t + Vec3::Y * (y + r * (0.24 - 0.15 * t - 0.29 * t * t));
        let w = width * scale;
        let h = (r * 0.117 + 0.005) * scale;
        let pts = profile.map(|(u, v)| center + side * (u * w) + Vec3::Y * (v * h));
        let nors =
            profile.map(|(u, v)| (side * u + Vec3::Y * v + dir * (0.18 * t)).normalize_or(Vec3::Y));
        let ao = (0.44 + 0.56 * t.clamp(0.0, 1.0)).clamp(0.42, 1.0);
        let flex = (0.12 + 0.88 * t.clamp(0.0, 1.0).powi(2)).clamp(0.0, 1.0);
        (pts, nors, ao, flex)
    };
    let mut prev = row(-0.09, 0.);
    for (t, k) in [(0.42, 1.), (0.8, 0.62), (0.91, 0.51), (1., 0.)] {
        let curr = row(t, k);
        for j in 0..8 {
            let i = (j + 1) % 8;
            let snowy = j < 4 && !bare && (t < 0.9 || j == 1 || j == 2);
            let color = if snowy { ice } else { pine };
            let mat = if snowy { PropMat::Snow } else { PropMat::Bark };
            let u0 = j as f32 / 8.0;
            let u1 = (j + 1) as f32 / 8.0;
            if t != 0.42 {
                tri_ext(
                    m,
                    [prev.0[j], curr.0[j], prev.0[i]],
                    [prev.1[j], curr.1[j], prev.1[i]],
                    [[u0, 0.0], [u0, t], [u1, 0.0]],
                    color,
                    [prev.2, curr.2, prev.2],
                    [prev.3, curr.3, prev.3],
                    mat,
                    0.0,
                );
            }
            if t != 1. {
                tri_ext(
                    m,
                    [prev.0[i], curr.0[j], curr.0[i]],
                    [prev.1[i], curr.1[j], curr.1[i]],
                    [[u1, 0.0], [u0, t], [u1, t]],
                    color,
                    [prev.2, curr.2, curr.2],
                    [prev.3, curr.3, curr.3],
                    mat,
                    0.0,
                );
            }
        }
        prev = curr;
    }
}

/// Curved, drooping alpha-tested foliage spray card extending along `dir`.
#[allow(clippy::too_many_arguments)]
fn foliage_card(
    m: &mut PropMesh,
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
    // 2 segments along the spray for natural snow-laden arch & bend.
    let mid = root + dir * (length * 0.52) - Vec3::Y * (droop * 0.30);
    let tip = root + dir * length - Vec3::Y * droop;
    let r_l = root - s_vec * (half_width * 0.72);
    let r_r = root + s_vec * (half_width * 0.72);
    let m_l = mid - s_vec * half_width - Vec3::Y * (half_width * 0.14);
    let m_r = mid + s_vec * half_width - Vec3::Y * (half_width * 0.14);
    let t_l = tip - s_vec * (half_width * 0.58) - Vec3::Y * (half_width * 0.10);
    let t_r = tip + s_vec * (half_width * 0.58) - Vec3::Y * (half_width * 0.10);

    let n_m = (n_base + dir * 0.15).normalize_or(Vec3::Y);
    let n_t = (n_base + dir * 0.35 - Vec3::Y * 0.15).normalize_or(Vec3::Y);
    let ao0 = base_ao;
    let ao1 = (base_ao + 0.25).min(1.0);
    let ao2 = 1.0;
    let f0 = base_flex;
    let f1 = (base_flex + 0.42).min(1.0);
    let f2 = 1.0;

    // Lower half (root -> mid)
    tri_ext(
        m,
        [r_l, r_r, m_r],
        [n_base, n_base, n_m],
        [[0.0, 0.0], [1.0, 0.0], [1.0, 0.52]],
        color,
        [ao0, ao0, ao1],
        [f0, f0, f1],
        PropMat::Foliage,
        card_layer,
    );
    tri_ext(
        m,
        [r_l, m_r, m_l],
        [n_base, n_m, n_m],
        [[0.0, 0.0], [1.0, 0.52], [0.0, 0.52]],
        color,
        [ao0, ao1, ao1],
        [f0, f1, f1],
        PropMat::Foliage,
        card_layer,
    );
    // Upper half (mid -> tip)
    tri_ext(
        m,
        [m_l, m_r, t_r],
        [n_m, n_m, n_t],
        [[0.0, 0.52], [1.0, 0.52], [1.0, 1.0]],
        color,
        [ao1, ao1, ao2],
        [f1, f1, f2],
        PropMat::Foliage,
        card_layer,
    );
    tri_ext(
        m,
        [m_l, t_r, t_l],
        [n_m, n_t, n_t],
        [[0.0, 0.52], [1.0, 1.0], [0.0, 1.0]],
        color,
        [ao1, ao2, ao2],
        [f1, f2, f2],
        PropMat::Foliage,
        card_layer,
    );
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
    let n = [10, 7, 5, 4][lod];
    let seed = shape as u64 * 13;
    let ice = [0.84, 0.94, 1., 1.];
    if shape >= 3 {
        // Sculpted stratified granite forest boulders with concave facets, cavity AO, and snow caps.
        let h = [0.76, 1.32, 0.98][shape - 3];
        let mut k = kit::Kit::new(seed + 71);
        let subdiv = [2, 1, 0, 0][lod];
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
            // 8x8 octahedral impostor billboard: quad in local [-1, 1]^2; vertex shader
            // expands it into the camera-facing octahedral frame around (0, 0.48, 0).
            let a = Vec3::new(-1.0, -1.0, 0.0);
            let b = Vec3::new(1.0, -1.0, 0.0);
            let c = Vec3::new(-1.0, 1.0, 0.0);
            let d = Vec3::new(1.0, 1.0, 0.0);
            tri_ext(
                &mut m,
                [a, b, c],
                [Vec3::Z; 3],
                [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                pine,
                [1.0; 3],
                [0.0; 3],
                PropMat::Plain,
                0.0,
            );
            tri_ext(
                &mut m,
                [c, b, d],
                [Vec3::Z; 3],
                [[0.0, 1.0], [1.0, 0.0], [1.0, 1.0]],
                pine,
                [1.0; 3],
                [0.0; 3],
                PropMat::Plain,
                0.0,
            );
        } else {
            smooth_trunk(&mut m, seed, if lod == 0 { 8 } else { 6 });
            // Use exactly the same whorls and broken twigs at each LOD.
            // Simplify the cross section, never the outline of the crown.
            let layers = [17, 15, 19][shape];
            let mut rng = Pcg32::new(seed, 85);
            for i in 0..layers {
                let t = i as f32 / layers as f32;
                let y = 0.13 + t * 0.845;
                let r = width
                    * (1. - 0.87 * t.powf([1.18, 0.89, 1.67][shape]))
                    * rng.range(0.85, 1.10) as f32;
                let outer_shade = 0.78 + 0.28 * t;
                let bough_pine = [
                    pine[0] * outer_shade,
                    pine[1] * outer_shade,
                    pine[2] * outer_shade,
                    0.0,
                ];
                let core_shade = 0.42 + 0.34 * t;
                let core_pine = [
                    pine[0] * core_shade,
                    pine[1] * core_shade,
                    pine[2] * core_shade,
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
                    let card_layer = if bare {
                        2.0
                    } else if shape == 1 {
                        1.0
                    } else {
                        0.0
                    };
                    let base_ao = 0.48 + 0.34 * t;
                    if lod == 0 {
                        // Solid snow-carrying bough core + feathery alpha-tested foliage cards.
                        bough(&mut m, dir, y, r, w, ice, bough_pine, bare);
                        let root = Vec3::Y * (y + r * 0.14) + dir * (r * 0.16);
                        // Two crossed arching needle sprays giving lush, soft silhouette & translucency.
                        foliage_card(
                            &mut m,
                            root,
                            dir,
                            side,
                            r * 1.06,
                            w * 1.48,
                            r * 0.24,
                            0.44,
                            bough_pine,
                            card_layer,
                            base_ao,
                            0.22,
                        );
                        foliage_card(
                            &mut m,
                            root - Vec3::Y * (r * 0.04),
                            dir,
                            side,
                            r * 1.02,
                            w * 1.38,
                            r * 0.32,
                            -0.48,
                            bough_pine,
                            card_layer,
                            base_ao * 0.92,
                            0.25,
                        );
                    } else if lod == 1 {
                        // Mid LOD: snow pillow rib + crossed alpha-tested foliage cards.
                        let root = Vec3::Y * (y + 0.24 * r) + dir * (r * 0.08);
                        foliage_card(
                            &mut m,
                            root,
                            dir,
                            side,
                            r * 1.12,
                            w * 1.55,
                            r * 0.28,
                            0.24,
                            bough_pine,
                            card_layer,
                            base_ao,
                            0.20,
                        );
                        foliage_card(
                            &mut m,
                            root - Vec3::Y * (r * 0.05),
                            dir,
                            side,
                            r * 1.05,
                            w * 1.40,
                            r * 0.34,
                            -0.30,
                            bough_pine,
                            card_layer,
                            base_ao * 0.92,
                            0.24,
                        );
                        if !bare {
                            let mid = Vec3::Y * (y + 0.05 * r) + dir * (r * 0.50);
                            let tip = Vec3::Y * (y - 0.18 * r) + dir * (r * 0.92);
                            let cap_n = Vec3::new(dir.x * 0.25, 0.95, dir.z * 0.25).normalize();
                            tri_ext(
                                &mut m,
                                [root, mid + side * w, tip],
                                [cap_n; 3],
                                [[0.0, 0.0], [1.0, 0.5], [0.5, 1.0]],
                                ice,
                                [base_ao, 0.9, 1.0],
                                [0.12, 0.55, 1.0],
                                PropMat::Snow,
                                0.0,
                            );
                            tri_ext(
                                &mut m,
                                [root, tip, mid - side * w],
                                [cap_n; 3],
                                [[0.0, 0.0], [0.5, 1.0], [0.0, 0.5]],
                                ice,
                                [base_ao, 1.0, 0.9],
                                [0.12, 1.0, 0.55],
                                PropMat::Snow,
                                0.0,
                            );
                        }
                    } else {
                        // Coarse 3D LOD (lod == 2): single arching foliage card + snow wedge.
                        let root = Vec3::Y * (y + 0.22 * r) + dir * (r * 0.08);
                        foliage_card(
                            &mut m,
                            root,
                            dir,
                            side,
                            r * 1.15,
                            w * 1.60,
                            r * 0.28,
                            if j % 2 == 0 { 0.18 } else { -0.18 },
                            bough_pine,
                            card_layer,
                            base_ao,
                            0.18,
                        );
                    }
                }
                ring(
                    &mut m,
                    seed + i as u64,
                    n,
                    [r * 0.44, y - r * 0.08],
                    [0., (y + 0.112).min(1.)],
                    core_pine,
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
        Crag | Lava => &[30.],
        Dwarf => &[45.],
        Bush => &[60.],
        Snag | OldPine => &[14.],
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
        Fin => stone::fin(k, shape),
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

/// A bamboo pole with a pennant towards +X that faces -Z, in metres.
pub fn flag(cloth: [f32; 3]) -> PropMesh {
    let mut m = PropMesh::default();
    let cane = [0.42, 0.25, 0.09, 0.];
    ring(&mut m, 1, 5, [0.028, -0.4], [0.02, 2.3], cane);
    let [r, g, b] = cloth;
    let cloth = [r, g, b, 0.];
    let at = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    // A bend in the cloth catches the light. The back has its own normals.
    for z in [-0.004, 0.004] {
        let (a, b) = (at(0., 2.26, z), at(0., 1.56, z));
        let (c, d) = (at(0.5, 2.18, z + 0.07), at(0.5, 1.64, z + 0.07));
        let tip = at(0.95, 1.91, z);
        for [u, v, w] in [[a, c, b], [b, c, d], [c, tip, d]] {
            if z < 0. {
                tri(&mut m, u, v, w, cloth);
            } else {
                tri(&mut m, u, w, v, cloth);
            }
        }
    }
    m
}

/// Twin-pole alpine expedition gate post extending inward along `+X`.
///
/// Both sides share dark obsidian frames and deep signal-crimson panels so they read
/// together against snow, storm fog, sky, and pines from 100 m away. Without colour
/// vision, the skier's left side (`!right_side`) is a single solid block with a flat
/// top crown, while the skier's right side (`right_side`) is a split twin-bar banner
/// with a wide daylight gap and pointed finial. Later gates (`!next`) are smaller and
/// muted so the next gate always commands the line.
pub fn expedition_gate(next: bool, right_side: bool) -> PropMesh {
    let mut m = PropMesh::default();
    let s = if next { 1.0_f32 } else { 0.56_f32 };
    let width = 3.1 * s;
    let top = 5.6 * s;
    let pole_r = if next { 0.13 } else { 0.07 };
    let (frame, panel, accent) = if next {
        (
            [0.008, 0.009, 0.014, 0.0],
            [0.92, 0.035, 0.010, 0.0],
            [0.96, 0.78, 0.16, 0.0],
        )
    } else {
        (
            [0.20, 0.22, 0.25, 0.0],
            [0.36, 0.16, 0.14, 0.0],
            [0.48, 0.42, 0.34, 0.0],
        )
    };
    let post = |m: &mut PropMesh, cx: f32, y0: f32, y1: f32, r: f32, color: [f32; 4]| {
        let sides = 6;
        let pt = |i: usize, y: f32| {
            let a = i as f32 * std::f32::consts::TAU / sides as f32;
            Vec3::new(cx + r * a.cos(), y, r * a.sin())
        };
        for i in 0..sides {
            let (a, b) = (pt(i, y0), pt(i, y1));
            let (c, d) = (pt(i + 1, y0), pt(i + 1, y1));
            tri(m, a, b, c, color);
            tri(m, b, d, c, color);
            tri(m, Vec3::new(cx, y1, 0.), d, b, color);
        }
    };
    let quad = |m: &mut PropMesh, x0: f32, x1: f32, y0: f32, y1: f32, z_off: f32, color| {
        for sign in [-1.0_f32, 1.0] {
            let z = sign * z_off;
            let a = Vec3::new(x0, y0, z);
            let b = Vec3::new(x1, y0, z);
            let c = Vec3::new(x0, y1, z);
            let d = Vec3::new(x1, y1, z);
            if sign < 0. {
                tri(m, a, c, b, color);
                tri(m, c, d, b, color);
            } else {
                tri(m, a, b, c, color);
                tri(m, c, b, d, color);
            }
        }
    };
    let tri2 =
        |m: &mut PropMesh, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), z_off: f32, color| {
            for sign in [-1.0_f32, 1.0] {
                let z = sign * z_off;
                let a = Vec3::new(p0.0, p0.1, z);
                let b = Vec3::new(p1.0, p1.1, z);
                let c = Vec3::new(p2.0, p2.1, z);
                if sign < 0. {
                    tri(m, a, c, b, color);
                } else {
                    tri(m, a, b, c, color);
                }
            }
        };

    // Twin vertical poles anchor the wide gate panel and bury 0.6 m into the slope.
    post(&mut m, 0.0, -0.6, top, pole_r, frame);
    post(&mut m, width, -0.6, top * 0.98, pole_r * 0.92, frame);

    if !right_side {
        // Skier's left post: one solid dark-framed crimson block + flat square crown + inward chevron.
        let (y0, y1) = (2.00 * s, 5.45 * s);
        let pad = 0.44 * s;
        quad(&mut m, 0.0, width, y1 - pad, y1, 0.025, frame);
        quad(&mut m, 0.0, width, y0, y0 + pad, 0.025, frame);
        quad(&mut m, 0.0, pad, y0 + pad, y1 - pad, 0.025, frame);
        quad(
            &mut m,
            width - pad * 0.85,
            width,
            y0 + pad,
            y1 - pad,
            0.025,
            frame,
        );
        quad(
            &mut m,
            pad,
            width - pad * 0.85,
            y0 + pad,
            y1 - pad,
            0.022,
            panel,
        );
        // Large bright gold inward-pointing chevron (reads cleanly against dark pines too).
        let ym = 0.5 * (y0 + y1);
        tri2(
            &mut m,
            (pad + 0.14 * s, ym - 0.82 * s),
            (width - pad - 0.10 * s, ym),
            (pad + 0.14 * s, ym + 0.82 * s),
            0.032,
            accent,
        );
        // Raised flat-top square crown above the outer pole (distinct greyscale silhouette).
        quad(&mut m, -0.28 * s, 1.24 * s, y1, y1 + 0.86 * s, 0.030, frame);
    } else {
        // Skier's right post: split twin horizontal bars with a wide open snow gap between them,
        // dark borders + crimson core + bright gold inner band (pops over both snow and pines),
        // and a pointed triangle finial above the outer pole.
        let bars = [(1.90 * s, 3.25 * s), (4.15 * s, 5.50 * s)];
        for (by0, by1) in bars {
            let rim = 0.30 * s;
            let stripe = 0.24 * s;
            let ym = 0.5 * (by0 + by1);
            quad(&mut m, 0.0, width, by1 - rim, by1, 0.025, frame);
            quad(&mut m, 0.0, width, by0, by0 + rim, 0.025, frame);
            quad(&mut m, 0.0, width, by0 + rim, by1 - rim, 0.022, panel);
            quad(
                &mut m,
                0.22 * s,
                width - 0.10 * s,
                ym - 0.5 * stripe,
                ym + 0.5 * stripe,
                0.030,
                accent,
            );
            // Inward-pointing gold pennant tip extending past the inner pole.
            tri2(
                &mut m,
                (width, by0 + rim * 0.5),
                (width + 0.72 * s, ym),
                (width, by1 - rim * 0.5),
                0.028,
                accent,
            );
        }
        // Pointed triangle finial above the outer pole (distinct from left's flat square crown).
        tri2(
            &mut m,
            (-0.42 * s, 5.50 * s),
            (0.84 * s, 5.50 * s),
            (0.21 * s, 6.60 * s),
            0.030,
            frame,
        );
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::terrain::Terrain;
    use std::collections::HashMap;

    #[test]
    fn each_bough_is_closed_and_carries_snow_on_top() {
        let mut m = PropMesh::default();
        bough(&mut m, Vec3::X, 0.3, 0.2, 0.08, [1.; 4], [0.; 4], false);
        let mut edges = HashMap::new();
        let mut upper = Vec3::ZERO;
        for face in m.vertices.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|v| v.position.map(f32::to_bits));
            for (u, v) in [(a, b), (b, c), (c, a)] {
                *edges.entry((u.min(v), u.max(v))).or_insert(0) += 1;
            }
            if face[0].color[3] > 0. {
                upper += Vec3::from(face[0].normal);
            }
        }
        assert!(upper.y > 0.);
        assert!(edges.values().all(|&count| count == 2));
    }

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
        let models = [
            Crag, Fin, Lava, Lumps, Dwarf, Bush, Straw, Pole, Needle, Chalk, Serac,
        ];
        for id in ["firn", "cinderbank"] {
            let mut w = firn_world::World::build(firn_world::mountain(id).unwrap()).unwrap();
            w.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
            w.things(0., 0., 1e4, &mut |t| {
                if !models.contains(&t.model) {
                    return;
                }
                let shape = t.variant as usize % shapes(t.model);
                if !seen.insert((t.model, shape)) {
                    return;
                }
                let mesh = scenery(t.model, shape, 0);
                let mut bounds = HashMap::new();
                for (piece, face) in parts(&mesh) {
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

    /// A thing is put down by the snow under its middle. On a steep slope its far
    /// side then hangs in the air, unless it goes on into the ground.
    #[test]
    fn nothing_hangs_over_its_slope() {
        use Model::*;
        let mut feet = HashMap::new();
        let mut worst = std::collections::BTreeMap::new();
        for place in firn_world::mountains() {
            let mut w = firn_world::World::build(place).unwrap();
            for weather in [0, 3] {
                let preset = &firn_sim::weather::presets()[weather];
                w.apply_conditions(preset, &Default::default());
                w.things(0., 0., 1e4, &mut |t| {
                    if shapes(t.model) == 0 {
                        return;
                    }
                    let shape = t.variant as usize % shapes(t.model);
                    let rock = [Crag, Lava, Fin, Needle, Chalk, Icefall, Serac, Lumps];
                    let soles = feet.entry((t.model as usize, shape)).or_insert_with(|| {
                        (0..=edges(t.model).len())
                            .flat_map(|lod| {
                                let mesh = scenery(t.model, shape, lod);
                                soles(&mesh, rock.contains(&t.model))
                            })
                            .collect::<Vec<_>>()
                    });
                    let (mut gap, mut deep) = (f64::MIN, 0f64);
                    for face in &*soles {
                        // One that runs down into the snow does not hang.
                        let off = face
                            .map(|p| {
                                let at = t.point(p.as_dvec3());
                                at.y - w.height(at.x, at.z)
                            })
                            .into_iter()
                            .fold(f64::MAX, f64::min);
                        (gap, deep) = (gap.max(off), deep.max(off / t.size));
                    }
                    let name = format!("{:?}", t.model);
                    let worst: &mut (f64, usize, usize, f64, String) = worst
                        .entry(name)
                        .or_insert((f64::MIN, 0, 0, 0., String::new()));
                    worst.1 += 1;
                    worst.2 += usize::from(gap > 0.1);
                    worst.3 = worst.3.max(deep);
                    if gap > worst.0 {
                        worst.0 = gap;
                        let p = t.position;
                        worst.4 = format!("{} {:.0} {:.0} size {:.1}", place.id, p.x, p.z, t.size);
                    }
                });
            }
        }
        for (model, (gap, all, bad, deep, at)) in &worst {
            println!("{model:12} {bad:5} of {all:5} hang, worst {gap:6.2} m at {at}; {deep:4.2}");
        }
        let bad: Vec<_> = worst.iter().filter(|(_, w)| w.0 > 0.1).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn expedition_gate_sides_and_next_differ() {
        let next_left = expedition_gate(true, false);
        let next_right = expedition_gate(true, true);
        let later_left = expedition_gate(false, false);
        let later_right = expedition_gate(false, true);
        for m in [&next_left, &next_right, &later_left, &later_right] {
            assert!(!m.vertices.is_empty() && !m.indices.is_empty());
        }
        // Left (solid block) and right (split twin-bar) have distinct geometry without colour vision.
        assert_ne!(next_left.vertices.len(), next_right.vertices.len());
        let max_y = |m: &PropMesh| {
            m.vertices
                .iter()
                .map(|v| v.position[1])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        assert!(max_y(&next_left) > max_y(&later_left) + 1.5);
        assert!(max_y(&next_right) > max_y(&later_right) + 1.5);
    }
}
