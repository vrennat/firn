//! Procedural skier, gear, and ski mesh generator.
//!
//! Produces a `SkinMesh` (4,000..7,000 triangles) with smooth normals, outward
//! CCW winding, up to 4 normalized bone weights per vertex across joints, and
//! bold early-2000s colour blocking. Skis are generated from a profile slice
//! `[(s, half_width, thickness)]` so physics ski presets can drive them directly.

use core::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::mesh::{SkinMesh, SkinVertex};

use super::skeleton::{Bone, SKI_BONE_U, SKI_BONES, Skeleton};

/// One longitudinal cross-section sample of a ski (tail to tip).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkiProfileSample {
    /// Longitudinal coordinate along the ski from boot centre, m (+ toward tip).
    pub s: f32,
    /// Half-width at this station, m.
    pub half_width: f32,
    /// Total thickness at this station, m.
    pub thickness: f32,
}

/// Default freeride all-mountain ski geometry (1.76 m, 132-98-118 mm).
pub fn default_ski_profile() -> Vec<SkiProfileSample> {
    // 15 stations from tail (-0.88) to tip (+0.88).
    let raw: [(f32, f32, f32); 15] = [
        (-0.880, 0.018, 0.005), // rounded tail tip
        (-0.840, 0.048, 0.007),
        (-0.760, 0.059, 0.009), // tail widest
        (-0.620, 0.056, 0.011),
        (-0.440, 0.052, 0.013),
        (-0.240, 0.049, 0.015), // waist aft
        (-0.080, 0.049, 0.016), // under boot
        (0.080, 0.049, 0.016),  // under boot
        (0.260, 0.051, 0.015),
        (0.460, 0.056, 0.013),
        (0.640, 0.063, 0.010),
        (0.760, 0.066, 0.008),  // shovel widest
        (0.835, 0.056, 0.0065), // tip taper
        (0.870, 0.032, 0.0055),
        (0.885, 0.012, 0.0045), // rounded shovel tip
    ];
    raw.iter()
        .map(|&(s, half_width, thickness)| SkiProfileSample {
            s,
            half_width,
            thickness,
        })
        .collect()
}

/// Colour palette (linear RGB) for an outfit and matching gear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutfitPalette {
    pub name: String,
    pub jacket_primary: [f32; 3],
    pub jacket_secondary: [f32; 3],
    pub jacket_accent: [f32; 3],
    pub pants_primary: [f32; 3],
    pub pants_stripe: [f32; 3],
    pub helmet: [f32; 3],
    pub helmet_stripe: [f32; 3],
    pub goggle_frame: [f32; 3],
    pub goggle_lens: [f32; 3],
    pub glove: [f32; 3],
    pub boot_primary: [f32; 3],
    pub boot_accent: [f32; 3],
    pub scarf_primary: [f32; 3],
    pub scarf_stripe: [f32; 3],
    pub pack_primary: [f32; 3],
    pub pack_accent: [f32; 3],
    pub ski_primary: [f32; 3],
    pub ski_secondary: [f32; 3],
    pub ski_accent: [f32; 3],
    pub pole_shaft: [f32; 3],
}

impl Default for OutfitPalette {
    fn default() -> Self {
        Self::alpine_blaze()
    }
}

impl OutfitPalette {
    /// High-contrast vermilion/navy/gold freeride kit.
    pub fn alpine_blaze() -> Self {
        Self {
            name: "Alpine Blaze".into(),
            jacket_primary: [0.85, 0.21, 0.03],
            jacket_secondary: [0.035, 0.06, 0.13],
            jacket_accent: [0.90, 0.72, 0.09],
            pants_primary: [0.045, 0.055, 0.085],
            pants_stripe: [0.85, 0.21, 0.03],
            helmet: [0.045, 0.05, 0.065],
            helmet_stripe: [0.88, 0.24, 0.04],
            goggle_frame: [0.88, 0.88, 0.90],
            goggle_lens: [0.94, 0.48, 0.05],
            glove: [0.05, 0.055, 0.065],
            boot_primary: [0.76, 0.78, 0.82],
            boot_accent: [0.85, 0.20, 0.03],
            scarf_primary: [0.92, 0.68, 0.06],
            scarf_stripe: [0.04, 0.06, 0.14],
            pack_primary: [0.05, 0.065, 0.10],
            pack_accent: [0.88, 0.25, 0.04],
            ski_primary: [0.85, 0.18, 0.03],
            ski_secondary: [0.04, 0.06, 0.12],
            ski_accent: [0.05, 0.68, 0.88],
            pole_shaft: [0.70, 0.73, 0.78],
        }
    }
}

/// Normalized up-to-4-bone vertex weights.
#[derive(Clone, Copy, Debug)]
struct SkinWeights {
    joints: [u16; 4],
    weights: [f32; 4],
}

impl SkinWeights {
    fn single(bone: Bone) -> Self {
        Self {
            joints: [bone.idx() as u16, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }
    }

    fn from_pairs(pairs: &[(Bone, f32)]) -> Self {
        let mut items: Vec<(u16, f32)> = Vec::with_capacity(pairs.len());
        for &(b, w) in pairs {
            if w > 1e-6 {
                let id = b.idx() as u16;
                if let Some(existing) = items.iter_mut().find(|x| x.0 == id) {
                    existing.1 += w;
                } else {
                    items.push((id, w));
                }
            }
        }
        items.sort_by(|a, b| b.1.total_cmp(&a.1));
        items.truncate(4);
        if items.is_empty() {
            return Self::single(Bone::Pelvis);
        }
        let sum: f32 = items.iter().map(|x| x.1).sum();
        let inv = if sum > 1e-6 { 1.0 / sum } else { 1.0 };
        let mut joints = [0u16; 4];
        let mut weights = [0.0f32; 4];
        let mut running = 0.0f32;
        for (i, &(j, w)) in items.iter().enumerate() {
            joints[i] = j;
            let nw = w * inv;
            weights[i] = nw;
            running += nw;
        }
        // Absorb floating-point rounding into the dominant weight.
        weights[0] += 1.0 - running;
        Self { joints, weights }
    }
}

/// Shading properties packed into `SkinVertex::material`.
#[derive(Clone, Copy, Debug)]
struct MatProps {
    gloss: f32,
    metal: f32,
    snow_cling: f32,
}

impl MatProps {
    const FABRIC: Self = Self {
        gloss: 0.18,
        metal: 0.0,
        snow_cling: 0.92,
    };
    const PANT_FABRIC: Self = Self {
        gloss: 0.22,
        metal: 0.0,
        snow_cling: 0.95,
    };
    const KNEE_PAD: Self = Self {
        gloss: 0.30,
        metal: 0.0,
        snow_cling: 0.80,
    };
    const GLOVE: Self = Self {
        gloss: 0.28,
        metal: 0.0,
        snow_cling: 0.85,
    };
    const HELMET: Self = Self {
        gloss: 0.68,
        metal: 0.06,
        snow_cling: 0.35,
    };
    const LENS: Self = Self {
        gloss: 0.96,
        metal: 0.55,
        snow_cling: 0.0,
    };
    const PLASTIC: Self = Self {
        gloss: 0.48,
        metal: 0.04,
        snow_cling: 0.45,
    };
    const BOOT: Self = Self {
        gloss: 0.58,
        metal: 0.05,
        snow_cling: 0.65,
    };
    const METAL: Self = Self {
        gloss: 0.86,
        metal: 0.92,
        snow_cling: 0.12,
    };
    const SKI_TOP: Self = Self {
        gloss: 0.78,
        metal: 0.08,
        snow_cling: 0.55,
    };
    const SKI_BASE: Self = Self {
        gloss: 0.45,
        metal: 0.0,
        snow_cling: 0.08,
    };

    fn to_array(self) -> [f32; 4] {
        [self.gloss, self.metal, self.snow_cling, 0.0]
    }
}

/// One vertex sample around a lofted ring.
#[derive(Clone, Copy)]
struct RingPoint {
    pos: Vec3,
    color: [f32; 3],
    mat: MatProps,
    weights: SkinWeights,
}

/// Incremental builder that produces guaranteed outward CCW geometry and smooth
/// area-weighted normals per part.
struct MeshBuilder {
    vertices: Vec<SkinVertex>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            vertices: Vec::with_capacity(3500),
            indices: Vec::with_capacity(18000),
        }
    }

    fn push_vert(&mut self, p: Vec3, color: [f32; 3], mat: MatProps, w: SkinWeights) -> u32 {
        let idx = self.vertices.len() as u32;
        self.vertices.push(SkinVertex {
            position: p.to_array(),
            normal: [0.0, 1.0, 0.0],
            color: [color[0], color[1], color[2], 1.0],
            material: mat.to_array(),
            joints: w.joints,
            weights: w.weights,
        });
        idx
    }

    fn push_tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.push(a);
        self.indices.push(b);
        self.indices.push(c);
    }

    /// Computes area-weighted smooth normals for a contiguous vertex/index slice.
    fn compute_part_normals(&mut self, vert_start: usize, idx_start: usize) {
        let mut accum = vec![Vec3::ZERO; self.vertices.len() - vert_start];
        let tris = &self.indices[idx_start..];
        for tri in tris.chunks_exact(3) {
            let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let a = Vec3::from_array(self.vertices[ia].position);
            let b = Vec3::from_array(self.vertices[ib].position);
            let c = Vec3::from_array(self.vertices[ic].position);
            let n = (b - a).cross(c - a);
            if ia >= vert_start {
                accum[ia - vert_start] += n;
            }
            if ib >= vert_start {
                accum[ib - vert_start] += n;
            }
            if ic >= vert_start {
                accum[ic - vert_start] += n;
            }
        }
        for (i, n) in accum.into_iter().enumerate() {
            let unit = n.normalize_or_zero();
            let unit = if unit.length_squared() < 1e-8 {
                Vec3::Y
            } else {
                unit
            };
            self.vertices[vert_start + i].normal = unit.to_array();
        }
    }

    /// Lofts a sequence of closed rings with guaranteed outward CCW winding.
    ///
    /// Convention: ring points advance CCW around the forward axis `T` (ring `i`
    /// -> ring `i+1`), i.e., `(p[i][k+1] - p[i][k]) x (p[i+1][k] - p[i][k])`
    /// points outward.
    fn add_loft(&mut self, rings: &[Vec<RingPoint>], cap_start: bool, cap_end: bool) {
        if rings.len() < 2 || rings[0].len() < 3 {
            return;
        }
        let segs = rings[0].len();
        let vert_start = self.vertices.len();
        let idx_start = self.indices.len();

        let mut ring_ids: Vec<Vec<u32>> = Vec::with_capacity(rings.len());
        for ring in rings {
            debug_assert_eq!(ring.len(), segs);
            let mut ids = Vec::with_capacity(segs);
            for pt in ring {
                ids.push(self.push_vert(pt.pos, pt.color, pt.mat, pt.weights));
            }
            ring_ids.push(ids);
        }

        for r in 0..(rings.len() - 1) {
            for k in 0..segs {
                let k1 = (k + 1) % segs;
                let p00 = ring_ids[r][k];
                let p10 = ring_ids[r][k1];
                let p11 = ring_ids[r + 1][k1];
                let p01 = ring_ids[r + 1][k];
                self.push_tri(p00, p10, p11);
                self.push_tri(p00, p11, p01);
            }
        }

        if cap_start {
            let first = &rings[0];
            let avg_pos = first.iter().fold(Vec3::ZERO, |acc, p| acc + p.pos) / (segs as f32);
            let c_id = self.push_vert(avg_pos, first[0].color, first[0].mat, first[0].weights);
            for k in 0..segs {
                let k1 = (k + 1) % segs;
                // Reverse winding so start cap normal faces -T (outward).
                self.push_tri(c_id, ring_ids[0][k1], ring_ids[0][k]);
            }
        }

        if cap_end {
            let last_r = rings.len() - 1;
            let last = &rings[last_r];
            let avg_pos = last.iter().fold(Vec3::ZERO, |acc, p| acc + p.pos) / (segs as f32);
            let c_id = self.push_vert(avg_pos, last[0].color, last[0].mat, last[0].weights);
            for k in 0..segs {
                let k1 = (k + 1) % segs;
                // Forward winding so end cap normal faces +T (outward).
                self.push_tri(c_id, ring_ids[last_r][k], ring_ids[last_r][k1]);
            }
        }

        self.compute_part_normals(vert_start, idx_start);
    }

    /// Adds a hard-edged oriented box (6 faces, 12 triangles, outward normals).
    fn add_box(
        &mut self,
        center: Vec3,
        rot: Quat,
        half_extents: Vec3,
        color: [f32; 3],
        mat: MatProps,
        weights: SkinWeights,
    ) {
        let hx = half_extents.x;
        let hy = half_extents.y;
        let hz = half_extents.z;

        // Six faces: (normal, 4 corners in CCW order looking at the face from outside).
        let faces: [(Vec3, [Vec3; 4]); 6] = [
            (
                Vec3::X,
                [
                    Vec3::new(hx, -hy, hz),
                    Vec3::new(hx, -hy, -hz),
                    Vec3::new(hx, hy, -hz),
                    Vec3::new(hx, hy, hz),
                ],
            ),
            (
                Vec3::NEG_X,
                [
                    Vec3::new(-hx, -hy, -hz),
                    Vec3::new(-hx, -hy, hz),
                    Vec3::new(-hx, hy, hz),
                    Vec3::new(-hx, hy, -hz),
                ],
            ),
            (
                Vec3::Y,
                [
                    Vec3::new(-hx, hy, hz),
                    Vec3::new(hx, hy, hz),
                    Vec3::new(hx, hy, -hz),
                    Vec3::new(-hx, hy, -hz),
                ],
            ),
            (
                Vec3::NEG_Y,
                [
                    Vec3::new(-hx, -hy, -hz),
                    Vec3::new(hx, -hy, -hz),
                    Vec3::new(hx, -hy, hz),
                    Vec3::new(-hx, -hy, hz),
                ],
            ),
            (
                Vec3::Z,
                [
                    Vec3::new(-hx, -hy, hz),
                    Vec3::new(hx, -hy, hz),
                    Vec3::new(hx, hy, hz),
                    Vec3::new(-hx, hy, hz),
                ],
            ),
            (
                Vec3::NEG_Z,
                [
                    Vec3::new(hx, -hy, -hz),
                    Vec3::new(-hx, -hy, -hz),
                    Vec3::new(-hx, hy, -hz),
                    Vec3::new(hx, hy, -hz),
                ],
            ),
        ];

        for (n_local, corners) in faces {
            let n = (rot * n_local).normalize();
            let mut ids = [0u32; 4];
            for (i, c) in corners.iter().enumerate() {
                let p = center + rot * *c;
                let id = self.push_vert(p, color, mat, weights);
                self.vertices[id as usize].normal = n.to_array();
                ids[i] = id;
            }
            self.push_tri(ids[0], ids[1], ids[2]);
            self.push_tri(ids[0], ids[2], ids[3]);
        }
    }

    /// Adds a smoothly shaded rounded pill/ellipsoid lofted along local Y.
    fn add_ellipsoid(
        &mut self,
        center: Vec3,
        rot: Quat,
        radii: Vec3,
        rings_n: usize,
        segs: usize,
        color_fn: impl Fn(Vec3) -> ([f32; 3], MatProps),
        weights: SkinWeights,
    ) {
        let mut rings = Vec::with_capacity(rings_n);
        for r in 0..rings_n {
            // Avoid degenerate poles by stepping slightly inside (-PI/2, PI/2).
            let v = (r as f32 + 0.5) / (rings_n as f32);
            let phi = -PI * 0.48 + v * PI * 0.96;
            let cy = phi.sin();
            let cr = phi.cos();
            let mut ring = Vec::with_capacity(segs);
            for k in 0..segs {
                let theta = (k as f32 / segs as f32) * TAU;
                // Right-handed basis with T = +Y: U = +Z, V = +X so U x V = +Y.
                let local_dir = Vec3::new(cr * theta.sin(), cy, cr * theta.cos());
                let local_pos = local_dir * radii;
                let (color, mat) = color_fn(local_dir);
                ring.push(RingPoint {
                    pos: center + rot * local_pos,
                    color,
                    mat,
                    weights,
                });
            }
            rings.push(ring);
        }
        self.add_loft(&rings, true, true);
    }

    fn finish(self) -> SkinMesh {
        SkinMesh {
            vertices: self.vertices,
            indices: self.indices,
        }
    }
}

/// Constructs an elliptical ring in plane `(u, v)` around `center`, where
/// `u x v = T` (the loft progression axis).
fn make_ring(
    center: Vec3,
    u: Vec3,
    v: Vec3,
    ru: f32,
    rv: f32,
    segs: usize,
    superellipse: f32,
    mut sample_fn: impl FnMut(f32, Vec3) -> ([f32; 3], MatProps, SkinWeights),
) -> Vec<RingPoint> {
    let mut ring = Vec::with_capacity(segs);
    for k in 0..segs {
        let theta = (k as f32 / segs as f32) * TAU;
        let ct = theta.cos();
        let st = theta.sin();
        // Superellipse squaring gives slightly chunky, athletic early-2000s shapes.
        let cu = ct.signum() * ct.abs().powf(superellipse);
        let sv = st.signum() * st.abs().powf(superellipse);
        let offset = u * (cu * ru) + v * (sv * rv);
        let pos = center + offset;
        let (color, mat, weights) = sample_fn(theta, pos);
        ring.push(RingPoint {
            pos,
            color,
            mat,
            weights,
        });
    }
    ring
}

/// Smoothstep in f32.
#[inline]
fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Builds the full procedural skier + gear + skis `SkinMesh` in bind pose.
///
/// `ski_profile` defines the ski shape from tail to tip (`s`, `half_width`,
/// `thickness`); pass `&default_ski_profile()` for the standard freeride ski.
pub fn build_character_mesh(
    skeleton: &Skeleton,
    palette: &OutfitPalette,
    ski_profile: &[SkiProfileSample],
) -> SkinMesh {
    let mut mb = MeshBuilder::new();

    build_jacket_torso(&mut mb, palette);
    build_jacket_pockets(&mut mb, palette);
    build_hood(&mut mb, skeleton, palette);
    build_scarf(&mut mb, skeleton, palette);
    build_backpack(&mut mb, skeleton, palette);
    build_head_helmet_goggles(&mut mb, skeleton, palette);
    build_arms_and_gloves(&mut mb, skeleton, palette);
    build_pelvis_and_pants(&mut mb, skeleton, palette);
    build_boots(&mut mb, skeleton, palette);
    build_bindings(&mut mb, skeleton, palette);
    build_skis(&mut mb, skeleton, palette, ski_profile);
    build_poles(&mut mb, skeleton, palette);

    mb.finish()
}

/// Jacket torso from flared hem (`y = 0.89`) up to high wind collar (`y = 1.62`).
/// Uses 14 segments around + bold early-2000s diagonal chevron colour blocking.
fn build_jacket_torso(mb: &mut MeshBuilder, pal: &OutfitPalette) {
    // (y, z_center, rx_width, rz_depth, squaring)
    let stations: [(f32, f32, f32, f32, f32); 12] = [
        (0.895, -0.025, 0.215, 0.145, 0.88), // flared lower hem edge
        (0.955, -0.025, 0.210, 0.142, 0.88), // hem skirt
        (1.030, -0.025, 0.195, 0.135, 0.88), // hip/waist belt line
        (1.110, -0.022, 0.185, 0.132, 0.88), // waist
        (1.200, -0.020, 0.198, 0.140, 0.86), // lower ribcage
        (1.300, -0.015, 0.222, 0.152, 0.84), // chest
        (1.395, -0.012, 0.242, 0.152, 0.82), // upper chest
        (1.475, -0.015, 0.250, 0.142, 0.80), // broad heroic shoulders
        (1.530, -0.015, 0.178, 0.118, 0.85), // trapezius slope
        (1.555, -0.010, 0.108, 0.100, 0.92), // base of high collar
        (1.615, -0.006, 0.098, 0.095, 0.94), // top of wind collar
        (1.612, -0.008, 0.072, 0.070, 0.95), // inner collar rim tuck
    ];
    let segs = 14;
    let mut rings = Vec::with_capacity(stations.len());

    for &(y, zc, rx, rz, sq) in &stations {
        // Basis for upward (+Y) progression: U = +Z (front), V = +X (left), U x V = +Y.
        let ring = make_ring(
            Vec3::new(0.0, y, zc),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            segs,
            sq,
            |theta, pos| {
                // theta = 0 -> front (+Z), PI/2 -> left (+X), PI -> back (-Z), 3PI/2 -> right (-X).
                let front = theta.cos();
                let side = theta.sin();

                // Bold early-2000s colour blocking:
                // - Dark high wind-collar & lower hem trim
                // - Bright primary upper chest/shoulders with angled V-chevron yoke
                // - Contrasting accent stripe separating primary and secondary panels
                // - Dark centre zipper placket down the front
                let chevron_y = 1.24 - 0.11 * side.abs() + 0.04 * front;
                let color = if y > 1.545 {
                    pal.jacket_secondary
                } else if front > 0.93 && y < 1.55 {
                    // Front zipper placket
                    [0.03, 0.035, 0.045]
                } else if y < 0.94 {
                    // Bottom hem contrast band
                    pal.jacket_secondary
                } else if (y - chevron_y).abs() < 0.042 {
                    // Bold accent chevron stripe
                    pal.jacket_accent
                } else if y > chevron_y {
                    // Upper chest & shoulders
                    if side.abs() > 0.82 && y > 1.38 {
                        pal.jacket_accent
                    } else {
                        pal.jacket_primary
                    }
                } else {
                    // Lower torso side/main blocks
                    if side.abs() > 0.68 {
                        pal.jacket_secondary
                    } else {
                        pal.jacket_primary
                    }
                };

                // Smooth vertical spine & hem spring skinning weights.
                let w = if y < 1.00 {
                    // Lower jacket skirt blends spine1/pelvis with directional hem spring bone.
                    let hem_amt = sstep(1.01, 0.895, y) * 0.72;
                    let core_amt = 1.0 - hem_amt;
                    let w_front = front.max(0.0);
                    let w_back = (-front).max(0.0);
                    let w_left = side.max(0.0);
                    let w_right = (-side).max(0.0);
                    SkinWeights::from_pairs(&[
                        (Bone::Pelvis, core_amt * 0.55),
                        (Bone::Spine1, core_amt * 0.45),
                        (Bone::HemFront, hem_amt * w_front),
                        (Bone::HemBack, hem_amt * w_back),
                        (Bone::HemLeft, hem_amt * w_left),
                        (Bone::HemRight, hem_amt * w_right),
                    ])
                } else if y < 1.16 {
                    let t = sstep(1.00, 1.16, y);
                    SkinWeights::from_pairs(&[(Bone::Pelvis, 1.0 - t), (Bone::Spine1, t)])
                } else if y < 1.30 {
                    let t = sstep(1.16, 1.30, y);
                    SkinWeights::from_pairs(&[(Bone::Spine1, 1.0 - t), (Bone::Spine2, t)])
                } else if y < 1.47 {
                    let t = sstep(1.30, 1.46, y);
                    let mut pairs = vec![(Bone::Spine2, 1.0 - t), (Bone::Spine3, t)];
                    // Outer shoulders pick up clavicle influence so arms blend cleanly.
                    if pos.x.abs() > 0.14 && y > 1.38 {
                        let clav = if pos.x > 0.0 {
                            Bone::ClavicleL
                        } else {
                            Bone::ClavicleR
                        };
                        let ct = sstep(0.14, 0.24, pos.x.abs()) * 0.35;
                        pairs.push((clav, ct));
                    }
                    SkinWeights::from_pairs(&pairs)
                } else if y < 1.56 {
                    let t = sstep(1.48, 1.56, y);
                    SkinWeights::from_pairs(&[(Bone::Spine3, 1.0 - t * 0.45), (Bone::Neck, t * 0.45)])
                } else {
                    SkinWeights::from_pairs(&[(Bone::Spine3, 0.45), (Bone::Neck, 0.55)])
                };

                (color, MatProps::FABRIC, w)
            },
        );
        rings.push(ring);
    }

    mb.add_loft(&rings, true, true);
}

/// Chunky front cargo pockets and chest pocket flaps on the jacket.
fn build_jacket_pockets(mb: &mut MeshBuilder, pal: &OutfitPalette) {
    let w_hip = SkinWeights::from_pairs(&[(Bone::Spine1, 0.65), (Bone::Pelvis, 0.35)]);
    let w_chest = SkinWeights::from_pairs(&[(Bone::Spine2, 0.50), (Bone::Spine3, 0.50)]);

    for sign in [1.0f32, -1.0f32] {
        // Angled lower hip cargo pocket + contrasting flap.
        let rot = Quat::from_rotation_y(sign * 0.28) * Quat::from_rotation_z(-sign * 0.08);
        mb.add_box(
            Vec3::new(sign * 0.115, 1.045, 0.118),
            rot,
            Vec3::new(0.052, 0.062, 0.018),
            pal.jacket_secondary,
            MatProps::FABRIC,
            w_hip,
        );
        mb.add_box(
            Vec3::new(sign * 0.115, 1.095, 0.128),
            rot,
            Vec3::new(0.055, 0.016, 0.014),
            pal.jacket_accent,
            MatProps::FABRIC,
            w_hip,
        );
    }
    // Single asymmetric chest utility pocket on left chest.
    mb.add_box(
        Vec3::new(0.092, 1.355, 0.138),
        Quat::from_rotation_y(0.22),
        Vec3::new(0.044, 0.048, 0.014),
        pal.jacket_secondary,
        MatProps::FABRIC,
        w_chest,
    );
}

/// Sculpted folded jacket hood resting behind the collar along `Hood0..Hood1`.
fn build_hood(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let p0 = skel.bind[Bone::Hood0.idx()].p.as_vec3();
    let p1 = skel.bind[Bone::Hood1.idx()].p.as_vec3();
    let p_end = p1 + Vec3::new(0.0, -0.05, -0.06);

    let pts = [
        (p0 + Vec3::new(0.0, 0.03, 0.04), 0.115f32, 0.045f32, 0.0f32),
        (p0, 0.132, 0.058, 0.35),
        (p0.lerp(p1, 0.5), 0.138, 0.062, 0.65),
        (p1, 0.122, 0.052, 0.90),
        (p_end, 0.072, 0.028, 1.0),
    ];
    let segs = 10;
    let mut rings = Vec::with_capacity(pts.len());
    for (i, &(center, rx, ry, t)) in pts.iter().enumerate() {
        let tangent = if i + 1 < pts.len() {
            (pts[i + 1].0 - center).normalize()
        } else {
            (center - pts[i - 1].0).normalize()
        };
        let u = Vec3::X;
        let v = tangent.cross(u).normalize();
        // Check right-handedness: u x v = tangent? Since v = tangent x u, u x v = u x (t x u) = t. Yes!
        let ring = make_ring(center, u, v, rx, ry, segs, 0.86, |theta, _| {
            let color = if theta.sin() < -0.25 {
                pal.jacket_secondary
            } else {
                pal.jacket_primary
            };
            let w = if t < 0.5 {
                let s = t * 2.0;
                SkinWeights::from_pairs(&[(Bone::Spine3, 1.0 - s * 0.7), (Bone::Hood0, s * 0.7)])
            } else {
                let s = (t - 0.5) * 2.0;
                SkinWeights::from_pairs(&[(Bone::Hood0, 1.0 - s), (Bone::Hood1, s)])
            };
            (color, MatProps::FABRIC, w)
        });
        rings.push(ring);
    }
    mb.add_loft(&rings, true, true);
}

/// Chunky collar wrap + long dynamic fluttering scarf along `Scarf0..Scarf3`.
fn build_scarf(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    // Wrap torus-like ring around neck collar.
    let segs = 12;
    let wrap_stations = [
        (1.535f32, 0.114f32, 0.106f32),
        (1.565, 0.120, 0.112),
        (1.595, 0.112, 0.104),
    ];
    let mut wrap_rings = Vec::with_capacity(wrap_stations.len());
    let w_wrap = SkinWeights::from_pairs(&[(Bone::Spine3, 0.55), (Bone::Neck, 0.45)]);
    for &(y, rx, rz) in &wrap_stations {
        wrap_rings.push(make_ring(
            Vec3::new(0.0, y, -0.008),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            segs,
            0.94,
            |theta, _| {
                let stripe = ((theta * 3.0).sin() > 0.55) || (y > 1.58);
                let c = if stripe {
                    pal.scarf_stripe
                } else {
                    pal.scarf_primary
                };
                (c, MatProps::FABRIC, w_wrap)
            },
        ));
    }
    mb.add_loft(&wrap_rings, true, true);

    // Trailing fluttering scarf tail along Scarf0..Scarf3 + tip extension.
    let b0 = skel.bind[Bone::Scarf0.idx()].p.as_vec3();
    let b1 = skel.bind[Bone::Scarf1.idx()].p.as_vec3();
    let b2 = skel.bind[Bone::Scarf2.idx()].p.as_vec3();
    let b3 = skel.bind[Bone::Scarf3.idx()].p.as_vec3();
    let tip = b3 + (b3 - b2).normalize() * 0.13;

    let spine = [
        (b0, 0.044f32, 0.015f32, 0.0f32),
        (b0.lerp(b1, 0.5), 0.048, 0.014, 0.5),
        (b1, 0.052, 0.013, 1.0),
        (b1.lerp(b2, 0.5), 0.056, 0.012, 1.5),
        (b2, 0.060, 0.011, 2.0),
        (b2.lerp(b3, 0.5), 0.062, 0.010, 2.5),
        (b3, 0.064, 0.010, 3.0),
        (tip, 0.054, 0.007, 3.4),
    ];
    let tail_segs = 8;
    let mut tail_rings = Vec::with_capacity(spine.len());
    let scarf_bones = [Bone::Scarf0, Bone::Scarf1, Bone::Scarf2, Bone::Scarf3];
    for (i, &(center, rw, rt, u)) in spine.iter().enumerate() {
        let t_dir = if i + 1 < spine.len() {
            (spine[i + 1].0 - center).normalize()
        } else {
            (center - spine[i - 1].0).normalize()
        };
        let u_axis = (Vec3::X - t_dir * Vec3::X.dot(t_dir)).normalize();
        let v_axis = t_dir.cross(u_axis).normalize();

        let seg_i = (u.floor() as usize).min(2);
        let frac = (u - seg_i as f32).clamp(0.0, 1.0);
        let w = SkinWeights::from_pairs(&[
            (scarf_bones[seg_i], 1.0 - frac),
            (scarf_bones[seg_i + 1], frac),
        ]);
        let is_stripe = i == 2 || i == 5 || i == 6;
        let col = if is_stripe {
            pal.scarf_stripe
        } else {
            pal.scarf_primary
        };

        tail_rings.push(make_ring(
            center,
            u_axis,
            v_axis,
            rw,
            rt,
            tail_segs,
            0.78,
            |_, _| (col, MatProps::FABRIC, w),
        ));
    }
    mb.add_loft(&tail_rings, true, true);
}

/// Compact low-profile freeride backpack + chest harness straps.
fn build_backpack(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let p = skel.bind[Bone::Pack.idx()].p.as_vec3();
    let w_pack = SkinWeights::single(Bone::Pack);

    // Sculpted 6-ring vertical loft for main pack shell (slightly tapered top & bottom).
    let stations: [(f32, f32, f32, f32); 6] = [
        (-0.20, -0.025, 0.115, 0.055),
        (-0.14, -0.045, 0.145, 0.082),
        (-0.02, -0.052, 0.152, 0.090),
        (0.09, -0.048, 0.142, 0.084),
        (0.16, -0.036, 0.122, 0.068),
        (0.20, -0.015, 0.088, 0.045),
    ];
    let segs = 10;
    let mut rings = Vec::with_capacity(stations.len());
    for &(dy, dz, rx, rz) in &stations {
        rings.push(make_ring(
            p + Vec3::new(0.0, dy, dz),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            segs,
            0.72,
            |theta, _| {
                let back = -theta.cos();
                let side = theta.sin();
                // Diagonal high-vis freeride stripe across back panel.
                let diag = (side * 0.14 - dy * 0.65).abs() < 0.032;
                let col = if back > 0.35 && (diag || dy > 0.12) {
                    pal.pack_accent
                } else {
                    pal.pack_primary
                };
                (col, MatProps::FABRIC, w_pack)
            },
        ));
    }
    mb.add_loft(&rings, true, true);

    // Shoulder harness straps over upper chest (weighted to Spine3 so they hug chest).
    let w_strap = SkinWeights::from_pairs(&[(Bone::Spine3, 0.70), (Bone::Pack, 0.30)]);
    for sign in [1.0f32, -1.0f32] {
        mb.add_box(
            Vec3::new(sign * 0.115, 1.40, 0.132),
            Quat::from_rotation_x(-0.14) * Quat::from_rotation_y(sign * 0.20),
            Vec3::new(0.022, 0.115, 0.012),
            pal.pack_primary,
            MatProps::FABRIC,
            w_strap,
        );
    }
    // Sternum buckle strap.
    mb.add_box(
        Vec3::new(0.0, 1.38, 0.152),
        Quat::IDENTITY,
        Vec3::new(0.105, 0.013, 0.010),
        pal.pack_accent,
        MatProps::PLASTIC,
        w_strap,
    );
}

/// Neck gaiter/balaclava, chunky freeride helmet with brim & ear pads,
/// oversized glossy mirrored goggles, and wrap-around elastic goggle strap.
fn build_head_helmet_goggles(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let head = skel.bind[Bone::Head.idx()].p.as_vec3();
    let w_head = SkinWeights::single(Bone::Head);
    let w_neck = SkinWeights::from_pairs(&[(Bone::Neck, 0.55), (Bone::Head, 0.45)]);

    // 1. Balaclava / lower face & neck gaiter (avoids modelling a bare face).
    let gaiter_col = [0.035, 0.04, 0.05];
    mb.add_ellipsoid(
        head + Vec3::new(0.0, 0.070, 0.012),
        Quat::IDENTITY,
        Vec3::new(0.095, 0.108, 0.105),
        8,
        12,
        |_| (gaiter_col, MatProps::FABRIC),
        w_head,
    );
    // Neck cylinder connecting collar to head.
    let neck_rings: Vec<Vec<RingPoint>> = [0.0f32, 0.045, 0.085]
        .iter()
        .map(|&dy| {
            make_ring(
                skel.bind[Bone::Neck.idx()].p.as_vec3() + Vec3::new(0.0, dy, 0.002),
                Vec3::Z,
                Vec3::X,
                0.066,
                0.064,
                10,
                0.95,
                |_, _| (gaiter_col, MatProps::FABRIC, w_neck),
            )
        })
        .collect();
    mb.add_loft(&neck_rings, true, true);

    // 2. Chunky freestyle/freeride helmet shell (covers crown, back, and sides/ears).
    // Sculpted vertically so it has a real helmet silhouette with brow peak & rear lip.
    let helmet_stations: [(f32, f32, f32, f32, f32); 9] = [
        (0.035, -0.025, 0.118, 0.118, 0.90), // ear-pad bottom edge
        (0.072, -0.018, 0.128, 0.130, 0.88), // temples / ear cups
        (0.112, -0.008, 0.134, 0.140, 0.86), // brow line (wider & longer)
        (0.148, -0.005, 0.132, 0.140, 0.86), // upper forehead
        (0.182, -0.010, 0.118, 0.126, 0.88), // upper dome
        (0.208, -0.014, 0.092, 0.100, 0.90), // crown taper
        (0.226, -0.016, 0.056, 0.062, 0.92), // crown top
        (0.234, -0.016, 0.022, 0.024, 0.95), // apex
        (0.236, -0.016, 0.006, 0.006, 0.95), // cap
    ];
    let h_segs = 16;
    let mut h_rings = Vec::with_capacity(helmet_stations.len());
    for &(dy, dz, rx, rz, sq) in &helmet_stations {
        let ring = make_ring(
            head + Vec3::new(0.0, dy, dz),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            h_segs,
            sq,
            |theta, mut pos| {
                let front = theta.cos();
                let side = theta.sin();
                // Cut-in slightly at the front face below brow so goggles sit proud.
                if dy < 0.118 && front > 0.30 {
                    let cut = ((front - 0.30) / 0.70).clamp(0.0, 1.0);
                    pos.z -= 0.028 * cut * (1.0 - sstep(0.09, 0.125, dy));
                }
                // Subtle visor peak over the goggles at the brow line.
                if (dy - 0.125).abs() < 0.032 && front > 0.55 {
                    pos.z += 0.016 * (front - 0.55) / 0.45;
                }
                // Bold racing stripe down the center of the helmet.
                let stripe = side.abs() < 0.24;
                let ear_pad = dy < 0.075 && side.abs() > 0.72 && front < 0.25;
                let col = if ear_pad {
                    [0.03, 0.032, 0.04]
                } else if stripe {
                    pal.helmet_stripe
                } else {
                    pal.helmet
                };
                let mat = if ear_pad {
                    MatProps::FABRIC
                } else {
                    MatProps::HELMET
                };
                // Return ring point adjusted with pos later via post-pass?
                // Actually let's compute without mutating pos inside closure by returning
                // color/mat cleanly and adjusting vertex pos below.
                let _ = pos;
                (col, mat, w_head)
            },
        );
        // Apply brow peak & face cut-in cleanly to ring positions.
        let mut ring = ring;
        for (k, pt) in ring.iter_mut().enumerate() {
            let theta = (k as f32 / h_segs as f32) * TAU;
            let front = theta.cos();
            if dy < 0.118 && front > 0.30 {
                let cut = ((front - 0.30) / 0.70).clamp(0.0, 1.0);
                pt.pos.z -= 0.026 * cut * (1.0 - sstep(0.09, 0.122, dy));
            }
            if (dy - 0.128).abs() < 0.028 && front > 0.50 {
                let brim = (1.0 - ((dy - 0.128).abs() / 0.028)) * ((front - 0.50) / 0.50);
                pt.pos.z += 0.018 * brim;
            }
        }
        h_rings.push(ring);
    }
    mb.add_loft(&h_rings, true, true);

    // 3. Oversized curved ski goggles (chunky frame + glossy reflective mirrored lens).
    let g_y = head.y + 0.088;
    let g_z = head.z + 0.022;
    let arc_segs = 11usize;
    let build_goggle_band = |mb: &mut MeshBuilder,
                             half_h: f32,
                             r_inner: f32,
                             r_outer: f32,
                             arc_half: f32,
                             col: [f32; 3],
                             mat: MatProps| {
        // Loft horizontally around the front face from -arc_half to +arc_half.
        // Cross section at each angle is a 4-point closed loop (top-out, bot-out, bot-in, top-in).
        let mut rings = Vec::with_capacity(arc_segs);
        for i in 0..arc_segs {
            let u = i as f32 / (arc_segs - 1) as f32;
            let a = -arc_half + u * 2.0 * arc_half;
            // Nose bridge notch at bottom center.
            let nose = (1.0 - (a / 0.28).abs()).clamp(0.0, 1.0);
            let h_bot = -half_h + nose * 0.015;
            let h_top = half_h * (1.0 - 0.12 * (a / arc_half).powi(2));

            let radial = Vec3::new(a.sin(), 0.0, a.cos());
            // Progression direction T is +a (from -X right to +X left).
            // Check CCW around T: +Y -> radial -> -Y -> -radial.
            // Wait: T = (cos a, 0, -sin a). radial x (+Y) = (-cos a, 0, sin a) = -T,
            // so (+Y) x radial = +T!
            // Therefore order (top-in, top-out, bot-out, bot-in) has (p1-p0) x T = radial x T = -Y?
            // Let's verify explicitly:
            // At a = 0: T = (+1, 0, 0), radial = (0, 0, +1), up = (0, +1, 0).
            // For loft, (next_vert - cur_vert) x T must point OUTWARD!
            // Top face outward = +Y: need (dP) x (+X) = +Y => dP = +Z (in -> out)!
            // Front face outward = +Z: need (dP) x (+X) = +Z => dP = -Y (top -> bot)!
            // Bottom face outward = -Y: need (dP) x (+X) = -Y => dP = -Z (out -> in)!
            // Back face outward = -Z: need (dP) x (+X) = -Z => dP = +Y (bot -> top)!
            // So exact CCW order is: [top-in, top-out, bot-out, bot-in]!
            let p_ti = Vec3::new(0.0, g_y + h_top, g_z) + radial * r_inner;
            let p_to = Vec3::new(0.0, g_y + h_top, g_z) + radial * r_outer;
            let p_bo = Vec3::new(0.0, g_y + h_bot, g_z) + radial * r_outer;
            let p_bi = Vec3::new(0.0, g_y + h_bot, g_z) + radial * r_inner;
            rings.push(vec![
                RingPoint {
                    pos: p_ti,
                    color: col,
                    mat,
                    weights: w_head,
                },
                RingPoint {
                    pos: p_to,
                    color: col,
                    mat,
                    weights: w_head,
                },
                RingPoint {
                    pos: p_bo,
                    color: col,
                    mat,
                    weights: w_head,
                },
                RingPoint {
                    pos: p_bi,
                    color: col,
                    mat,
                    weights: w_head,
                },
            ]);
        }
        mb.add_loft(&rings, true, true);
    };

    // Outer goggle housing frame.
    build_goggle_band(
        mb,
        0.044,
        0.095,
        0.132,
        0.88,
        pal.goggle_frame,
        MatProps::PLASTIC,
    );
    // Glossy mirrored spherical-style lens sitting slightly proud in front of the frame.
    build_goggle_band(
        mb,
        0.036,
        0.125,
        0.138,
        0.80,
        pal.goggle_lens,
        MatProps::LENS,
    );

    // 4. Elastic goggle strap wrapping around helmet sides and back.
    let strap_segs = 18;
    let strap_rings: Vec<Vec<RingPoint>> = [-0.017f32, 0.017]
        .iter()
        .map(|&dy| {
            make_ring(
                Vec3::new(0.0, g_y + dy, head.z - 0.012),
                Vec3::Z,
                Vec3::X,
                0.143,
                0.136,
                strap_segs,
                0.88,
                |theta, _| {
                    let stripe = (theta * 4.0).cos() > 0.3;
                    let col = if stripe {
                        pal.jacket_accent
                    } else {
                        [0.03, 0.03, 0.04]
                    };
                    (col, MatProps::FABRIC, w_head)
                },
            )
        })
        .collect();
    mb.add_loft(&strap_rings, false, false);
    // Rear goggle strap retainer clip on helmet back.
    mb.add_box(
        head + Vec3::new(0.0, 0.088, -0.155),
        Quat::IDENTITY,
        Vec3::new(0.016, 0.024, 0.010),
        pal.goggle_frame,
        MatProps::PLASTIC,
        w_head,
    );
}

/// Jacket sleeves (lofted from shoulder cap through dense elbow rings to cuff)
/// and chunky articulated ski gloves with thumb & gauntlet cuff.
fn build_arms_and_gloves(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    for (side_idx, sign) in [(0usize, 1.0f32), (1usize, -1.0f32)] {
        let (b_clav, b_upper, b_fore, b_hand) = if side_idx == 0 {
            (
                Bone::ClavicleL,
                Bone::UpperArmL,
                Bone::ForearmL,
                Bone::HandL,
            )
        } else {
            (
                Bone::ClavicleR,
                Bone::UpperArmR,
                Bone::ForearmR,
                Bone::HandR,
            )
        };

        let shldr = skel.bind[b_upper.idx()].p.as_vec3();
        let elbow = skel.bind[b_fore.idx()].p.as_vec3();
        let wrist = skel.bind[b_hand.idx()].p.as_vec3();
        let upper_dir = (elbow - shldr).normalize();
        let fore_dir = (wrist - elbow).normalize();

        // Stations from inside the shoulder joint down to jacket wrist cuff.
        // Dense spacing around the elbow (t = 0.42..0.58) keeps bends smooth!
        struct ArmStation {
            pos: Vec3,
            tangent: Vec3,
            r_fwd: f32,
            r_side: f32,
            w: SkinWeights,
            col: [f32; 3],
        }

        let arm_stations = [
            ArmStation {
                pos: shldr - upper_dir * 0.045 + Vec3::new(-sign * 0.03, 0.01, 0.0),
                tangent: upper_dir,
                r_fwd: 0.092,
                r_side: 0.088,
                w: SkinWeights::from_pairs(&[
                    (Bone::Spine3, 0.45),
                    (b_clav, 0.35),
                    (b_upper, 0.20),
                ]),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: shldr + upper_dir * 0.02,
                tangent: upper_dir,
                r_fwd: 0.084,
                r_side: 0.082,
                w: SkinWeights::from_pairs(&[
                    (b_upper, 0.65),
                    (b_clav, 0.25),
                    (Bone::Spine3, 0.10),
                ]),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: shldr.lerp(elbow, 0.36),
                tangent: upper_dir,
                r_fwd: 0.074,
                r_side: 0.072,
                w: SkinWeights::single(b_upper),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: shldr.lerp(elbow, 0.72),
                tangent: upper_dir,
                r_fwd: 0.068,
                r_side: 0.066,
                w: SkinWeights::from_pairs(&[(b_upper, 0.88), (b_fore, 0.12)]),
                col: pal.jacket_secondary,
            },
            // Dense elbow transition rings.
            ArmStation {
                pos: shldr.lerp(elbow, 0.90),
                tangent: (upper_dir + fore_dir).normalize(),
                r_fwd: 0.069,
                r_side: 0.065,
                w: SkinWeights::from_pairs(&[(b_upper, 0.68), (b_fore, 0.32)]),
                col: pal.jacket_secondary,
            },
            ArmStation {
                pos: elbow,
                tangent: (upper_dir + fore_dir).normalize(),
                r_fwd: 0.071,
                r_side: 0.064,
                w: SkinWeights::from_pairs(&[(b_upper, 0.50), (b_fore, 0.50)]),
                col: pal.jacket_accent,
            },
            ArmStation {
                pos: elbow.lerp(wrist, 0.12),
                tangent: (upper_dir + fore_dir).normalize(),
                r_fwd: 0.068,
                r_side: 0.063,
                w: SkinWeights::from_pairs(&[(b_upper, 0.30), (b_fore, 0.70)]),
                col: pal.jacket_secondary,
            },
            ArmStation {
                pos: elbow.lerp(wrist, 0.48),
                tangent: fore_dir,
                r_fwd: 0.062,
                r_side: 0.059,
                w: SkinWeights::single(b_fore),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: elbow.lerp(wrist, 0.82),
                tangent: fore_dir,
                r_fwd: 0.060,
                r_side: 0.057,
                w: SkinWeights::from_pairs(&[(b_fore, 0.85), (b_hand, 0.15)]),
                col: pal.jacket_accent,
            },
            ArmStation {
                pos: wrist - fore_dir * 0.015,
                tangent: fore_dir,
                r_fwd: 0.056,
                r_side: 0.054,
                w: SkinWeights::from_pairs(&[(b_fore, 0.60), (b_hand, 0.40)]),
                col: pal.jacket_secondary,
            },
        ];

        let segs = 10;
        let mut rings = Vec::with_capacity(arm_stations.len());
        for st in &arm_stations {
            let t = st.tangent;
            let u = (Vec3::Z - t * Vec3::Z.dot(t)).normalize();
            let v = t.cross(u).normalize(); // u x v = t
            rings.push(make_ring(
                st.pos,
                u,
                v,
                st.r_fwd,
                st.r_side,
                segs,
                0.88,
                |_, _| (st.col, MatProps::FABRIC, st.w),
            ));
        }
        mb.add_loft(&rings, true, true);

        // Chunky ski glove (gauntlet overlapping cuff + padded mitt/glove body + thumb).
        let hand_q = super::skeleton::dquat_to_quat(skel.bind[b_hand.idx()].q);
        let hand_down = hand_q * Vec3::NEG_Y;
        let hand_fwd = hand_q * Vec3::Z;
        let hand_side = hand_down.cross(hand_fwd).normalize(); // u = fwd, v = hand_side -> u x v = hand_down!

        let glove_stations: [(f32, f32, f32, [f32; 3], SkinWeights); 6] = [
            (
                -0.040,
                0.064,
                0.062,
                pal.jacket_secondary,
                SkinWeights::from_pairs(&[(b_fore, 0.45), (b_hand, 0.55)]),
            ),
            (
                0.005,
                0.060,
                0.058,
                pal.glove,
                SkinWeights::from_pairs(&[(b_fore, 0.15), (b_hand, 0.85)]),
            ),
            (
                0.055,
                0.054,
                0.044,
                pal.glove,
                SkinWeights::single(b_hand),
            ),
            (
                0.105,
                0.052,
                0.036,
                pal.glove,
                SkinWeights::single(b_hand),
            ),
            (
                0.145,
                0.044,
                0.028,
                pal.jacket_accent,
                SkinWeights::single(b_hand),
            ),
            (
                0.168,
                0.028,
                0.018,
                pal.glove,
                SkinWeights::single(b_hand),
            ),
        ];
        let mut g_rings = Vec::with_capacity(glove_stations.len());
        for &(dist, rf, rs, col, w) in &glove_stations {
            g_rings.push(make_ring(
                wrist + hand_down * dist,
                hand_fwd,
                hand_side,
                rf,
                rs,
                10,
                0.80,
                |_, _| (col, MatProps::GLOVE, w),
            ));
        }
        mb.add_loft(&g_rings, true, true);

        // Chunky glove thumb gripping inward/forward toward the pole.
        let thumb_p = wrist + hand_down * 0.075 + hand_fwd * 0.035 + Vec3::new(-sign * 0.032, 0.0, 0.0);
        mb.add_ellipsoid(
            thumb_p,
            hand_q * Quat::from_rotation_x(0.45),
            Vec3::new(0.022, 0.042, 0.022),
            5,
            8,
            |_| (pal.glove, MatProps::GLOVE),
            SkinWeights::single(b_hand),
        );
    }
}

/// Hip saddle + articulated freeride ski pants with sculpted knee shape,
/// contrasting outer racing stripe, and flared gaiter cuffs over the ski boots.
fn build_pelvis_and_pants(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    // Pelvis saddle bridging both thighs under the jacket hem.
    let pelvis_p = skel.bind[Bone::Pelvis.idx()].p.as_vec3();
    let p_stations: [(f32, f32, f32); 4] = [
        (-0.11, 0.195, 0.130),
        (-0.04, 0.205, 0.138),
        (0.03, 0.198, 0.134),
        (0.09, 0.184, 0.126),
    ];
    let mut p_rings = Vec::with_capacity(p_stations.len());
    for &(dy, rx, rz) in &p_stations {
        p_rings.push(make_ring(
            pelvis_p + Vec3::new(0.0, dy, 0.0),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            12,
            0.86,
            |theta, _| {
                let side = theta.sin();
                let w = if dy < -0.02 {
                    let thigh = if side >= 0.0 {
                        Bone::ThighL
                    } else {
                        Bone::ThighR
                    };
                    let tw = side.abs() * 0.35;
                    SkinWeights::from_pairs(&[(Bone::Pelvis, 1.0 - tw), (thigh, tw)])
                } else {
                    SkinWeights::from_pairs(&[(Bone::Pelvis, 0.85), (Bone::Spine1, 0.15)])
                };
                (pal.pants_primary, MatProps::PANT_FABRIC, w)
            },
        ));
    }
    mb.add_loft(&p_rings, true, true);

    // Each leg: loft from upper hip socket down through sculpted knee to boot cuff.
    for (side_idx, sign) in [(0usize, 1.0f32), (1usize, -1.0f32)] {
        let (b_thigh, b_shank, b_boot) = if side_idx == 0 {
            (Bone::ThighL, Bone::ShankL, Bone::BootL)
        } else {
            (Bone::ThighR, Bone::ShankR, Bone::BootR)
        };
        let hip = skel.bind[b_thigh.idx()].p.as_vec3();
        let knee = skel.bind[b_shank.idx()].p.as_vec3();
        let boot = skel.bind[b_boot.idx()].p.as_vec3();

        let thigh_dir = (knee - hip).normalize();
        let shank_dir = (boot - knee).normalize();

        // (pos, tangent, r_fwd, r_side, fwd_shift, weights, knee_pad)
        let leg_stations: [(Vec3, Vec3, f32, f32, f32, SkinWeights, bool); 11] = [
            (
                hip + Vec3::new(-sign * 0.01, 0.04, 0.0),
                thigh_dir,
                0.118,
                0.112,
                0.0,
                SkinWeights::from_pairs(&[(Bone::Pelvis, 0.55), (b_thigh, 0.45)]),
                false,
            ),
            (
                hip.lerp(knee, 0.18),
                thigh_dir,
                0.112,
                0.106,
                0.002,
                SkinWeights::from_pairs(&[(Bone::Pelvis, 0.22), (b_thigh, 0.78)]),
                false,
            ),
            (
                hip.lerp(knee, 0.48),
                thigh_dir,
                0.102,
                0.098,
                0.004,
                SkinWeights::single(b_thigh),
                false,
            ),
            (
                hip.lerp(knee, 0.76),
                thigh_dir,
                0.094,
                0.090,
                0.008,
                SkinWeights::from_pairs(&[(b_thigh, 0.90), (b_shank, 0.10)]),
                false,
            ),
            // Sculpted articulated knee zone (dense rings + forward knee contour).
            (
                hip.lerp(knee, 0.90),
                (thigh_dir + shank_dir).normalize(),
                0.096,
                0.088,
                0.014,
                SkinWeights::from_pairs(&[(b_thigh, 0.70), (b_shank, 0.30)]),
                true,
            ),
            (
                knee,
                (thigh_dir + shank_dir).normalize(),
                0.100,
                0.088,
                0.020,
                SkinWeights::from_pairs(&[(b_thigh, 0.50), (b_shank, 0.50)]),
                true,
            ),
            (
                knee.lerp(boot, 0.12),
                (thigh_dir + shank_dir).normalize(),
                0.095,
                0.087,
                0.014,
                SkinWeights::from_pairs(&[(b_thigh, 0.28), (b_shank, 0.72)]),
                true,
            ),
            (
                knee.lerp(boot, 0.38),
                shank_dir,
                0.088,
                0.085,
                0.005,
                SkinWeights::single(b_shank),
                false,
            ),
            (
                knee.lerp(boot, 0.64),
                shank_dir,
                0.090,
                0.088,
                0.004,
                SkinWeights::from_pairs(&[(b_shank, 0.88), (b_boot, 0.12)]),
                false,
            ),
            // Flared ski-pant cuff draping over the top of the ski boot.
            (
                boot + Vec3::new(0.0, 0.125, 0.006),
                shank_dir,
                0.096,
                0.092,
                0.008,
                SkinWeights::from_pairs(&[(b_shank, 0.65), (b_boot, 0.35)]),
                false,
            ),
            (
                boot + Vec3::new(0.0, 0.085, 0.010),
                shank_dir,
                0.098,
                0.094,
                0.010,
                SkinWeights::from_pairs(&[(b_shank, 0.55), (b_boot, 0.45)]),
                false,
            ),
        ];

        let segs = 12;
        let mut rings = Vec::with_capacity(leg_stations.len());
        for &(pos, t, rf, rs, fwd_shift, w, is_knee) in &leg_stations {
            let u = (Vec3::Z - t * Vec3::Z.dot(t)).normalize();
            let v = t.cross(u).normalize(); // u x v = t (downward)
            rings.push(make_ring(
                pos + u * fwd_shift,
                u,
                v,
                rf,
                rs,
                segs,
                0.86,
                |theta, _| {
                    let front = theta.cos();
                    let lateral = theta.sin(); // +v is -X on both legs? Let's check: t ~ -Y, u ~ +Z, t x u = -Y x Z = -X.
                    // So outer side is +X for left leg (sign = +1 -> lateral < 0) and -X for right leg (sign = -1 -> lateral > 0).
                    let outer = -sign * lateral;
                    let is_stripe = outer > 0.78;
                    let is_pad = is_knee && front > 0.40;
                    let (col, mat) = if is_stripe {
                        (pal.pants_stripe, MatProps::PANT_FABRIC)
                    } else if is_pad {
                        (
                            [
                                pal.pants_primary[0] * 0.65,
                                pal.pants_primary[1] * 0.65,
                                pal.pants_primary[2] * 0.65,
                            ],
                            MatProps::KNEE_PAD,
                        )
                    } else {
                        (pal.pants_primary, MatProps::PANT_FABRIC)
                    };
                    (col, mat, w)
                },
            ));
        }
        mb.add_loft(&rings, true, true);
    }
}

/// Chunky alpine ski boots with rigid lower shell, toe/heel binding lugs,
/// forward-canted tall cuff, power strap, and 4 sculpted metallic buckles.
fn build_boots(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    for (side_idx, sign) in [(0usize, 1.0f32), (1usize, -1.0f32)] {
        let (b_shank, b_boot) = if side_idx == 0 {
            (Bone::ShankL, Bone::BootL)
        } else {
            (Bone::ShankR, Bone::BootR)
        };
        let ankle = skel.bind[b_boot.idx()].p.as_vec3();
        let w_boot = SkinWeights::single(b_boot);

        // 1. Upper forward-canted boot cuff (from ankle up inside the pant gaiter).
        let cuff_stations: [(f32, f32, f32, f32, [f32; 3], SkinWeights); 5] = [
            (-0.04, 0.005, 0.068, 0.056, pal.boot_primary, w_boot),
            (0.02, 0.012, 0.072, 0.060, pal.boot_primary, w_boot),
            (
                0.08,
                0.022,
                0.074,
                0.062,
                pal.boot_primary,
                SkinWeights::from_pairs(&[(b_boot, 0.85), (b_shank, 0.15)]),
            ),
            (
                0.135,
                0.032,
                0.076,
                0.064,
                pal.boot_accent, // high-vis power strap
                SkinWeights::from_pairs(&[(b_boot, 0.65), (b_shank, 0.35)]),
            ),
            (
                0.165,
                0.038,
                0.070,
                0.058,
                [0.04, 0.04, 0.05], // dark inner liner top
                SkinWeights::from_pairs(&[(b_boot, 0.55), (b_shank, 0.45)]),
            ),
        ];
        let mut cuff_rings = Vec::with_capacity(cuff_stations.len());
        for &(dy, dz, rz, rx, col, w) in &cuff_stations {
            cuff_rings.push(make_ring(
                ankle + Vec3::new(0.0, dy, dz),
                Vec3::Z,
                Vec3::X,
                rz,
                rx,
                10,
                0.78,
                |_, _| (col, MatProps::BOOT, w),
            ));
        }
        mb.add_loft(&cuff_rings, true, true);

        // 2. Lower rigid clog lofted from heel (-0.13) to toe (+0.195), y base at y = 0.032.
        let clog_stations: [(f32, f32, f32, f32, [f32; 3]); 6] = [
            (-0.130, -0.072, 0.046, 0.036, [0.05, 0.05, 0.06]), // heel lug
            (-0.085, -0.054, 0.056, 0.056, pal.boot_primary),   // heel counter
            (-0.010, -0.048, 0.060, 0.062, pal.boot_primary),   // instep
            (0.085, -0.056, 0.058, 0.052, pal.boot_primary),    // forefoot
            (0.165, -0.068, 0.052, 0.038, pal.boot_accent),     // toe bumper
            (0.195, -0.078, 0.042, 0.026, [0.05, 0.05, 0.06]),  // toe lug
        ];
        let mut clog_rings = Vec::with_capacity(clog_stations.len());
        for &(dz, dy, rx, ry, col) in &clog_stations {
            // Progression along +Z: U = +X, V = +Y -> U x V = +Z!
            clog_rings.push(make_ring(
                ankle + Vec3::new(0.0, dy, dz),
                Vec3::X,
                Vec3::Y,
                rx,
                ry,
                10,
                0.68,
                |_, _| (col, MatProps::BOOT, w_boot),
            ));
        }
        mb.add_loft(&clog_rings, true, true);

        // 3. Four prominent metallic ski-boot buckles (2 on cuff, 2 on lower forefoot).
        let buckle_col = [0.76, 0.78, 0.82];
        let buckles = [
            (Vec3::new(sign * 0.045, 0.095, 0.068), Quat::from_rotation_y(sign * 0.45)),
            (Vec3::new(sign * 0.045, 0.045, 0.062), Quat::from_rotation_y(sign * 0.45)),
            (Vec3::new(sign * 0.042, -0.022, 0.088), Quat::from_rotation_x(0.35)),
            (Vec3::new(sign * 0.040, -0.042, 0.135), Quat::from_rotation_x(0.28)),
        ];
        for (off, rot) in buckles {
            mb.add_box(
                ankle + off,
                rot,
                Vec3::new(0.024, 0.010, 0.011),
                buckle_col,
                MatProps::METAL,
                w_boot,
            );
        }
    }
}

/// Step-in alpine ski bindings mounted rigidly to the center ski bone (`SkiL3`/`SkiR3`)
/// so they stay with the ski if a binding releases.
fn build_bindings(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let dark = [0.045, 0.05, 0.06];
    let steel = [0.72, 0.75, 0.80];

    for side_idx in 0..2 {
        let b_mid = Bone::ski_bone(side_idx, 3);
        let base = skel.bind[b_mid.idx()].p.as_vec3();
        let w = SkinWeights::single(b_mid);

        // AFD riser track under the boot.
        mb.add_box(
            base + Vec3::new(0.0, 0.026, -0.015),
            Quat::IDENTITY,
            Vec3::new(0.036, 0.011, 0.185),
            dark,
            MatProps::PLASTIC,
            w,
        );
        // Toe piece body + angled toe wings.
        mb.add_box(
            base + Vec3::new(0.0, 0.044, 0.195),
            Quat::IDENTITY,
            Vec3::new(0.038, 0.022, 0.046),
            dark,
            MatProps::PLASTIC,
            w,
        );
        mb.add_box(
            base + Vec3::new(0.0, 0.056, 0.198),
            Quat::IDENTITY,
            Vec3::new(0.028, 0.008, 0.032),
            pal.ski_accent,
            MatProps::PLASTIC,
            w,
        );
        for wing_sign in [-1.0f32, 1.0f32] {
            mb.add_box(
                base + Vec3::new(wing_sign * 0.042, 0.046, 0.168),
                Quat::from_rotation_y(wing_sign * 0.42),
                Vec3::new(0.012, 0.015, 0.024),
                steel,
                MatProps::METAL,
                w,
            );
        }

        // Tall step-in heel tower + release lever + folded ski brake arms.
        mb.add_box(
            base + Vec3::new(0.0, 0.056, -0.205),
            Quat::from_rotation_x(-0.18),
            Vec3::new(0.036, 0.036, 0.054),
            dark,
            MatProps::PLASTIC,
            w,
        );
        mb.add_box(
            base + Vec3::new(0.0, 0.072, -0.245),
            Quat::from_rotation_x(0.32),
            Vec3::new(0.024, 0.012, 0.042),
            pal.boot_accent,
            MatProps::PLASTIC,
            w,
        );
        for brake_sign in [-1.0f32, 1.0f32] {
            mb.add_box(
                base + Vec3::new(brake_sign * 0.052, 0.036, -0.155),
                Quat::from_rotation_x(0.22),
                Vec3::new(0.006, 0.008, 0.052),
                steel,
                MatProps::METAL,
                w,
            );
        }
    }
}

/// Computes smooth 2-bone ski skinning weights for longitudinal coordinate `s`.
fn ski_weights_for_s(side_idx: usize, s: f32, half_len: f32) -> SkinWeights {
    let u = (s / half_len.max(0.1)).clamp(-1.0, 1.0) as f64;
    // Find enclosing ski bones in SKI_BONE_U.
    if u <= SKI_BONE_U[0] {
        return SkinWeights::single(Bone::ski_bone(side_idx, 0));
    }
    for i in 0..(SKI_BONES - 1) {
        if u <= SKI_BONE_U[i + 1] {
            let t = ((u - SKI_BONE_U[i]) / (SKI_BONE_U[i + 1] - SKI_BONE_U[i])) as f32;
            let st = t * t * (3.0 - 2.0 * t);
            return SkinWeights::from_pairs(&[
                (Bone::ski_bone(side_idx, i), 1.0 - st),
                (Bone::ski_bone(side_idx, i + 1), st),
            ]);
        }
    }
    SkinWeights::single(Bone::ski_bone(side_idx, SKI_BONES - 1))
}

/// Generates both skis directly from `ski_profile` (`s`, `half_width`, `thickness`),
/// with bold original geometric top-sheet graphics, sidewalls, metallic steel edges,
/// and graphite base with a contrasting center stripe.
fn build_skis(
    mb: &mut MeshBuilder,
    skel: &Skeleton,
    pal: &OutfitPalette,
    ski_profile: &[SkiProfileSample],
) {
    let profile_owned;
    let samples = if ski_profile.len() >= 2 {
        ski_profile
    } else {
        profile_owned = default_ski_profile();
        &profile_owned
    };

    let half_len = samples
        .iter()
        .map(|p| p.s.abs())
        .fold(0.88f32, f32::max);

    let steel = [0.82, 0.85, 0.90];
    let base_dark = [0.025, 0.028, 0.035];

    for side_idx in 0..2 {
        let x0 = skel.bind[Bone::ski_bone(side_idx, 3).idx()].p.x as f32;
        let side_mirror = if side_idx == 0 { 1.0f32 } else { -1.0f32 };

        let mut rings = Vec::with_capacity(samples.len());
        for samp in samples {
            let hw = samp.half_width.max(0.008);
            let th = samp.thickness.max(0.004);
            let s = samp.s;
            let u = s / half_len; // -1 tail .. +1 tip
            let w = ski_weights_for_s(side_idx, s, half_len);

            // Bold original geometric top-sheet graphic: diagonal slashes & tip/tail blocks.
            let top_col_at = |x_frac: f32| -> [f32; 3] {
                let diag = u * 1.4 + side_mirror * x_frac * 0.42;
                if u > 0.62 || u < -0.68 {
                    pal.ski_accent
                } else if (diag - 0.35).abs() < 0.16 || (diag + 0.45).abs() < 0.14 {
                    pal.ski_accent
                } else if diag > 0.05 && diag < 0.70 {
                    pal.ski_primary
                } else {
                    pal.ski_secondary
                }
            };
            let base_center_col = if u.abs() < 0.55 {
                pal.ski_primary
            } else {
                base_dark
            };

            // 10-point cross-section around the ski, CCW around +Z (tail -> tip):
            // Looking down +Z from tail: +X is left, +Y is up.
            // Check: U = +X, V = +Y -> U x V = +Z.
            // Starting at top-left (+X, +Y), going CCW (around +Z):
            // (+X, +Y) -> (-X, +Y) -> (-X, 0) -> (+X, 0)!!
            // Wait: let's verify (p_next - p_cur) x (+Z) = OUTWARD:
            // Top surface (+Y): dP = -X -> (-X) x (+Z) = +Y (OUTWARD!)
            // Right sidewall (-X): dP = -Y -> (-Y) x (+Z) = -X (OUTWARD!)
            // Base surface (-Y): dP = +X -> (+X) x (+Z) = -Y (OUTWARD!)
            // Left sidewall (+X): dP = +Y -> (+Y) x (+Z) = +X (OUTWARD!)
            // EXACT!
            let pts_spec: [(f32, f32, [f32; 3], MatProps); 10] = [
                // Top-sheet (left bevel -> left-mid -> right-mid -> right bevel)
                (hw * 0.86, th, top_col_at(0.85), MatProps::SKI_TOP),
                (hw * 0.25, th * 1.06, top_col_at(0.25), MatProps::SKI_TOP),
                (-hw * 0.25, th * 1.06, top_col_at(-0.25), MatProps::SKI_TOP),
                (-hw * 0.86, th, top_col_at(-0.85), MatProps::SKI_TOP),
                // Right sidewall & steel edge
                (-hw, th * 0.28, pal.ski_accent, MatProps::PLASTIC),
                (-hw, 0.0, steel, MatProps::METAL),
                // Base (right -> center stripe -> left)
                (-hw * 0.35, 0.0, base_center_col, MatProps::SKI_BASE),
                (hw * 0.35, 0.0, base_center_col, MatProps::SKI_BASE),
                // Left steel edge & sidewall
                (hw, 0.0, steel, MatProps::METAL),
                (hw, th * 0.28, pal.ski_accent, MatProps::PLASTIC),
            ];

            let ring = pts_spec
                .iter()
                .map(|&(dx, dy, col, mat)| RingPoint {
                    pos: Vec3::new(x0 + dx, dy, s),
                    color: col,
                    mat,
                    weights: w,
                })
                .collect();
            rings.push(ring);
        }
        mb.add_loft(&rings, true, true);
    }
}

/// Ski poles with ergonomic grips, strap loops, tapered metallic shafts,
/// freeride powder baskets, and carbide tips.
fn build_poles(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let grip_col = [0.04, 0.042, 0.05];
    let basket_col = [0.05, 0.055, 0.065];
    let tip_col = [0.75, 0.78, 0.82];
    let len = skel.pole_len as f32;

    for side_idx in 0..2 {
        let b_pole = if side_idx == 0 {
            Bone::PoleL
        } else {
            Bone::PoleR
        };
        let origin = skel.bind[b_pole.idx()].p.as_vec3();
        let w = SkinWeights::single(b_pole);

        // Main grip + shaft + tip lofted downward along -Y.
        // Progression T = -Y: U = +Z, V = -X -> U x V = (+Z) x (-X) = -Y!
        let stations: [(f32, f32, [f32; 3], MatProps); 10] = [
            (0.055, 0.017, pal.jacket_accent, MatProps::PLASTIC), // grip pommel cap
            (0.035, 0.019, grip_col, MatProps::PLASTIC),          // grip upper
            (-0.045, 0.016, grip_col, MatProps::PLASTIC),         // grip waist
            (-0.095, 0.017, pal.jacket_accent, MatProps::PLASTIC), // grip guard
            (-0.105, 0.009, pal.pole_shaft, MatProps::METAL),     // shaft top
            (-len * 0.45, 0.0085, pal.pole_shaft, MatProps::METAL),
            (-len * 0.88, 0.0072, pal.pole_shaft, MatProps::METAL),
            (-len + 0.085, 0.009, basket_col, MatProps::PLASTIC), // basket collar
            (-len + 0.045, 0.007, tip_col, MatProps::METAL),      // ferrule
            (-len, 0.0025, tip_col, MatProps::METAL),             // carbide tip
        ];
        let segs = 8;
        let mut rings = Vec::with_capacity(stations.len());
        for &(dy, r, col, mat) in &stations {
            rings.push(make_ring(
                origin + Vec3::new(0.0, dy, 0.0),
                Vec3::Z,
                Vec3::NEG_X,
                r,
                r,
                segs,
                1.0,
                |_, _| (col, mat, w),
            ));
        }
        mb.add_loft(&rings, true, true);

        // Wide circular freeride powder basket near the tip (radius 48 mm).
        let by = -len + 0.085;
        let basket_stations: [(f32, f32, [f32; 3]); 4] = [
            (by + 0.012, 0.014, pal.jacket_accent),
            (by + 0.004, 0.048, basket_col),
            (by - 0.005, 0.048, basket_col),
            (by - 0.012, 0.014, basket_col),
        ];
        let mut b_rings = Vec::with_capacity(basket_stations.len());
        for &(dy, r, col) in &basket_stations {
            b_rings.push(make_ring(
                origin + Vec3::new(0.0, dy, 0.0),
                Vec3::Z,
                Vec3::NEG_X,
                r,
                r,
                10,
                1.0,
                |_, _| (col, MatProps::PLASTIC, w),
            ));
        }
        mb.add_loft(&b_rings, true, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::skeleton::BONE_COUNT;

    #[test]
    fn mesh_triangle_count_weights_and_outward_normals() {
        let skel = Skeleton::default();
        let mesh = build_character_mesh(&skel, &OutfitPalette::default(), &default_ski_profile());

        let tri_count = mesh.indices.len() / 3;
        assert!(
            (4_000..=7_000).contains(&tri_count),
            "expected 4,000..=7,000 triangles, got {tri_count}"
        );
        assert_eq!(mesh.indices.len() % 3, 0);

        for (i, v) in mesh.vertices.iter().enumerate() {
            for c in v.position.iter().chain(&v.normal).chain(&v.color).chain(&v.material) {
                assert!(c.is_finite(), "vertex {i} has non-finite attribute");
            }
            let n_len = Vec3::from_array(v.normal).length();
            assert!((n_len - 1.0).abs() < 1e-3, "vertex {i} normal len = {n_len}");

            let w_sum: f32 = v.weights.iter().sum();
            assert!((w_sum - 1.0).abs() < 1e-4, "vertex {i} weight sum = {w_sum}");
            for k in 0..4 {
                assert!(v.weights[k] >= 0.0);
                assert!(
                    (v.joints[k] as usize) < BONE_COUNT,
                    "vertex {i} invalid joint {}",
                    v.joints[k]
                );
            }
        }

        // Check winding: every non-degenerate triangle's geometric normal agrees
        // with its vertex normals (outward orientation) and total signed volume > 0.
        let mut outward_ok = 0usize;
        let mut total_tris = 0usize;
        let mut signed_vol = 0.0f64;
        for tri in mesh.indices.chunks_exact(3) {
            let a = Vec3::from_array(mesh.vertices[tri[0] as usize].position);
            let b = Vec3::from_array(mesh.vertices[tri[1] as usize].position);
            let c = Vec3::from_array(mesh.vertices[tri[2] as usize].position);
            let gn = (b - a).cross(c - a);
            if gn.length_squared() < 1e-12 {
                continue;
            }
            total_tris += 1;
            let avg_n = Vec3::from_array(mesh.vertices[tri[0] as usize].normal)
                + Vec3::from_array(mesh.vertices[tri[1] as usize].normal)
                + Vec3::from_array(mesh.vertices[tri[2] as usize].normal);
            if gn.dot(avg_n) > 0.0 {
                outward_ok += 1;
            }
            signed_vol += f64::from(a.dot(b.cross(c))) / 6.0;
        }
        assert!(
            signed_vol > 0.05,
            "expected positive enclosed volume, got {signed_vol}"
        );
        assert_eq!(
            outward_ok, total_tris,
            "inverted winding on {} of {total_tris} triangles",
            total_tris - outward_ok
        );
    }
}
