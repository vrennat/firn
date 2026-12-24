//! Procedural skier, gear, and ski mesh generator.
//!
//! Produces a `SkinMesh` (4,000..7,000 triangles) with smooth normals, outward
//! CCW winding, up to 4 normalized bone weights per vertex across joints, and
//! crisp early-2000s colour blocking. Skis are generated from a profile slice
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
    let raw: [(f32, f32, f32); 15] = [
        (-0.880, 0.018, 0.005),
        (-0.840, 0.048, 0.007),
        (-0.760, 0.059, 0.009),
        (-0.620, 0.056, 0.011),
        (-0.440, 0.052, 0.013),
        (-0.240, 0.049, 0.015),
        (-0.080, 0.049, 0.016),
        (0.080, 0.049, 0.016),
        (0.260, 0.051, 0.015),
        (0.460, 0.056, 0.013),
        (0.640, 0.063, 0.010),
        (0.760, 0.066, 0.008),
        (0.835, 0.056, 0.0065),
        (0.870, 0.032, 0.0055),
        (0.885, 0.012, 0.0045),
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
            goggle_frame: [0.04, 0.045, 0.06],
            goggle_lens: [0.96, 0.42, 0.02],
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
        gloss: 0.16,
        metal: 0.0,
        snow_cling: 0.90,
    };
    const PANT_FABRIC: Self = Self {
        gloss: 0.20,
        metal: 0.0,
        snow_cling: 0.95,
    };
    const KNEE_PAD: Self = Self {
        gloss: 0.28,
        metal: 0.0,
        snow_cling: 0.80,
    };
    const GLOVE: Self = Self {
        gloss: 0.26,
        metal: 0.0,
        snow_cling: 0.85,
    };
    const HELMET: Self = Self {
        gloss: 0.70,
        metal: 0.06,
        snow_cling: 0.35,
    };
    const LENS: Self = Self {
        gloss: 0.98,
        metal: 0.72,
        snow_cling: 0.0,
    };
    const PLASTIC: Self = Self {
        gloss: 0.48,
        metal: 0.04,
        snow_cling: 0.40,
    };
    const BOOT: Self = Self {
        gloss: 0.58,
        metal: 0.05,
        snow_cling: 0.65,
    };
    const METAL: Self = Self {
        gloss: 0.88,
        metal: 0.94,
        snow_cling: 0.10,
    };
    const SKI_TOP: Self = Self {
        gloss: 0.78,
        metal: 0.08,
        snow_cling: 0.50,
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

#[derive(Clone, Copy)]
struct RingPoint {
    pos: Vec3,
    color: [f32; 3],
    mat: MatProps,
    weights: SkinWeights,
}

struct MeshBuilder {
    vertices: Vec<SkinVertex>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            vertices: Vec::with_capacity(4200),
            indices: Vec::with_capacity(20000),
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

    /// Computes smooth area-weighted normals, welding coincident seam vertices
    /// so crisp colour-block breaks keep completely smooth shading across seams.
    fn compute_part_normals(&mut self, vert_start: usize, idx_start: usize) {
        let count = self.vertices.len() - vert_start;
        let mut accum = vec![Vec3::ZERO; count];
        let tris = &self.indices[idx_start..];
        for tri in tris.as_chunks::<3>().0 {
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
        // Weld normals for coincident positions (colour-block seam splits) so shading stays smooth!
        let mut welded = accum.clone();
        for i in 0..count {
            let pi = Vec3::from_array(self.vertices[vert_start + i].position);
            for j in (i + 1)..count {
                let pj = Vec3::from_array(self.vertices[vert_start + j].position);
                if pi.distance_squared(pj) < 1e-8 {
                    let sum = welded[i] + accum[j];
                    welded[i] = sum;
                    welded[j] += accum[i];
                }
            }
        }
        for (i, n) in welded.into_iter().enumerate() {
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
    /// When `split_color_seams` is true, each quad band uses its own ring copy
    /// whenever vertex colours differ across a ring boundary, giving razor-sharp
    /// early-2000s colour blocking while preserving smooth welded normals!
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
                self.push_tri(c_id, ring_ids[last_r][k], ring_ids[last_r][k1]);
            }
        }

        self.compute_part_normals(vert_start, idx_start);
    }

    /// Lofts rings with crisp per-quad colour blocking (no muddy colour bleeding
    /// across adjacent colour blocks), while welding normals across identical
    /// positions so geometry remains smoothly shaded!
    fn add_crisp_loft(&mut self, rings: &[Vec<RingPoint>], cap_start: bool, cap_end: bool) {
        if rings.len() < 2 || rings[0].len() < 3 {
            return;
        }
        let segs = rings[0].len();
        let vert_start = self.vertices.len();
        let idx_start = self.indices.len();

        // Share vertices across adjacent quads with identical colour/material so
        // colour blocks stay razor-sharp while cutting vertex duplication.
        let mut cache: Vec<Vec<([f32; 3], [f32; 4], u32)>> = vec![Vec::new(); rings.len() * segs];
        let mut get_vert =
            |mb: &mut Self, r_i: usize, k_i: usize, pt: RingPoint, col: [f32; 3], mat: MatProps| {
                let ma = mat.to_array();
                let slot = &mut cache[r_i * segs + k_i];
                if let Some(&(_, _, id)) = slot.iter().find(|&&(c, m, _)| c == col && m == ma) {
                    return id;
                }
                let id = mb.push_vert(pt.pos, col, mat, pt.weights);
                slot.push((col, ma, id));
                id
            };

        for r in 0..(rings.len() - 1) {
            for k in 0..segs {
                let k1 = (k + 1) % segs;
                let a = rings[r][k];
                let b = rings[r][k1];
                let c = rings[r + 1][k1];
                let d = rings[r + 1][k];
                // Each quad takes the colour/material of its lower-left anchor for razor-sharp
                // early-2000s colour blocks without blurry vertex interpolation.
                let col = a.color;
                let mat = a.mat;
                let i0 = get_vert(self, r, k, a, col, mat);
                let i1 = get_vert(self, r, k1, b, col, mat);
                let i2 = get_vert(self, r + 1, k1, c, col, mat);
                let i3 = get_vert(self, r + 1, k, d, col, mat);
                self.push_tri(i0, i1, i2);
                self.push_tri(i0, i2, i3);
            }
        }

        if cap_start {
            let first = &rings[0];
            let avg_pos = first.iter().fold(Vec3::ZERO, |acc, p| acc + p.pos) / (segs as f32);
            let c_id = self.push_vert(avg_pos, first[0].color, first[0].mat, first[0].weights);
            let mut ids = Vec::with_capacity(segs);
            for pt in first {
                ids.push(self.push_vert(pt.pos, pt.color, pt.mat, pt.weights));
            }
            for k in 0..segs {
                let k1 = (k + 1) % segs;
                self.push_tri(c_id, ids[k1], ids[k]);
            }
        }

        if cap_end {
            let last = &rings[rings.len() - 1];
            let avg_pos = last.iter().fold(Vec3::ZERO, |acc, p| acc + p.pos) / (segs as f32);
            let c_id = self.push_vert(avg_pos, last[0].color, last[0].mat, last[0].weights);
            let mut ids = Vec::with_capacity(segs);
            for pt in last {
                ids.push(self.push_vert(pt.pos, pt.color, pt.mat, pt.weights));
            }
            for k in 0..segs {
                let k1 = (k + 1) % segs;
                self.push_tri(c_id, ids[k], ids[k1]);
            }
        }

        self.compute_part_normals(vert_start, idx_start);
    }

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
            let v = (r as f32 + 0.5) / (rings_n as f32);
            let phi = -PI * 0.48 + v * PI * 0.96;
            let cy = phi.sin();
            let cr = phi.cos();
            let mut ring = Vec::with_capacity(segs);
            for k in 0..segs {
                let theta = (k as f32 / segs as f32) * TAU;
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

#[inline]
fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Builds the full procedural skier + gear + skis `SkinMesh` in bind pose.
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

/// Freeride ski jacket from full flared hem (`y = 0.87`) to wind collar (`y = 1.62`),
/// with razor-sharp early-2000s colour blocking.
fn build_jacket_torso(mb: &mut MeshBuilder, pal: &OutfitPalette) {
    // Athletic freeride jacket silhouette matched to shoulder pivots (x = +/-0.215).
    // Ends cleanly at hip level (y = 0.96) with flare + hip weights so bending
    // thighs in deep tucks and carves never pierce the jacket skirt.
    let stations: [(f32, f32, f32, f32, f32); 13] = [
        (0.960, -0.025, 0.216, 0.148, 0.84), // lower hem rim (clears thighs)
        (0.995, -0.025, 0.210, 0.144, 0.84), // hem trim top
        (1.055, -0.025, 0.194, 0.134, 0.85), // hip skirt
        (1.125, -0.022, 0.174, 0.122, 0.86), // waist
        (1.205, -0.018, 0.180, 0.126, 0.84), // lower chest
        (1.265, -0.015, 0.188, 0.130, 0.83), // chevron lower edge
        (1.315, -0.013, 0.194, 0.132, 0.82), // chevron upper edge
        (1.400, -0.012, 0.200, 0.132, 0.80), // upper chest
        (1.485, -0.015, 0.208, 0.124, 0.80), // athletic shoulders (inside +/-0.215 pivots)
        (1.535, -0.015, 0.156, 0.106, 0.84), // trapezius
        (1.560, -0.010, 0.102, 0.094, 0.92), // collar base
        (1.622, -0.006, 0.096, 0.092, 0.94), // collar top
        (1.618, -0.008, 0.072, 0.070, 0.95), // collar inner tuck
    ];
    let segs = 16;
    let mut rings = Vec::with_capacity(stations.len());

    for (s_idx, &(y, zc, rx, rz, sq)) in stations.iter().enumerate() {
        let ring = make_ring(
            Vec3::new(0.0, y, zc),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            segs,
            sq,
            |theta, pos| {
                // Use mid-quad angle (theta + PI/segs) so colour blocks stay symmetric!
                let mid_theta = theta + PI / segs as f32;
                let front = mid_theta.cos();
                let side = mid_theta.sin();

                let color = if s_idx >= 10 {
                    // High wind collar
                    pal.jacket_secondary
                } else if s_idx == 0 {
                    // Bottom hem contrast band
                    pal.jacket_secondary
                } else if s_idx == 5 {
                    // Razor-sharp horizontal/chevron accent stripe across chest!
                    pal.jacket_accent
                } else if s_idx >= 6 {
                    // Upper chest & broad shoulder yoke
                    if side.abs() > 0.80 && s_idx == 8 {
                        pal.jacket_accent
                    } else {
                        pal.jacket_primary
                    }
                } else {
                    // Lower torso: primary front/back with dark athletic side panels
                    if side.abs() > 0.65 {
                        pal.jacket_secondary
                    } else {
                        pal.jacket_primary
                    }
                };

                let w = if y < 1.06 {
                    // Blend front/side skirt slightly with the thighs so deep flexion
                    // moves the hem with the legs instead of exposing pants through the skirt.
                    let hem_amt = sstep(1.06, 0.96, y) * 0.34;
                    let thigh_amt = sstep(1.06, 0.96, y) * front.max(0.0) * 0.38;
                    let core_amt = (1.0 - hem_amt - thigh_amt).max(0.2);
                    let w_front = front.max(0.0);
                    let w_back = (-front).max(0.0);
                    let w_left = side.max(0.0);
                    let w_right = (-side).max(0.0);
                    let thigh = if side >= 0.0 {
                        Bone::ThighL
                    } else {
                        Bone::ThighR
                    };
                    SkinWeights::from_pairs(&[
                        (Bone::Pelvis, core_amt * 0.72),
                        (Bone::Spine1, core_amt * 0.28),
                        (thigh, thigh_amt),
                        (Bone::HemFront, hem_amt * w_front),
                        (Bone::HemBack, hem_amt * w_back),
                        (Bone::HemLeft, hem_amt * w_left),
                        (Bone::HemRight, hem_amt * w_right),
                    ])
                } else if y < 1.15 {
                    let t = sstep(0.98, 1.15, y);
                    SkinWeights::from_pairs(&[(Bone::Pelvis, 1.0 - t), (Bone::Spine1, t)])
                } else if y < 1.30 {
                    let t = sstep(1.15, 1.30, y);
                    SkinWeights::from_pairs(&[(Bone::Spine1, 1.0 - t), (Bone::Spine2, t)])
                } else if y < 1.53 {
                    let t = sstep(1.30, 1.46, y);
                    let mut pairs = vec![(Bone::Spine2, 1.0 - t), (Bone::Spine3, t)];
                    if pos.x.abs() > 0.14 && y > 1.40 {
                        let (clav, arm) = if pos.x > 0.0 {
                            (Bone::ClavicleL, Bone::UpperArmL)
                        } else {
                            (Bone::ClavicleR, Bone::UpperArmR)
                        };
                        let ct = sstep(0.14, 0.205, pos.x.abs()) * 0.25;
                        let at = sstep(0.16, 0.205, pos.x.abs()) * sstep(1.42, 1.49, y) * 0.22;
                        pairs.push((clav, ct));
                        pairs.push((arm, at));
                    }
                    SkinWeights::from_pairs(&pairs)
                } else if y < 1.56 {
                    let t = sstep(1.48, 1.56, y);
                    SkinWeights::from_pairs(&[
                        (Bone::Spine3, 1.0 - t * 0.45),
                        (Bone::Neck, t * 0.45),
                    ])
                } else {
                    SkinWeights::from_pairs(&[(Bone::Spine3, 0.45), (Bone::Neck, 0.55)])
                };

                (color, MatProps::FABRIC, w)
            },
        );
        rings.push(ring);
    }

    mb.add_crisp_loft(&rings, true, true);

    // Narrow 3D centre-front waterproof zipper placket seated flush on the jacket front.
    for &(y, z, bone_a, bone_b) in &[
        (1.09f32, 0.104f32, Bone::Pelvis, Bone::Spine1),
        (1.24, 0.114, Bone::Spine1, Bone::Spine2),
        (1.42, 0.117, Bone::Spine2, Bone::Spine3),
    ] {
        mb.add_box(
            Vec3::new(0.0, y, z),
            Quat::IDENTITY,
            Vec3::new(0.009, 0.085, 0.005),
            [0.03, 0.034, 0.045],
            MatProps::PLASTIC,
            SkinWeights::from_pairs(&[(bone_a, 0.5), (bone_b, 0.5)]),
        );
    }
}

/// Sleek angled hand-warmer pockets & chest pass pocket seated flush on the jacket.
fn build_jacket_pockets(mb: &mut MeshBuilder, pal: &OutfitPalette) {
    let w_waist = SkinWeights::from_pairs(&[(Bone::Spine1, 0.72), (Bone::Pelvis, 0.28)]);
    let w_chest = SkinWeights::from_pairs(&[(Bone::Spine2, 0.45), (Bone::Spine3, 0.55)]);

    for sign in [1.0f32, -1.0f32] {
        // Hand-warmer pocket higher up on lower ribs (flush to torso superellipse).
        let rot = Quat::from_rotation_y(sign * 0.42) * Quat::from_rotation_z(-sign * 0.12);
        mb.add_box(
            Vec3::new(sign * 0.098, 1.135, 0.086),
            rot,
            Vec3::new(0.042, 0.044, 0.008),
            pal.jacket_secondary,
            MatProps::FABRIC,
            w_waist,
        );
        mb.add_box(
            Vec3::new(sign * 0.098, 1.174, 0.090),
            rot,
            Vec3::new(0.044, 0.008, 0.007),
            pal.jacket_accent,
            MatProps::FABRIC,
            w_waist,
        );
    }
    // Diagonal ski-pass pocket on left upper chest (flush & clear of backpack straps).
    mb.add_box(
        Vec3::new(0.122, 1.355, 0.094),
        Quat::from_rotation_y(0.56),
        Vec3::new(0.030, 0.036, 0.007),
        pal.jacket_secondary,
        MatProps::FABRIC,
        w_chest,
    );
}

/// Folded ski-jacket hood behind the collar along `Hood0..Hood1`.
fn build_hood(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let p0 = skel.bind[Bone::Hood0.idx()].p.as_vec3();
    let p1 = skel.bind[Bone::Hood1.idx()].p.as_vec3();
    let p_end = p1 + Vec3::new(0.0, -0.04, -0.05);

    let pts = [
        (p0 + Vec3::new(0.0, 0.03, 0.04), 0.112f32, 0.042f32, 0.0f32),
        (p0, 0.126, 0.052, 0.35),
        (p0.lerp(p1, 0.5), 0.130, 0.056, 0.65),
        (p1, 0.112, 0.046, 0.90),
        (p_end, 0.068, 0.025, 1.0),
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

/// Bold neck wrap + prominent flowing scarf routed OUTSIDE the backpack over
/// the left shoulder so its silhouette reads unmistakably from 5 m and 40 m!
fn build_scarf(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let segs = 12;
    let wrap_stations = [
        (1.535f32, 0.114f32, 0.106f32),
        (1.568, 0.120, 0.112),
        (1.598, 0.112, 0.104),
    ];
    let mut wrap_rings = Vec::with_capacity(wrap_stations.len());
    let w_wrap = SkinWeights::from_pairs(&[(Bone::Spine3, 0.55), (Bone::Neck, 0.45)]);
    for (i, &(y, rx, rz)) in wrap_stations.iter().enumerate() {
        wrap_rings.push(make_ring(
            Vec3::new(0.0, y, -0.008),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            segs,
            0.94,
            |_, _| {
                let c = if i == 1 {
                    pal.scarf_primary
                } else {
                    pal.scarf_stripe
                };
                (c, MatProps::FABRIC, w_wrap)
            },
        ));
    }
    mb.add_crisp_loft(&wrap_rings, true, true);

    // Trailing scarf tail aligned directly with Scarf0..Scarf3 bind pivots!
    let b0 = skel.bind[Bone::Scarf0.idx()].p.as_vec3();
    let b1 = skel.bind[Bone::Scarf1.idx()].p.as_vec3();
    let b2 = skel.bind[Bone::Scarf2.idx()].p.as_vec3();
    let b3 = skel.bind[Bone::Scarf3.idx()].p.as_vec3();
    let tip = b3 + (b3 - b2).normalize() * 0.16;

    let spine = [
        (b0, 0.046f32, 0.013f32, 0.0f32),
        (b0.lerp(b1, 0.5), 0.052, 0.012, 0.5),
        (b1, 0.056, 0.011, 1.0),
        (b1.lerp(b2, 0.5), 0.060, 0.011, 1.5),
        (b2, 0.064, 0.010, 2.0),
        (b2.lerp(b3, 0.5), 0.066, 0.010, 2.5),
        (b3, 0.066, 0.009, 3.0),
        (tip, 0.056, 0.007, 3.4),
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

        let w = if i == 0 {
            // Anchor root directly to Spine3 so the tail never detaches from the collar wrap.
            SkinWeights::from_pairs(&[(Bone::Spine3, 0.60), (Bone::Scarf0, 0.40)])
        } else {
            let seg_i = (u.floor() as usize).min(2);
            let frac = (u - seg_i as f32).clamp(0.0, 1.0);
            SkinWeights::from_pairs(&[
                (scarf_bones[seg_i], 1.0 - frac),
                (scarf_bones[seg_i + 1], frac),
            ])
        };
        let is_stripe = i == 2 || i == 5;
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
    mb.add_crisp_loft(&tail_rings, true, true);
}

/// Compact low-profile backcountry backpack with crisp accent lid & sleek flush straps.
fn build_backpack(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let p = skel.bind[Bone::Pack.idx()].p.as_vec3();
    let w_pack = SkinWeights::single(Bone::Pack);

    let stations: [(f32, f32, f32, f32); 7] = [
        (-0.18, -0.015, 0.105, 0.045),
        (-0.13, -0.038, 0.138, 0.072),
        (-0.02, -0.046, 0.144, 0.080),
        (0.07, -0.044, 0.138, 0.076),
        (0.115, -0.038, 0.130, 0.070),
        (0.165, -0.028, 0.112, 0.056),
        (0.195, -0.010, 0.078, 0.036),
    ];
    let segs = 10;
    let mut rings = Vec::with_capacity(stations.len());
    for (idx, &(dy, dz, rx, rz)) in stations.iter().enumerate() {
        rings.push(make_ring(
            p + Vec3::new(0.0, dy, dz),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            segs,
            0.70,
            |theta, _| {
                let mid_theta = theta + PI / segs as f32;
                let back = -mid_theta.cos();
                let col = if back > 0.25 && (idx == 4 || idx == 5) {
                    pal.pack_accent
                } else {
                    pal.pack_primary
                };
                (col, MatProps::FABRIC, w_pack)
            },
        ));
    }
    mb.add_crisp_loft(&rings, true, true);

    // Sleek, thin shoulder straps hugging the upper chest superellipse flush.
    let w_strap = SkinWeights::from_pairs(&[(Bone::Spine3, 0.75), (Bone::Pack, 0.25)]);
    for sign in [1.0f32, -1.0f32] {
        mb.add_box(
            Vec3::new(sign * 0.088, 1.422, 0.100),
            Quat::from_rotation_x(0.05) * Quat::from_rotation_y(sign * 0.28),
            Vec3::new(0.014, 0.088, 0.005),
            pal.pack_primary,
            MatProps::FABRIC,
            w_strap,
        );
    }
    // Thin low-profile sternum clip seated flush between the straps.
    mb.add_box(
        Vec3::new(0.0, 1.385, 0.118),
        Quat::IDENTITY,
        Vec3::new(0.082, 0.007, 0.004),
        pal.pack_accent,
        MatProps::PLASTIC,
        w_strap,
    );
}

/// Sculpted balaclava/neck gaiter, glossy freeride helmet with crisp centre stripe
/// and brow visor, oversized dark-framed goggles with rich mirrored lens, and strap.
fn build_head_helmet_goggles(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let head = skel.bind[Bone::Head.idx()].p.as_vec3();
    let w_head = SkinWeights::single(Bone::Head);
    let w_neck = SkinWeights::from_pairs(&[(Bone::Neck, 0.55), (Bone::Head, 0.45)]);

    // 1. Lower face & chin balaclava/gaiter (substantial neck seating head solidly on collar).
    let gaiter_col = [0.032, 0.036, 0.045];
    mb.add_ellipsoid(
        head + Vec3::new(0.0, 0.062, 0.012),
        Quat::IDENTITY,
        Vec3::new(0.082, 0.098, 0.096),
        8,
        12,
        |_| (gaiter_col, MatProps::FABRIC),
        w_head,
    );
    let neck_rings: Vec<Vec<RingPoint>> = [0.0f32, 0.045, 0.092]
        .iter()
        .map(|&dy| {
            make_ring(
                skel.bind[Bone::Neck.idx()].p.as_vec3() + Vec3::new(0.0, dy, 0.002),
                Vec3::Z,
                Vec3::X,
                0.074,
                0.072,
                10,
                0.95,
                |_, _| (gaiter_col, MatProps::FABRIC, w_neck),
            )
        })
        .collect();
    mb.add_loft(&neck_rings, true, true);

    // 2. Proportionate freeride helmet shell (22.5-23.5 cm wide).
    let helmet_stations: [(f32, f32, f32, f32, f32); 9] = [
        (0.040, -0.020, 0.104, 0.108, 0.90),
        (0.074, -0.015, 0.111, 0.118, 0.88),
        (0.112, -0.006, 0.114, 0.124, 0.86),
        (0.148, -0.004, 0.112, 0.122, 0.86),
        (0.180, -0.010, 0.100, 0.110, 0.88),
        (0.205, -0.014, 0.078, 0.086, 0.90),
        (0.222, -0.016, 0.048, 0.054, 0.92),
        (0.230, -0.016, 0.020, 0.022, 0.95),
        (0.233, -0.016, 0.006, 0.006, 0.95),
    ];
    let h_segs = 16;
    let mut h_rings = Vec::with_capacity(helmet_stations.len());
    for &(dy, dz, rx, rz, sq) in &helmet_stations {
        let mut ring = make_ring(
            head + Vec3::new(0.0, dy, dz),
            Vec3::Z,
            Vec3::X,
            rz,
            rx,
            h_segs,
            sq,
            |theta, pos| {
                let mid_theta = theta + PI / h_segs as f32;
                let front = mid_theta.cos();
                let side = mid_theta.sin();
                // Uniform-width centre racing stripe from brow over crown to rear.
                let stripe = pos.x.abs() < 0.028;
                let ear_pad = dy < 0.074 && side.abs() > 0.72 && front < 0.25;
                let col = if ear_pad {
                    [0.028, 0.030, 0.038]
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
                (col, mat, w_head)
            },
        );
        for (k, pt) in ring.iter_mut().enumerate() {
            let theta = (k as f32 / h_segs as f32) * TAU;
            let front = theta.cos();
            if dy < 0.118 && front > 0.30 {
                let cut = ((front - 0.30) / 0.70).clamp(0.0, 1.0);
                pt.pos.z -= 0.026 * cut * (1.0 - sstep(0.09, 0.122, dy));
            }
            if (dy - 0.128).abs() < 0.028 && front > 0.50 {
                let brim = (1.0 - ((dy - 0.128).abs() / 0.028)) * ((front - 0.50) / 0.50);
                pt.pos.z += 0.020 * brim;
            }
        }
        h_rings.push(ring);
    }
    mb.add_crisp_loft(&h_rings, true, true);

    // 3. Oversized early-2000s ski goggles (chunky frame + glossy mirrored curved lens).
    let g_y = head.y + 0.088;
    let g_z = head.z + 0.024;
    let arc_segs = 11usize;
    let build_goggle_band = |mb: &mut MeshBuilder,
                             half_h: f32,
                             r_inner: f32,
                             r_outer: f32,
                             arc_half: f32,
                             col: [f32; 3],
                             mat: MatProps| {
        let mut rings = Vec::with_capacity(arc_segs);
        for i in 0..arc_segs {
            let u = i as f32 / (arc_segs - 1) as f32;
            let a = -arc_half + u * 2.0 * arc_half;
            let nose = (1.0 - (a / 0.28).abs()).clamp(0.0, 1.0);
            let h_bot = -half_h + nose * 0.016;
            let h_top = half_h * (1.0 - 0.12 * (a / arc_half).powi(2));

            let radial = Vec3::new(a.sin(), 0.0, a.cos());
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

    build_goggle_band(
        mb,
        0.041,
        0.088,
        0.120,
        0.86,
        pal.goggle_frame,
        MatProps::PLASTIC,
    );
    build_goggle_band(
        mb,
        0.033,
        0.114,
        0.126,
        0.78,
        pal.goggle_lens,
        MatProps::LENS,
    );

    // 4. Elastic goggle strap around helmet + rear retainer clip.
    let strap_segs = 18;
    let strap_rings: Vec<Vec<RingPoint>> = [-0.015f32, 0.015]
        .iter()
        .map(|&dy| {
            make_ring(
                Vec3::new(0.0, g_y + dy, head.z - 0.012),
                Vec3::Z,
                Vec3::X,
                0.126,
                0.118,
                strap_segs,
                0.88,
                |theta, _| {
                    let stripe = ((theta + PI / strap_segs as f32) * 3.0).cos() > 0.35;
                    let col = if stripe {
                        pal.jacket_accent
                    } else {
                        [0.03, 0.032, 0.04]
                    };
                    (col, MatProps::FABRIC, w_head)
                },
            )
        })
        .collect();
    mb.add_crisp_loft(&strap_rings, false, false);
    mb.add_box(
        head + Vec3::new(0.0, 0.088, -0.138),
        Quat::IDENTITY,
        Vec3::new(0.015, 0.022, 0.009),
        pal.goggle_frame,
        MatProps::PLASTIC,
        w_head,
    );
}

/// Jacket sleeves with rounded tapered deltoid shoulder caps (zero flat step),
/// crisp colour-blocked elbow & cuff bands, and chunky ski gloves.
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

        struct ArmStation {
            pos: Vec3,
            tangent: Vec3,
            r_fwd: f32,
            r_side: f32,
            w: SkinWeights,
            col: [f32; 3],
        }

        // Rounded deltoid cap tapering smoothly into torso so shoulders have zero flat step.
        let arm_stations = [
            ArmStation {
                pos: shldr - upper_dir * 0.030 + Vec3::new(-sign * 0.072, -0.004, 0.0),
                tangent: upper_dir,
                r_fwd: 0.056,
                r_side: 0.052,
                w: SkinWeights::from_pairs(&[(Bone::Spine3, 0.72), (b_clav, 0.28)]),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: shldr + Vec3::new(-sign * 0.014, 0.008, 0.0),
                tangent: upper_dir,
                r_fwd: 0.074,
                r_side: 0.070,
                w: SkinWeights::from_pairs(&[
                    (b_upper, 0.55),
                    (b_clav, 0.30),
                    (Bone::Spine3, 0.15),
                ]),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: shldr.lerp(elbow, 0.28),
                tangent: upper_dir,
                r_fwd: 0.068,
                r_side: 0.065,
                w: SkinWeights::from_pairs(&[(b_upper, 0.92), (b_clav, 0.08)]),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: shldr.lerp(elbow, 0.66),
                tangent: upper_dir,
                r_fwd: 0.063,
                r_side: 0.060,
                w: SkinWeights::from_pairs(&[(b_upper, 0.88), (b_fore, 0.12)]),
                col: pal.jacket_secondary,
            },
            // Dense elbow transition rings with crisp accent stripe.
            ArmStation {
                pos: shldr.lerp(elbow, 0.88),
                tangent: (upper_dir + fore_dir).normalize(),
                r_fwd: 0.064,
                r_side: 0.059,
                w: SkinWeights::from_pairs(&[(b_upper, 0.68), (b_fore, 0.32)]),
                col: pal.jacket_accent,
            },
            ArmStation {
                pos: elbow,
                tangent: (upper_dir + fore_dir).normalize(),
                r_fwd: 0.065,
                r_side: 0.058,
                w: SkinWeights::from_pairs(&[(b_upper, 0.50), (b_fore, 0.50)]),
                col: pal.jacket_secondary,
            },
            ArmStation {
                pos: elbow.lerp(wrist, 0.14),
                tangent: (upper_dir + fore_dir).normalize(),
                r_fwd: 0.062,
                r_side: 0.056,
                w: SkinWeights::from_pairs(&[(b_upper, 0.28), (b_fore, 0.72)]),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: elbow.lerp(wrist, 0.52),
                tangent: fore_dir,
                r_fwd: 0.057,
                r_side: 0.054,
                w: SkinWeights::single(b_fore),
                col: pal.jacket_primary,
            },
            ArmStation {
                pos: elbow.lerp(wrist, 0.80),
                tangent: fore_dir,
                r_fwd: 0.055,
                r_side: 0.052,
                w: SkinWeights::from_pairs(&[(b_fore, 0.85), (b_hand, 0.15)]),
                col: pal.jacket_accent,
            },
            ArmStation {
                pos: wrist - fore_dir * 0.022,
                tangent: fore_dir,
                r_fwd: 0.052,
                r_side: 0.049,
                w: SkinWeights::from_pairs(&[(b_fore, 0.65), (b_hand, 0.35)]),
                col: pal.jacket_secondary,
            },
        ];

        let segs = 10;
        let mut rings = Vec::with_capacity(arm_stations.len());
        for st in &arm_stations {
            let t = st.tangent;
            let u = (Vec3::Z - t * Vec3::Z.dot(t)).normalize();
            let v = t.cross(u).normalize();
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
        mb.add_crisp_loft(&rings, true, true);

        // Chunky ski glove with padded cuff & thumb.
        let hand_q = super::skeleton::dquat_to_quat(skel.bind[b_hand.idx()].q);
        let hand_down = hand_q * Vec3::NEG_Y;
        let hand_fwd = hand_q * Vec3::Z;
        let hand_side = hand_down.cross(hand_fwd).normalize();

        let glove_stations: [(f32, f32, f32, [f32; 3], SkinWeights); 6] = [
            (
                -0.024,
                0.058,
                0.056,
                pal.jacket_secondary,
                SkinWeights::from_pairs(&[(b_fore, 0.45), (b_hand, 0.55)]),
            ),
            (
                0.012,
                0.056,
                0.053,
                pal.glove,
                SkinWeights::from_pairs(&[(b_fore, 0.15), (b_hand, 0.85)]),
            ),
            (0.058, 0.051, 0.042, pal.glove, SkinWeights::single(b_hand)),
            (0.106, 0.048, 0.035, pal.glove, SkinWeights::single(b_hand)),
            (
                0.138,
                0.041,
                0.026,
                pal.jacket_accent,
                SkinWeights::single(b_hand),
            ),
            (0.160, 0.024, 0.016, pal.glove, SkinWeights::single(b_hand)),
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
        mb.add_crisp_loft(&g_rings, true, true);

        let thumb_p = wrist + hand_down * 0.072 + hand_fwd * 0.032 + hand_side * (-sign * 0.030);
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

/// Hip saddle + articulated ski pants whose upper thighs tuck cleanly inside
/// the jacket skirt (never poking a cylinder cap through the hip!).
fn build_pelvis_and_pants(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let pelvis_p = skel.bind[Bone::Pelvis.idx()].p.as_vec3();
    let p_stations: [(f32, f32, f32); 4] = [
        (-0.145, 0.168, 0.114),
        (-0.075, 0.174, 0.120),
        (-0.005, 0.168, 0.116),
        (0.045, 0.158, 0.108),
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

        // Athletic ski pants tapering cleanly to the flared gaiter cuff over the boot.
        let leg_stations: [(Vec3, Vec3, f32, f32, f32, SkinWeights, bool); 11] = [
            (
                hip + Vec3::new(-sign * 0.028, 0.005, 0.0),
                thigh_dir,
                0.082,
                0.078,
                0.0,
                SkinWeights::from_pairs(&[(Bone::Pelvis, 0.78), (b_thigh, 0.22)]),
                false,
            ),
            (
                hip.lerp(knee, 0.18) + Vec3::new(-sign * 0.008, 0.0, 0.0),
                thigh_dir,
                0.096,
                0.092,
                0.002,
                SkinWeights::from_pairs(&[(Bone::Pelvis, 0.28), (b_thigh, 0.72)]),
                false,
            ),
            (
                hip.lerp(knee, 0.48),
                thigh_dir,
                0.092,
                0.088,
                0.004,
                SkinWeights::single(b_thigh),
                false,
            ),
            (
                hip.lerp(knee, 0.76),
                thigh_dir,
                0.086,
                0.082,
                0.008,
                SkinWeights::from_pairs(&[(b_thigh, 0.90), (b_shank, 0.10)]),
                false,
            ),
            // Sculpted articulated knee zone.
            (
                hip.lerp(knee, 0.90),
                (thigh_dir + shank_dir).normalize(),
                0.088,
                0.082,
                0.014,
                SkinWeights::from_pairs(&[(b_thigh, 0.70), (b_shank, 0.30)]),
                true,
            ),
            (
                knee,
                (thigh_dir + shank_dir).normalize(),
                0.092,
                0.082,
                0.020,
                SkinWeights::from_pairs(&[(b_thigh, 0.50), (b_shank, 0.50)]),
                true,
            ),
            (
                knee.lerp(boot, 0.12),
                (thigh_dir + shank_dir).normalize(),
                0.086,
                0.080,
                0.014,
                SkinWeights::from_pairs(&[(b_thigh, 0.28), (b_shank, 0.72)]),
                true,
            ),
            (
                knee.lerp(boot, 0.38),
                shank_dir,
                0.082,
                0.078,
                0.005,
                SkinWeights::single(b_shank),
                false,
            ),
            (
                knee.lerp(boot, 0.64),
                shank_dir,
                0.084,
                0.080,
                0.004,
                SkinWeights::from_pairs(&[(b_shank, 0.88), (b_boot, 0.12)]),
                false,
            ),
            // Flared ski-pant gaiter cuff over ski boot.
            (
                boot + Vec3::new(0.0, 0.125, 0.006),
                shank_dir,
                0.090,
                0.086,
                0.008,
                SkinWeights::from_pairs(&[(b_shank, 0.65), (b_boot, 0.35)]),
                false,
            ),
            (
                boot + Vec3::new(0.0, 0.085, 0.010),
                shank_dir,
                0.092,
                0.088,
                0.010,
                SkinWeights::from_pairs(&[(b_shank, 0.55), (b_boot, 0.45)]),
                false,
            ),
        ];

        let segs = 12;
        let mut rings = Vec::with_capacity(leg_stations.len());
        for (st_idx, &(pos, t, rf, rs, fwd_shift, w, is_knee)) in leg_stations.iter().enumerate() {
            let u = (Vec3::Z - t * Vec3::Z.dot(t)).normalize();
            let v = t.cross(u).normalize();
            rings.push(make_ring(
                pos + u * fwd_shift,
                u,
                v,
                rf,
                rs,
                segs,
                0.86,
                |theta, _| {
                    let mid_theta = theta + PI / segs as f32;
                    let front = mid_theta.cos();
                    let lateral = mid_theta.sin();
                    let outer = -sign * lateral;
                    // Sleek narrow crisp outer racing stripe (1 quad strip, below hip tuck).
                    let is_stripe = st_idx >= 1 && outer > 0.88;
                    let is_pad = is_knee && front > 0.45;
                    let (col, mat) = if is_stripe {
                        (pal.pants_stripe, MatProps::PANT_FABRIC)
                    } else if is_pad {
                        (
                            [
                                pal.pants_primary[0] * 0.55,
                                pal.pants_primary[1] * 0.55,
                                pal.pants_primary[2] * 0.55,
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
        mb.add_crisp_loft(&rings, true, true);
    }
}

/// Chunky alpine ski boots with power strap and 4 metallic buckles.
fn build_boots(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    for (side_idx, sign) in [(0usize, 1.0f32), (1usize, -1.0f32)] {
        let (b_shank, b_boot) = if side_idx == 0 {
            (Bone::ShankL, Bone::BootL)
        } else {
            (Bone::ShankR, Bone::BootR)
        };
        let ankle = skel.bind[b_boot.idx()].p.as_vec3();
        let w_boot = SkinWeights::single(b_boot);

        // Keep the rigid plastic boot shell 100% bound to the boot bone; only the
        // soft upper liner/power-strap lip yields slightly to shin flex.
        let cuff_stations: [(f32, f32, f32, f32, [f32; 3], SkinWeights); 5] = [
            (-0.04, 0.005, 0.068, 0.056, pal.boot_primary, w_boot),
            (0.02, 0.012, 0.072, 0.060, pal.boot_primary, w_boot),
            (0.08, 0.022, 0.074, 0.062, pal.boot_primary, w_boot),
            (0.135, 0.032, 0.076, 0.064, pal.boot_accent, w_boot),
            (
                0.165,
                0.038,
                0.070,
                0.058,
                [0.04, 0.04, 0.05],
                SkinWeights::from_pairs(&[(b_boot, 0.85), (b_shank, 0.15)]),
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
        mb.add_crisp_loft(&cuff_rings, true, true);

        let clog_stations: [(f32, f32, f32, f32, [f32; 3]); 6] = [
            (-0.130, -0.072, 0.046, 0.036, [0.05, 0.05, 0.06]),
            (-0.085, -0.054, 0.056, 0.056, pal.boot_primary),
            (-0.010, -0.048, 0.060, 0.062, pal.boot_primary),
            (0.085, -0.056, 0.058, 0.052, pal.boot_primary),
            (0.160, -0.068, 0.052, 0.038, pal.boot_accent),
            (0.195, -0.078, 0.042, 0.026, [0.05, 0.05, 0.06]),
        ];
        let mut clog_rings = Vec::with_capacity(clog_stations.len());
        for &(dz, dy, rx, ry, col) in &clog_stations {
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
        mb.add_crisp_loft(&clog_rings, true, true);

        let buckle_col = [0.78, 0.80, 0.85];
        let buckles = [
            (
                Vec3::new(sign * 0.045, 0.095, 0.068),
                Quat::from_rotation_y(sign * 0.45),
            ),
            (
                Vec3::new(sign * 0.045, 0.045, 0.062),
                Quat::from_rotation_y(sign * 0.45),
            ),
            (
                Vec3::new(sign * 0.042, -0.022, 0.088),
                Quat::from_rotation_x(0.35),
            ),
            (
                Vec3::new(sign * 0.040, -0.042, 0.135),
                Quat::from_rotation_x(0.28),
            ),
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

/// Step-in alpine ski bindings mounted rigidly to the center ski bone.
fn build_bindings(mb: &mut MeshBuilder, skel: &Skeleton, pal: &OutfitPalette) {
    let dark = [0.045, 0.05, 0.06];
    let steel = [0.72, 0.75, 0.80];

    for side_idx in 0..2 {
        let b_mid = Bone::ski_bone(side_idx, 3);
        let base = skel.bind[b_mid.idx()].p.as_vec3();
        let w = SkinWeights::single(b_mid);

        mb.add_box(
            base + Vec3::new(0.0, 0.026, -0.015),
            Quat::IDENTITY,
            Vec3::new(0.036, 0.011, 0.185),
            dark,
            MatProps::PLASTIC,
            w,
        );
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

fn ski_weights_for_s(side_idx: usize, s: f32, half_len: f32) -> SkinWeights {
    let u = (s / half_len.max(0.1)).clamp(-1.0, 1.0) as f64;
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

/// Generates both skis directly from `ski_profile` with crisp top-sheet geometric
/// blocks, bright sidewalls, metallic steel edges, and dark graphite base.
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

    let half_len = samples.iter().map(|p| p.s.abs()).fold(0.88f32, f32::max);

    let steel = [0.84, 0.87, 0.92];
    let base_dark = [0.035, 0.04, 0.05];

    for side_idx in 0..2 {
        let x0 = skel.bind[Bone::ski_bone(side_idx, 3).idx()].p.x as f32;
        let side_mirror = if side_idx == 0 { 1.0f32 } else { -1.0f32 };

        let mut rings = Vec::with_capacity(samples.len());
        for samp in samples {
            let hw = samp.half_width.max(0.008);
            let th = samp.thickness.max(0.004);
            let s = samp.s;
            let u = s / half_len;
            let w = ski_weights_for_s(side_idx, s, half_len);

            let top_col_at = |x_frac: f32| -> [f32; 3] {
                let diag = u * 1.3 + side_mirror * x_frac * 0.35;
                if u > 0.58 || u < -0.66 || (diag - 0.32).abs() < 0.18 || (diag + 0.42).abs() < 0.16
                {
                    pal.ski_accent
                } else if diag > 0.0 {
                    pal.ski_primary
                } else {
                    pal.ski_secondary
                }
            };
            let base_center_col = if u.abs() < 0.48 {
                pal.ski_primary
            } else {
                base_dark
            };

            let pts_spec: [(f32, f32, [f32; 3], MatProps); 10] = [
                (hw * 0.86, th, top_col_at(0.85), MatProps::SKI_TOP),
                (hw * 0.25, th * 1.06, top_col_at(0.25), MatProps::SKI_TOP),
                (-hw * 0.25, th * 1.06, top_col_at(-0.25), MatProps::SKI_TOP),
                (-hw * 0.86, th, top_col_at(-0.85), MatProps::SKI_TOP),
                (-hw, th * 0.28, pal.ski_accent, MatProps::PLASTIC),
                (-hw, 0.0, steel, MatProps::METAL),
                (-hw * 0.35, 0.0, base_center_col, MatProps::SKI_BASE),
                (hw * 0.35, 0.0, base_center_col, MatProps::SKI_BASE),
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
        mb.add_crisp_loft(&rings, true, true);
    }
}

/// Ski poles with ergonomic grips, metallic shafts, freeride powder baskets, and tips.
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

        let stations: [(f32, f32, [f32; 3], MatProps); 10] = [
            (0.055, 0.017, pal.jacket_accent, MatProps::PLASTIC),
            (0.035, 0.019, grip_col, MatProps::PLASTIC),
            (-0.045, 0.016, grip_col, MatProps::PLASTIC),
            (-0.095, 0.017, pal.jacket_accent, MatProps::PLASTIC),
            (-0.105, 0.009, pal.pole_shaft, MatProps::METAL),
            (-len * 0.45, 0.0085, pal.pole_shaft, MatProps::METAL),
            (-len * 0.88, 0.0072, pal.pole_shaft, MatProps::METAL),
            (-len + 0.085, 0.009, basket_col, MatProps::PLASTIC),
            (-len + 0.045, 0.007, tip_col, MatProps::METAL),
            (-len, 0.0025, tip_col, MatProps::METAL),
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
        mb.add_crisp_loft(&rings, true, true);

        let by = -len + 0.085;
        let basket_stations: [(f32, f32, [f32; 3]); 4] = [
            (by + 0.012, 0.014, pal.jacket_accent),
            (by + 0.004, 0.050, basket_col),
            (by - 0.005, 0.050, basket_col),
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
        mb.add_crisp_loft(&b_rings, true, true);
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
            for c in v
                .position
                .iter()
                .chain(&v.normal)
                .chain(&v.color)
                .chain(&v.material)
            {
                assert!(c.is_finite(), "vertex {i} has non-finite attribute");
            }
            let n_len = Vec3::from_array(v.normal).length();
            assert!(
                (n_len - 1.0).abs() < 1e-3,
                "vertex {i} normal len = {n_len}"
            );

            let w_sum: f32 = v.weights.iter().sum();
            assert!(
                (w_sum - 1.0).abs() < 1e-4,
                "vertex {i} weight sum = {w_sum}"
            );
            for k in 0..4 {
                assert!(v.weights[k] >= 0.0);
                assert!(
                    (v.joints[k] as usize) < BONE_COUNT,
                    "vertex {i} invalid joint {}",
                    v.joints[k]
                );
            }
        }

        let mut outward_ok = 0usize;
        let mut total_tris = 0usize;
        let mut signed_vol = 0.0f64;
        for tri in mesh.indices.as_chunks::<3>().0 {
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
            outward_ok,
            total_tris,
            "inverted winding on {} of {total_tris} triangles",
            total_tris - outward_ok
        );
    }
}
