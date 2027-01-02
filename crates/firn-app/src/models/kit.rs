//! Simple solids that the scenery is put together from, and its one palette.
use super::{tri, tri_ext};
use crate::mesh::{PropMat, PropMesh};
use firn_sim::math::Pcg32;
use glam::{Mat3, Vec3};

/// Linear RGB. The last number is how readily snow lies on it, 0 to 1. Below
/// zero the thing gives light of its own, that many times its colour.
pub type Colour = [f32; 4];
pub const SNOW: Colour = [0.84, 0.94, 1., 1.];
pub const PINE: Colour = [0.008, 0.083, 0.063, 0.];
pub const BARK: Colour = [0.13, 0.06, 0.045, 0.15];
pub const TWIG: Colour = [0.16, 0.055, 0.04, 0.3];
pub const STRAW: Colour = [0.52, 0.36, 0.13, 0.1];
pub const SILVER: Colour = [0.27, 0.235, 0.22, 0.35];
pub const TIMBER: Colour = [0.15, 0.058, 0.026, 0.3];
pub const PLANK: Colour = [0.3, 0.135, 0.055, 0.3];
pub const MASONRY: Colour = [0.2, 0.19, 0.21, 0.4];
/// Vertical architectural materials with low snow-stick so walls keep rich grain & contrast.
pub const TIMBER_WALL: Colour = [0.11, 0.044, 0.018, 0.04];
pub const PLANK_WALL: Colour = [0.27, 0.125, 0.046, 0.04];
pub const LARCH_WARM: Colour = [0.34, 0.165, 0.062, 0.04];
pub const STONE_WALL: Colour = [0.23, 0.22, 0.21, 0.06];
pub const STONE_QUOIN: Colour = [0.31, 0.295, 0.275, 0.08];
pub const SHUTTER_GREEN: Colour = [0.032, 0.115, 0.062, 0.05];
pub const SHUTTER_RED: Colour = [0.38, 0.042, 0.028, 0.05];
pub const IRON: Colour = [0.045, 0.048, 0.056, 0.05];
pub const HEMP: Colour = [0.34, 0.24, 0.12, 0.04];
pub const GILT: Colour = [0.74, 0.48, 0.14, 0.02];
pub const ROOF_SLATE: Colour = [0.09, 0.095, 0.11, 0.25];
pub const PLASTER: Colour = [0.72, 0.66, 0.54, 0.1];
pub const STEEL: Colour = [0.17, 0.22, 0.3, 0.3];
pub const RUST: Colour = [0.27, 0.085, 0.03, 0.35];
pub const RED: Colour = [0.66, 0.03, 0.018, 0.2];
pub const ORANGE: Colour = [1., 0.17, 0.008, 0.1];
pub const YELLOW: Colour = [0.95, 0.55, 0.03, 0.2];
pub const BRONZE: Colour = [0.55, 0.26, 0.05, 0.1];
pub const GLASS: Colour = [0.03, 0.06, 0.12, 0.];
pub const BLACK: Colour = [0.012, 0.012, 0.018, 0.];
/// A lit window and a lamp.
pub const WINDOW: Colour = [1., 0.5, 0.13, -2.6];
/// `objects.wgsl` knows a lamp and a paper lantern by the strength of their glow.
pub const LAMP: Colour = [1., 0.44, 0.09, -6.75];
pub const PAPER_LAMP: Colour = [1., 0.36, 0.12, -2.25];
pub const BEACON: Colour = [1., 0.05, 0.02, -7.];

pub fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
pub fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn spin(yaw: f32) -> Mat3 {
    Mat3::from_rotation_y(yaw)
}

/// Maps a palette colour to its explicit PBR material.
fn mat_for(colour: Colour) -> PropMat {
    if colour == SNOW {
        PropMat::Snow
    } else if colour == YELLOW {
        // Paint and cloth. By its colour alone it would pass for wood.
        PropMat::Plain
    } else if colour == BARK || colour == TWIG || colour == SILVER {
        PropMat::Bark
    } else if colour == TIMBER
        || colour == PLANK
        || colour == TIMBER_WALL
        || colour == PLANK_WALL
        || colour == LARCH_WARM
        || colour == SHUTTER_GREEN
        || colour == SHUTTER_RED
        || colour == HEMP
    {
        PropMat::Timber
    } else if colour == MASONRY || colour == STONE_WALL || colour == STONE_QUOIN {
        PropMat::Masonry
    } else if colour == ROOF_SLATE {
        PropMat::Roof
    } else if colour == STEEL
        || colour == RUST
        || colour == BRONZE
        || colour == IRON
        || colour == GILT
    {
        PropMat::Metal
    } else {
        PropMat::infer(colour)
    }
}

/// Base icosahedron vertices and triangle indices for watertight sculpted rock meshes.
fn icosahedron() -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let raw = [
        [-1., t, 0.],
        [1., t, 0.],
        [-1., -t, 0.],
        [1., -t, 0.],
        [0., -1., t],
        [0., 1., t],
        [0., -1., -t],
        [0., 1., -t],
        [t, 0., -1.],
        [t, 0., 1.],
        [-t, 0., -1.],
        [-t, 0., 1.],
    ];
    let verts = raw
        .into_iter()
        .map(|[x, y, z]| Vec3::new(x, y, z).normalize())
        .collect();
    let tris = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    (verts, tris)
}

fn octahedron() -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let verts = vec![
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::NEG_X,
        Vec3::NEG_Y,
        Vec3::NEG_Z,
    ];
    let tris = vec![
        [1, 2, 0],
        [1, 0, 5],
        [1, 5, 3],
        [1, 3, 2],
        [4, 0, 2],
        [4, 5, 0],
        [4, 3, 5],
        [4, 2, 3],
    ];
    (verts, tris)
}

pub(super) fn subdivided_sphere(subdiv: usize) -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let (mut verts, mut tris) = icosahedron();
    for _ in 0..subdiv {
        tris = halved(&mut verts, tris, |a, b| (a + b).normalize());
    }
    (verts, tris)
}

/// Cuts every triangle in four. `mid` says where the middle of an edge lies.
pub(super) fn halved(
    verts: &mut Vec<Vec3>,
    tris: Vec<[usize; 3]>,
    mid: impl Fn(Vec3, Vec3) -> Vec3,
) -> Vec<[usize; 3]> {
    let mut midpoints = std::collections::HashMap::<(usize, usize), usize>::new();
    let mut next = Vec::with_capacity(tris.len() * 4);
    let mut mid = |a: usize, b: usize| -> usize {
        let key = (a.min(b), a.max(b));
        *midpoints.entry(key).or_insert_with(|| {
            verts.push(mid(verts[a], verts[b]));
            verts.len() - 1
        })
    };
    for [a, b, c] in tris {
        let ab = mid(a, b);
        let bc = mid(b, c);
        let ca = mid(c, a);
        next.push([a, ab, ca]);
        next.push([b, bc, ab]);
        next.push([c, ca, bc]);
        next.push([ab, bc, ca]);
    }
    next
}

/// A mesh in the making.
pub struct Kit {
    pub mesh: PropMesh,
    pub rng: Pcg32,
    /// Triangles of a blob: 80, or 20 or 8 for what is seen from afar. With less than 80
    /// the snow on a rock is only a colour.
    pub blob: usize,
}
impl Kit {
    pub fn new(seed: u64) -> Self {
        Self {
            mesh: PropMesh::default(),
            rng: Pcg32::new(seed, 457),
            blob: 80,
        }
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        self.rng.range(a.into(), b.into()) as f32
    }
    /// Moves everything built since the mesh had `from` vertices.
    pub fn shift(&mut self, from: usize, by: Vec3) {
        for p in &mut self.mesh.vertices[from..] {
            p.position = (Vec3::from(p.position) + by).to_array();
        }
    }
    /// One face of a solid around `inside`, turned to look away from there.
    pub fn face(&mut self, inside: Vec3, [a, b, c]: [Vec3; 3], colour: Colour) {
        let out = (b - a).cross(c - a).dot((a + b + c) / 3. - inside) >= 0.;
        let (b, c) = if out { (b, c) } else { (c, b) };
        tri(&mut self.mesh, a, b, c, colour);
    }
    pub fn quad(&mut self, inside: Vec3, [a, b, c, d]: [Vec3; 4], colour: Colour) {
        self.face(inside, [a, b, c], colour);
        self.face(inside, [a, c, d], colour);
    }
    /// A flat patch that is seen from both sides.
    pub fn sheet(&mut self, [a, b, c, d]: [Vec3; 4], colour: Colour) {
        let lift = (b - a).cross(c - a).normalize_or_zero() * 0.004;
        for s in [1., -1.] {
            self.quad(
                (a + b + c + d) * 0.25 - lift * s,
                [a, b, c, d].map(|p| p + lift * s),
                colour,
            );
        }
    }
    /// A box with its long faces turned by `yaw`.
    pub fn block(&mut self, mid: Vec3, size: Vec3, yaw: f32, colour: Colour) {
        self.taper(mid, size, size.x, size.z, yaw, colour);
    }
    /// A box whose top is `x` by `z`, with explicit PBR material, UVs, vertical corner AO,
    /// and automatic grid subdivision on faces wider/taller than 1.6 m so curved Panini
    /// wide-angle lens projection never bows a wall forward across recessed windows.
    pub fn taper(&mut self, mid: Vec3, size: Vec3, x: f32, z: f32, yaw: f32, colour: Colour) {
        let turn = spin(yaw);
        let half = size * 0.5;
        let mat = mat_for(colour);
        let at = |sx: f32, y: f32, sz: f32| {
            let (w, d) = if y > 0. {
                (x * 0.5, z * 0.5)
            } else {
                (half.x, half.z)
            };
            mid + turn * v(sx * w, y * half.y, sz * d)
        };
        let ring = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
        let uv_scale = 0.45;
        let low_ao = if mat == PropMat::Snow { 0.92 } else { 0.78 };
        let max_seg = 1.6_f32;
        for i in 0..4 {
            let ((a, b), (c, d)) = (ring[i], ring[(i + 1) % 4]);
            let p0 = at(a, -1., b);
            let p1 = at(c, -1., d);
            let p2 = at(c, 1., d);
            let p3 = at(a, 1., b);
            let w_len = p0.distance(p1).max(p3.distance(p2));
            let h_len = size.y.abs();
            let nx = ((w_len / max_seg).ceil() as usize).clamp(1, 12);
            let ny = ((h_len / max_seg).ceil() as usize).clamp(1, 8);
            let span_w = p0.distance(p1) * uv_scale;
            let span_h = size.y * uv_scale;
            let bilerp = |u: f32, v_t: f32| {
                let bot = p0.lerp(p1, u);
                let top = p3.lerp(p2, u);
                bot.lerp(top, v_t)
            };
            for iy in 0..ny {
                let v0 = iy as f32 / ny as f32;
                let v1 = (iy + 1) as f32 / ny as f32;
                let ao0 = low_ao + (1.0 - low_ao) * v0;
                let ao1 = low_ao + (1.0 - low_ao) * v1;
                for ix in 0..nx {
                    let u0 = ix as f32 / nx as f32;
                    let u1 = (ix + 1) as f32 / nx as f32;
                    let q0 = bilerp(u0, v0);
                    let q1 = bilerp(u1, v0);
                    let q2 = bilerp(u1, v1);
                    let q3 = bilerp(u0, v1);
                    self.face_mat(
                        mid,
                        [q0, q1, q2],
                        [
                            [u0 * span_w, v0 * span_h],
                            [u1 * span_w, v0 * span_h],
                            [u1 * span_w, v1 * span_h],
                        ],
                        colour,
                        [ao0, ao0, ao1],
                        [0.; 3],
                        mat,
                        0.,
                    );
                    self.face_mat(
                        mid,
                        [q0, q2, q3],
                        [
                            [u0 * span_w, v0 * span_h],
                            [u1 * span_w, v1 * span_h],
                            [u0 * span_w, v1 * span_h],
                        ],
                        colour,
                        [ao0, ao1, ao1],
                        [0.; 3],
                        mat,
                        0.,
                    );
                }
            }
        }
        for y in [-1., 1.] {
            let pts = ring.map(|(a, b)| at(a, y, b));
            let ao = if y > 0. { 1.0 } else { 0.72 };
            let nx = ((size.x.max(x) / max_seg).ceil() as usize).clamp(1, 12);
            let nz = ((size.z.max(z) / max_seg).ceil() as usize).clamp(1, 12);
            let uw = size.x * uv_scale;
            let vh = size.z * uv_scale;
            let bilerp = |u: f32, v_t: f32| {
                let s0 = pts[0].lerp(pts[1], u);
                let s1 = pts[3].lerp(pts[2], u);
                s0.lerp(s1, v_t)
            };
            for iz in 0..nz {
                let v0 = iz as f32 / nz as f32;
                let v1 = (iz + 1) as f32 / nz as f32;
                for ix in 0..nx {
                    let u0 = ix as f32 / nx as f32;
                    let u1 = (ix + 1) as f32 / nx as f32;
                    let q0 = bilerp(u0, v0);
                    let q1 = bilerp(u1, v0);
                    let q2 = bilerp(u1, v1);
                    let q3 = bilerp(u0, v1);
                    self.face_mat(
                        mid,
                        [q0, q1, q2],
                        [[u0 * uw, v0 * vh], [u1 * uw, v0 * vh], [u1 * uw, v1 * vh]],
                        colour,
                        [ao; 3],
                        [0.; 3],
                        mat,
                        0.,
                    );
                    self.face_mat(
                        mid,
                        [q0, q2, q3],
                        [[u0 * uw, v0 * vh], [u1 * uw, v1 * vh], [u0 * uw, v1 * vh]],
                        colour,
                        [ao; 3],
                        [0.; 3],
                        mat,
                        0.,
                    );
                }
            }
        }
    }
    /// A straight bar with `n` sides from `a` to `b`, thinning from `r` to `s`.
    /// Long bars (> 2.0 m) are segmented lengthwise so curved lens projection stays true.
    pub fn bar(&mut self, a: Vec3, b: Vec3, r: f32, s: f32, n: usize, colour: Colour) {
        let len = (b - a).length();
        let axis = (b - a).normalize_or(Vec3::Y);
        let side = axis.any_orthonormal_vector();
        let up = axis.cross(side);
        let ring = |p: Vec3, rad: f32, i: usize| {
            let t = (i as f32 + 0.5) * std::f32::consts::TAU / n as f32;
            p + (side * t.cos() + up * t.sin()) * rad
        };
        let segs = ((len / 2.0).ceil() as usize).clamp(1, 8);
        for seg in 0..segs {
            let t0 = seg as f32 / segs as f32;
            let t1 = (seg + 1) as f32 / segs as f32;
            let pa = a.lerp(b, t0);
            let pb = a.lerp(b, t1);
            let ra = r + (s - r) * t0;
            let rb = r + (s - r) * t1;
            let mid = (pa + pb) * 0.5;
            for i in 0..n {
                let (p, q) = (ring(pa, ra, i), ring(pa, ra, i + 1));
                let (o, m) = (ring(pb, rb, i), ring(pb, rb, i + 1));
                if rb > 0. {
                    self.quad(mid, [p, q, m, o], colour);
                    if seg + 1 == segs {
                        self.face(mid, [o, m, pb], colour);
                    }
                } else {
                    self.face(mid, [p, q, pb], colour);
                }
                if seg == 0 {
                    self.face(mid, [q, p, pa], colour);
                }
            }
        }
    }
    /// Smooth tapered bark/wood cylinder with cylindrical UVs and explicit PBR material & flex.
    #[allow(clippy::too_many_arguments)]
    pub fn smooth_bar(
        &mut self,
        a: Vec3,
        b: Vec3,
        r: f32,
        s: f32,
        n: usize,
        colour: Colour,
        mat: PropMat,
        flex: [f32; 2],
    ) {
        let axis = (b - a).normalize_or(Vec3::Y);
        let side = axis.any_orthonormal_vector();
        let up = axis.cross(side);
        let len = (b - a).length().max(0.05);
        let ring_dir = |i: usize| {
            let t = i as f32 * std::f32::consts::TAU / n as f32;
            side * t.cos() + up * t.sin()
        };
        for i in 0..n {
            let d0 = ring_dir(i);
            let d1 = ring_dir(i + 1);
            let p0 = a + d0 * r;
            let p1 = a + d1 * r;
            let q0 = b + d0 * s;
            let q1 = b + d1 * s;
            let u0 = i as f32 / n as f32 * 2.0;
            let u1 = (i + 1) as f32 / n as f32 * 2.0;
            let v1 = len * 2.0;
            if s > 0. {
                tri_ext(
                    &mut self.mesh,
                    [p0, p1, q1],
                    [d0, d1, d1],
                    [[u0, 0.0], [u1, 0.0], [u1, v1]],
                    colour,
                    [0.78, 0.78, 0.94],
                    [flex[0], flex[0], flex[1]],
                    mat,
                    0.0,
                );
                tri_ext(
                    &mut self.mesh,
                    [p0, q1, q0],
                    [d0, d1, d0],
                    [[u0, 0.0], [u1, v1], [u0, v1]],
                    colour,
                    [0.78, 0.94, 0.94],
                    [flex[0], flex[1], flex[1]],
                    mat,
                    0.0,
                );
            } else {
                tri_ext(
                    &mut self.mesh,
                    [p0, p1, b],
                    [d0, d1, axis],
                    [[u0, 0.0], [u1, 0.0], [0.5 * (u0 + u1), v1]],
                    colour,
                    [0.82, 0.82, 1.0],
                    [flex[0], flex[0], flex[1]],
                    mat,
                    0.0,
                );
            }
        }
    }
    /// Alpha-tested foliage spray card (layers 0=spruce, 1=pine, 2=bare, 3=birch twigs).
    #[allow(clippy::too_many_arguments)]
    pub fn foliage_card(
        &mut self,
        root: Vec3,
        tip: Vec3,
        half_width: f32,
        roll: f32,
        colour: Colour,
        layer: f32,
        flex: [f32; 2],
    ) {
        let span = tip - root;
        let len = span.length();
        if len < 1e-4 {
            return;
        }
        let dir = span / len;
        let base_side = dir.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = base_side.cross(dir).normalize_or(Vec3::Y);
        let (sr, cr) = roll.sin_cos();
        let side = (base_side * cr + up * sr).normalize_or(base_side);
        let normal = side.cross(dir).normalize_or(Vec3::Y);
        let a = root - side * (half_width * 0.7);
        let b = root + side * (half_width * 0.7);
        let c = tip + side * half_width;
        let d = tip - side * half_width;
        tri_ext(
            &mut self.mesh,
            [a, b, c],
            [normal; 3],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            colour,
            [0.62, 0.62, 1.0],
            [flex[0], flex[0], flex[1]],
            PropMat::Foliage,
            layer,
        );
        tri_ext(
            &mut self.mesh,
            [a, c, d],
            [normal; 3],
            [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            colour,
            [0.62, 1.0, 1.0],
            [flex[0], flex[1], flex[1]],
            PropMat::Foliage,
            layer,
        );
    }
    /// Smooth organic snow pillow or foliage cushion (subdivided sphere with soft lumpy
    /// contour and smooth vertex normals — no sharp low-poly origami facets).
    pub fn blob(&mut self, mid: Vec3, size: Vec3, top: Colour, low: Colour) {
        let (unit_verts, tris) = match self.blob {
            8 => octahedron(),
            20 => icosahedron(),
            _ => subdivided_sphere(1),
        };
        let p1 = self.range(0.0, std::f32::consts::TAU);
        let p2 = self.range(0.0, std::f32::consts::TAU);
        let mut pts = Vec::with_capacity(unit_verts.len());
        let mut aos = Vec::with_capacity(unit_verts.len());
        for &d in &unit_verts {
            let lump = 1.0
                + 0.11 * (d.x * 3.1 + d.z * 2.4 + p1).sin()
                + 0.08 * (d.z * 3.7 - d.y * 2.1 + p2).cos();
            // Flatten underside gently so snow pillows sit naturally on limbs & ground.
            let y_warp = if d.y < 0.0 { d.y * 0.68 } else { d.y * 1.05 };
            let local = Vec3::new(d.x * lump, y_warp * lump, d.z * lump) * size;
            pts.push(mid + local);
            aos.push((0.68 + 0.32 * (d.y * 0.5 + 0.5)).clamp(0.58, 1.0));
        }
        let mut smooth_n = vec![Vec3::ZERO; pts.len()];
        for &[ia, ib, ic] in &tris {
            let fn_raw = (pts[ib] - pts[ia]).cross(pts[ic] - pts[ia]);
            smooth_n[ia] += fn_raw;
            smooth_n[ib] += fn_raw;
            smooth_n[ic] += fn_raw;
        }
        for n in &mut smooth_n {
            *n = n.normalize_or(Vec3::Y);
        }
        for &[ia, ib, ic] in &tris {
            let avg_y = (unit_verts[ia].y + unit_verts[ib].y + unit_verts[ic].y) / 3.0;
            let colour = if avg_y < -0.18 { low } else { top };
            let mat = mat_for(colour);
            tri_ext(
                &mut self.mesh,
                [pts[ia], pts[ib], pts[ic]],
                [smooth_n[ia], smooth_n[ib], smooth_n[ic]],
                [[0.0, 0.0]; 3],
                colour,
                [aos[ia], aos[ib], aos[ic]],
                [0.0; 3],
                mat,
                0.0,
            );
        }
    }
    /// Snow as one surface without edges through `points`. `rim` tells which of them lie at
    /// its foot, where less light comes.
    pub fn snow(&mut self, points: &[Vec3], tris: &[[usize; 3]], rim: impl Fn(usize) -> bool) {
        let mut normals = vec![Vec3::ZERO; points.len()];
        for t in tris {
            let [a, b, c] = t.map(|i| points[i]);
            for i in *t {
                normals[i] += (b - a).cross(c - a);
            }
        }
        for t in tris {
            tri_ext(
                &mut self.mesh,
                t.map(|i| points[i]),
                t.map(|i| normals[i].normalize_or(Vec3::Y)),
                [[0.; 2]; 3],
                SNOW,
                t.map(|i| if rim(i) { 0.8 } else { 1. }),
                [0.; 3],
                PropMat::Snow,
                0.,
            );
        }
    }
    /// The snow on top of a rock, `thick` deep: the faces `tris` of the rock, cut finer
    /// `cuts` times, with their corners worn round and their rim let into the stone.
    fn cap(&mut self, points: &[Vec3], mut tris: Vec<[usize; 3]>, cuts: usize, thick: f32) {
        let mut points = points.to_vec();
        for _ in 0..cuts {
            tris = halved(&mut points, tris, |a, b| (a + b) * 0.5);
        }
        let mut edges = std::collections::BTreeMap::<(usize, usize), usize>::new();
        for [a, b, c] in &tris {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edges.entry((*a.min(b), *a.max(b))).or_default() += 1;
            }
        }
        // How many steps from the rim each point is.
        let mut steps = vec![usize::MAX; points.len()];
        for (&(a, b), _) in edges.iter().filter(|e| *e.1 == 1) {
            (steps[a], steps[b]) = (0, 0);
        }
        for step in 1..=3 {
            for &(a, b) in edges.keys() {
                for (a, b) in [(a, b), (b, a)] {
                    if steps[a] == step - 1 && steps[b] > step {
                        steps[b] = step;
                    }
                }
            }
        }
        for _ in 0..8 {
            let mut sums = vec![(Vec3::ZERO, 0.); points.len()];
            for (&(a, b), &faces) in &edges {
                // The rim is worn along itself, or it would creep in.
                for (a, b) in [(a, b), (b, a)] {
                    if steps[a] > 0 || faces == 1 {
                        sums[a].0 += points[b];
                        sums[a].1 += 1.;
                    }
                }
            }
            for (p, (sum, n)) in points.iter_mut().zip(sums) {
                if n > 0. {
                    *p = p.lerp(sum / n, 0.5);
                }
            }
        }
        for (p, &step) in points.iter_mut().zip(&steps) {
            p.y += thick * [-0.4, 0.55, 0.9, 1.][step.min(3)];
        }
        self.snow(&points, &tris, |i| steps[i] == 0);
    }
    /// A block broken out of rock: a box, turned by `pose`, with `cuts` corners
    /// split off. Snow lies on what faces up. `taper` narrows it upwards.
    pub fn chunk(
        &mut self,
        mid: Vec3,
        half: Vec3,
        pose: Mat3,
        cuts: usize,
        taper: f32,
        stone: &dyn Fn(f32) -> Colour,
        snow: Colour,
    ) {
        let corner = |i: usize| {
            let s = |bit: usize| if i >> bit & 1 == 1 { 1. } else { -1. };
            v(s(0), s(1), s(2))
        };
        let mut faces: Vec<Vec<Vec3>> = [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ]
        .iter()
        .map(|f| f.iter().map(|&i| corner(i)).collect())
        .collect();
        for i in 0..cuts {
            // Work round the block, now higher and now lower.
            let turn = (i as f32 + self.range(-0.35, 0.35)) * 2.4;
            let rise = self.range(-0.15, 0.75) + if i % 4 == 3 { 0.9 } else { 0. };
            let normal = v(turn.cos(), rise, turn.sin()).normalize();
            let reach = self.range(0.86, 1.08);
            split(&mut faces, normal, reach);
        }
        let place = |p: Vec3| {
            let narrow = 1. - taper * (p.y * 0.5 + 0.5);
            mid + pose * (p * half * v(narrow, 1., narrow))
        };
        for face in faces.iter().filter(|f| f.len() > 2) {
            let points: Vec<_> = face.iter().map(|&p| place(p)).collect();
            let up = (points[1] - points[0])
                .cross(points[2] - points[0])
                .normalize_or(Vec3::Y);
            let paint = if up.y.abs() > 0.64 && points[0].y > mid.y {
                snow
            } else {
                stone(self.range(0., 1.))
            };
            for k in 1..points.len() - 1 {
                self.face(mid, [points[0], points[k], points[k + 1]], paint);
            }
        }
    }
    /// Sculpted concave geological rock or glacial ice formation with Voronoi fracture
    /// planes, dipping bedding strata, creased+smooth normals, baked cavity AO, and
    /// upward-facing snow ledges.
    #[allow(clippy::too_many_arguments)]
    pub fn sculpted_rock(
        &mut self,
        mid: Vec3,
        half: Vec3,
        pose: Mat3,
        subdiv: usize,
        taper: f32,
        stone: &dyn Fn(f32) -> Colour,
        snow: Colour,
        is_ice: bool,
    ) {
        let (unit_verts, tris) = subdivided_sphere(subdiv);
        // Deterministic fracture plane directions and ridge seeds per rock block.
        let mut planes = Vec::with_capacity(8);
        for _ in 0..8 {
            let a = self.range(0.0, std::f32::consts::TAU);
            let y = self.range(-0.45, 0.85);
            let dir = Vec3::new(a.cos(), y, a.sin()).normalize();
            let offset = self.range(0.76, 1.02);
            planes.push((dir, offset));
        }
        let phase_a = self.range(0.0, std::f32::consts::TAU);
        let phase_b = self.range(0.0, std::f32::consts::TAU);
        let strata_freq = if is_ice { 4.2 } else { 6.5 };

        let mut positions = Vec::with_capacity(unit_verts.len());
        let mut aos = Vec::with_capacity(unit_verts.len());
        let mut grains = Vec::with_capacity(unit_verts.len());
        for &d in &unit_verts {
            // Angular Voronoi-like fracture facets + concave crevices where planes meet.
            let mut r = 1.0f32;
            let mut min_gap = 1.0f32;
            for &(n, off) in &planes {
                let proj = d.dot(n);
                if proj > 0.25 {
                    let clip = off / proj;
                    if clip < r {
                        min_gap = min_gap.min((r - clip).abs());
                        r = clip;
                    } else {
                        min_gap = min_gap.min((clip - r).abs());
                    }
                }
            }
            r = r.clamp(0.64, 1.08);
            // Geological bedding strata & vertical joint grooves create genuine concave ledges.
            let bed = (d.y * strata_freq + d.x * 1.4 + phase_a).sin();
            let joint = (d.x * 4.7 - d.z * 3.9 + phase_b).sin();
            let crevice = if is_ice {
                -0.065 * bed.abs() + 0.045 * joint
            } else {
                -0.095 * (1.0 - bed.abs()).powi(2) - 0.055 * (1.0 - joint.abs()).powi(2)
            };
            let rr = (r + crevice).clamp(0.56, 1.12);
            let narrow = 1.0 - taper * (d.y * 0.5 + 0.5);
            // Grounded bedrock skirt: below the waist (d.y < 0), flare slightly outward into
            // the slope and close on a flat sole at local y = -half.y so crags anchor cleanly
            // into steep mountain faces and never float/undercut above the snow.
            let local = if d.y >= 0.0 {
                Vec3::new(d.x * rr * narrow, d.y * rr, d.z * rr * narrow) * half
            } else {
                let horiz = d.x.hypot(d.z);
                let sole = d.y < -0.78;
                let (hx, hz) = if sole || horiz < 1e-4 {
                    (d.x * rr, d.z * rr)
                } else {
                    let keep = (horiz.max(0.88 + 0.10 * (-d.y)) / horiz).min(1.85);
                    (d.x * keep * rr, d.z * keep * rr)
                };
                let ly = if sole { -1.0 } else { (d.y / 0.78).max(-1.0) };
                Vec3::new(hx * narrow, ly, hz * narrow) * half
            };
            let world = mid + pose * local;
            positions.push(world);
            // Recessed crevices and ground bases get darker baked cavity AO.
            let base_ao = ((d.y + 0.85) / 1.4).clamp(0.50, 1.0);
            let ridge_ao =
                (0.55 + 0.45 * ((rr - 0.62) / 0.42).clamp(0.0, 1.0) + 0.15 * min_gap.min(0.4))
                    .clamp(0.45, 1.0);
            aos.push((base_ao * ridge_ao).clamp(0.42, 1.0));
            grains.push((0.5 + 0.32 * bed + 0.18 * joint).clamp(0.0, 1.0));
        }

        // Accumulate smooth vertex normals, then blend with crisp face normals for geological sharpness.
        let mut smooth_n = vec![Vec3::ZERO; positions.len()];
        for &[ia, ib, ic] in &tris {
            let fn_raw = (positions[ib] - positions[ia]).cross(positions[ic] - positions[ia]);
            smooth_n[ia] += fn_raw;
            smooth_n[ib] += fn_raw;
            smooth_n[ic] += fn_raw;
        }
        for n in &mut smooth_n {
            *n = n.normalize_or(Vec3::Y);
        }

        let base_mat = if is_ice { PropMat::Ice } else { PropMat::Stone };
        // Close by, the snow is a layer of its own on the bare stone.
        let capped = self.blob == 80 && snow == SNOW;
        let mut cap = Vec::new();
        let mut rim = vec![false; positions.len()];
        let start = self.mesh.vertices.len();
        for &[ia, ib, ic] in &tris {
            let pa = positions[ia];
            let pb = positions[ib];
            let pc = positions[ic];
            let fn_unit = (pb - pa).cross(pc - pa).normalize_or(Vec3::Y);
            let avg_y = (pa.y + pb.y + pc.y) / 3.0;
            let is_snow_ledge = fn_unit.y > 0.58 && avg_y > mid.y;
            let g = (grains[ia] + grains[ib] + grains[ic]) / 3.0;
            if is_snow_ledge {
                for i in [ia, ib, ic] {
                    rim[i] = true;
                }
            }
            if capped && is_snow_ledge {
                cap.push([ia, ib, ic]);
            }
            let (colour, mat) = if is_snow_ledge && !capped {
                (
                    snow,
                    if snow == SNOW {
                        PropMat::Snow
                    } else {
                        base_mat
                    },
                )
            } else {
                (stone(g), base_mat)
            };
            let blend = if is_ice { 0.40 } else { 0.22 };
            let na = (smooth_n[ia] * blend + fn_unit * (1.0 - blend)).normalize_or(fn_unit);
            let nb = (smooth_n[ib] * blend + fn_unit * (1.0 - blend)).normalize_or(fn_unit);
            let nc = (smooth_n[ic] * blend + fn_unit * (1.0 - blend)).normalize_or(fn_unit);
            tri_ext(
                &mut self.mesh,
                [pa, pb, pc],
                [na, nb, nc],
                [[0.0, 0.0]; 3],
                colour,
                [aos[ia], aos[ib], aos[ic]],
                [0.0; 3],
                mat,
                0.0,
            );
        }
        // Shared corners under the rolled edge see less of the sky.
        for (vertex, &i) in self.mesh.vertices[start..]
            .iter_mut()
            .zip(tris.iter().flatten())
        {
            if rim[i] && vertex.meta[2] == PropMat::Stone as u8 as f32 {
                vertex.meta[0] *= 0.55;
            }
        }
        if !cap.is_empty() {
            let cuts = 3_usize.saturating_sub(subdiv).clamp(1, 2);
            self.cap(&positions, cap, cuts, 0.16 * half.min_element());
        }
    }
    /// A [`Self::sculpted_rock`] rooted deep enough into the slope so its underside never hangs.
    #[allow(clippy::too_many_arguments)]
    pub fn rooted_rock(
        &mut self,
        mid: Vec3,
        half: Vec3,
        pose: Mat3,
        subdiv: usize,
        taper: f32,
        stone: &dyn Fn(f32) -> Colour,
        snow: Colour,
        is_ice: bool,
    ) {
        let up = pose.y_axis;
        let edge = (half.x * pose.x_axis.y.abs() + half.z * pose.z_axis.y.abs()) * 1.25;
        let under = mid.y - half.y * up.y + edge;
        let more = ((under + 0.08) / up.y).max(0.) * 0.6;
        let half = half + Vec3::Y * more;
        self.sculpted_rock(
            mid - up * more,
            half,
            pose,
            subdiv,
            taper,
            stone,
            snow,
            is_ice,
        );
    }
    /// A [`Self::chunk`] that goes on along its own beds until its whole underside
    /// is in the ground, so that the snow may fall away under it.
    pub fn rooted(
        &mut self,
        mid: Vec3,
        half: Vec3,
        pose: Mat3,
        cuts: usize,
        taper: f32,
        stone: &dyn Fn(f32) -> Colour,
        snow: Colour,
    ) {
        let up = pose.y_axis;
        let edge = half.x * pose.x_axis.y.abs() + half.z * pose.z_axis.y.abs();
        let under = mid.y - half.y * up.y + edge;
        let more = ((under + 0.03) / up.y).max(0.) * 0.5;
        let half = half + Vec3::Y * more;
        self.chunk(mid - up * more, half, pose, cuts, taper, stone, snow);
    }
    /// A pitched roof along x with thick snow pillows, alpine shingles, and hanging icicles.
    pub fn roof(&mut self, y: f32, size: Vec3, over: f32, tile: Colour, snow: f32) {
        let (x, z) = (size.x * 0.5 + over, size.z * 0.5 + over);
        let drop = size.y * over / (size.z * 0.5);
        let shell = |lift: f32, grow: f32| {
            let (x, z) = (x + grow, z + grow);
            [
                v(-x, y - drop + lift, -z),
                v(x, y - drop + lift, -z),
                v(x, y + size.y + lift, 0.),
                v(-x, y + size.y + lift, 0.),
                v(-x, y - drop + lift, z),
                v(x, y - drop + lift, z),
            ]
        };
        let tile_mat = if tile == SNOW {
            PropMat::Snow
        } else {
            PropMat::Roof
        };
        for (low, high, colour, mat, inside) in [
            (shell(0., 0.), shell(0.16, 0.), tile, tile_mat, y),
            (
                shell(0.16, -0.10),
                shell(0.16 + snow, 0.09),
                SNOW,
                PropMat::Snow,
                y + snow * 0.5,
            ),
        ] {
            let mid = v(0., inside, 0.);
            let [a, b, c, d, e, f] = high;
            let rx = x * 0.7;
            let rz = (z * z + size.y * size.y).sqrt() * 0.55;
            self.face_mat(
                mid,
                [a, b, c],
                [[0., 0.], [rx, 0.], [rx, rz]],
                colour,
                [0.92, 0.92, 1.0],
                [0.; 3],
                mat,
                0.,
            );
            self.face_mat(
                mid,
                [a, c, d],
                [[0., 0.], [rx, rz], [0., rz]],
                colour,
                [0.92, 1.0, 1.0],
                [0.; 3],
                mat,
                0.,
            );
            self.face_mat(
                mid,
                [d, c, f],
                [[0., rz], [rx, rz], [rx, 0.]],
                colour,
                [1.0, 1.0, 0.92],
                [0.; 3],
                mat,
                0.,
            );
            self.face_mat(
                mid,
                [d, f, e],
                [[0., rz], [rx, 0.], [0., 0.]],
                colour,
                [1.0, 0.92, 0.92],
                [0.; 3],
                mat,
                0.,
            );
            for (i, j) in [(0, 1), (5, 4), (1, 2), (2, 5), (4, 3), (3, 0)] {
                self.face_mat(
                    mid,
                    [low[i], low[j], high[j]],
                    [[0., 0.], [rx * 0.4, 0.], [rx * 0.4, 0.4]],
                    colour,
                    [0.78, 0.78, 0.96],
                    [0.; 3],
                    mat,
                    0.,
                );
                self.face_mat(
                    mid,
                    [low[i], high[j], high[i]],
                    [[0., 0.], [rx * 0.4, 0.4], [0., 0.4]],
                    colour,
                    [0.78, 0.96, 0.96],
                    [0.; 3],
                    mat,
                    0.,
                );
            }
            let [a, b, c, d, e, f] = low;
            self.face_mat(
                v(0., y + 9., 0.),
                [a, b, c],
                [[0., 0.], [rx, 0.], [rx, rz]],
                tile,
                [0.62; 3],
                [0.; 3],
                tile_mat,
                0.,
            );
            self.face_mat(
                v(0., y + 9., 0.),
                [a, c, d],
                [[0., 0.], [rx, rz], [0., rz]],
                tile,
                [0.62; 3],
                [0.; 3],
                tile_mat,
                0.,
            );
            self.face_mat(
                v(0., y + 9., 0.),
                [d, c, f],
                [[0., rz], [rx, rz], [rx, 0.]],
                tile,
                [0.62; 3],
                [0.; 3],
                tile_mat,
                0.,
            );
            self.face_mat(
                v(0., y + 9., 0.),
                [d, f, e],
                [[0., rz], [rx, 0.], [0., 0.]],
                tile,
                [0.62; 3],
                [0.; 3],
                tile_mat,
                0.,
            );
        }
        // Hanging glacial icicles along the eaves (high off the ground).
        let eave_y = y - drop + 0.04;
        if eave_y > 1.2 {
            let icicle = [0.58, 0.86, 0.98, 0.08];
            let count = ((x * 2.0) / 1.15).round().clamp(3.0, 12.0) as usize;
            for side_z in [-z + 0.04, z - 0.04] {
                for i in 0..count {
                    let t = (i as f32 + 0.5) / count as f32;
                    let ix = -x + 0.35 + (2.0 * x - 0.7) * t + self.range(-0.18, 0.18);
                    let len = self.range(0.24, 0.58);
                    let r = self.range(0.025, 0.045);
                    self.smooth_bar(
                        v(ix, eave_y + 0.08, side_z),
                        v(ix, eave_y - len, side_z),
                        r,
                        0.0,
                        5,
                        icicle,
                        PropMat::Ice,
                        [0.0, 0.0],
                    );
                }
            }
        }
    }
    /// Smooth surface of revolution around the Y axis through `center`.
    /// Each `profile` entry is `(y, radius, ao)` ordered from top to bottom (or bottom to top).
    /// Set `inward = true` for hollow interior cavities (flips normals & winding inward).
    #[allow(clippy::too_many_arguments)]
    pub fn lathe(
        &mut self,
        center: Vec3,
        profile: &[(f32, f32, f32)],
        sides: usize,
        colour: Colour,
        mat: PropMat,
        inward: bool,
    ) {
        if profile.len() < 2 || sides < 3 {
            return;
        }
        // Compute smooth 2D outward profile normals `(nr, ny)` per station.
        let mut pn = Vec::with_capacity(profile.len());
        let flip = if inward { -1.0f32 } else { 1.0 };
        for i in 0..profile.len() {
            let (y0, r0, _) = profile[i.saturating_sub(1)];
            let (y1, r1, _) = profile[(i + 1).min(profile.len() - 1)];
            let dr = r1 - r0;
            let dy = y1 - y0;
            // For top-to-bottom profiles (`dy < 0`), outward normal is `(-dy, dr)`.
            let raw = glam::Vec2::new(-dy, dr) * flip;
            let n2 = if raw.length_squared() > 1e-8 {
                raw.normalize()
            } else {
                glam::Vec2::new(flip, 0.0)
            };
            pn.push(n2);
        }
        let mut arc = vec![0.0f32; profile.len()];
        for i in 1..profile.len() {
            arc[i] = arc[i - 1]
                + (profile[i].0 - profile[i - 1].0).hypot(profile[i].1 - profile[i - 1].1);
        }
        let ring = |i: usize, k: usize| -> (Vec3, Vec3, [f32; 2], f32) {
            let ang = k as f32 * std::f32::consts::TAU / sides as f32;
            let (ca, sa) = (ang.cos(), ang.sin());
            let (y, r, ao) = profile[i];
            let p = center + v(ca * r, y, sa * r);
            let n2 = pn[i];
            let n = v(ca * n2.x, n2.y, sa * n2.x).normalize_or(Vec3::Y);
            (p, n, [k as f32 / sides as f32 * 2.0, arc[i] * 1.2], ao)
        };
        for i in 0..profile.len() - 1 {
            for k in 0..sides {
                let a0 = ring(i, k);
                let a1 = ring(i, k + 1);
                let b0 = ring(i + 1, k);
                let b1 = ring(i + 1, k + 1);
                let tris = if inward {
                    [[a0, a1, b1], [a0, b1, b0]]
                } else {
                    [[a0, b1, a1], [a0, b0, b1]]
                };
                for t in tris {
                    let area2 = (t[1].0 - t[0].0).cross(t[2].0 - t[0].0).length_squared();
                    if area2 < 1e-10 {
                        continue;
                    }
                    tri_ext(
                        &mut self.mesh,
                        [t[0].0, t[1].0, t[2].0],
                        [t[0].1, t[1].1, t[2].1],
                        [t[0].2, t[1].2, t[2].2],
                        colour,
                        [t[0].3, t[1].3, t[2].3],
                        [0.0; 3],
                        mat,
                        0.0,
                    );
                }
            }
        }
    }
    /// Single alpine dressed-stone hearth chimney with metal flashing collar, stepped
    /// stone stack, corbeled crown, open flue piers, slate rain hood and snow cap.
    pub fn chimney(&mut self, x: f32, z: f32, base_y: f32, top_y: f32, width: f32, stone: Colour) {
        let shaft_h = (top_y - base_y - 0.72).max(0.6);
        let flash_w = width + 0.24;
        self.block(v(x, base_y + 0.12, z), v(flash_w, 0.36, flash_w), 0., IRON);
        self.block(
            v(x, base_y + shaft_h * 0.5, z),
            v(width, shaft_h, width),
            0.,
            stone,
        );
        let neck_y = base_y + shaft_h + 0.16;
        let neck_w = width * 0.89;
        self.block(v(x, neck_y, z), v(neck_w, 0.36, neck_w), 0., stone);
        let crown_y = neck_y + 0.24;
        let cap_col = if stone == SNOW { SNOW } else { STONE_QUOIN };
        self.block(
            v(x, crown_y, z),
            v(width + 0.08, 0.16, width + 0.08),
            0.,
            cap_col,
        );
        let pier_off = width * 0.36;
        let pier_w = (width * 0.16).clamp(0.12, 0.22);
        let pier_y = crown_y + 0.24;
        for px in [-pier_off, pier_off] {
            for pz in [-pier_off, pier_off] {
                self.block(
                    v(x + px, pier_y, z + pz),
                    v(pier_w, 0.38, pier_w),
                    0.,
                    cap_col,
                );
            }
        }
        let hood_y = pier_y + 0.24;
        let hood_w = width + 0.16;
        self.taper(
            v(x, hood_y, z),
            v(hood_w, 0.15, hood_w),
            hood_w * 0.5,
            hood_w * 0.5,
            0.,
            if stone == SNOW { SNOW } else { ROOF_SLATE },
        );
        self.taper(
            v(x, hood_y + 0.11, z),
            v(hood_w - 0.12, 0.11, hood_w - 0.12),
            hood_w * 0.42,
            hood_w * 0.42,
            0.,
            SNOW,
        );
    }

    /// Walls `size.x` by `size.z` up to `y`, with subdivided gables under a roof along x
    /// so curved lens projection stays flush behind recessed attic windows.
    pub fn walls(&mut self, y: f32, size: Vec3, colour: Colour) {
        let low = -1.4;
        self.block(
            v(0., (y + low) * 0.5, 0.),
            v(size.x, y - low, size.z),
            0.,
            colour,
        );
        let mat = mat_for(colour);
        let uv_scale = 0.45;
        let z_half = size.z * 0.5;
        let rows = ((size.y.max(size.z) / 1.5).ceil() as usize).clamp(2, 6);
        for sx in [-0.5_f32, 0.5] {
            let x = sx * size.x;
            let mid = v(0., y, 0.);
            let pt = |t_y: f32, t_z: f32| {
                let half_z = z_half * (1.0 - t_y);
                let py = y + size.y * t_y;
                let pz = -half_z + 2.0 * half_z * t_z;
                let uv = [(pz + z_half) * uv_scale, (py - low) * uv_scale];
                let ao = 0.92 - 0.06 * t_y;
                (v(x, py, pz), uv, ao)
            };
            for r in 0..rows {
                let ty0 = r as f32 / rows as f32;
                let ty1 = (r + 1) as f32 / rows as f32;
                let cols_bot = rows - r;
                for c in 0..cols_bot {
                    let a = pt(ty0, c as f32 / cols_bot as f32);
                    let b = pt(ty0, (c + 1) as f32 / cols_bot as f32);
                    let top_cols = (cols_bot - 1).max(1);
                    let d = pt(
                        ty1,
                        if r + 1 == rows {
                            0.5
                        } else {
                            c.min(top_cols) as f32 / top_cols as f32
                        },
                    );
                    self.face_mat(
                        mid,
                        [a.0, b.0, d.0],
                        [a.1, b.1, d.1],
                        colour,
                        [a.2, b.2, d.2],
                        [0.; 3],
                        mat,
                        0.,
                    );
                    if r + 1 < rows && c + 1 < cols_bot {
                        let e = pt(ty1, (c + 1) as f32 / top_cols as f32);
                        self.face_mat(
                            mid,
                            [b.0, e.0, d.0],
                            [b.1, e.1, d.1],
                            colour,
                            [b.2, e.2, d.2],
                            [0.; 3],
                            mat,
                            0.,
                        );
                    }
                }
            }
        }
    }
    /// One face with explicit UVs, per-vertex AO, flex weight, and PBR material.
    pub fn face_mat(
        &mut self,
        inside: Vec3,
        pos: [Vec3; 3],
        uv: [[f32; 2]; 3],
        colour: Colour,
        ao: [f32; 3],
        flex: [f32; 3],
        mat: PropMat,
        extra: f32,
    ) {
        let [a, b, c] = pos;
        let out = (b - a).cross(c - a).dot((a + b + c) / 3. - inside) >= 0.;
        let (pos, uv, ao, flex) = if out {
            (pos, uv, ao, flex)
        } else {
            (
                [a, c, b],
                [uv[0], uv[2], uv[1]],
                [ao[0], ao[2], ao[1]],
                [flex[0], flex[2], flex[1]],
            )
        };
        let n = (pos[1] - pos[0])
            .cross(pos[2] - pos[0])
            .normalize_or(Vec3::Y);
        tri_ext(
            &mut self.mesh,
            pos,
            [n; 3],
            uv,
            colour,
            ao,
            flex,
            mat,
            extra,
        );
    }
    /// A window or door on a wall that looks along +z (or -z), or along x when
    /// `gable` is set. Glass panes sit deeply recessed inside a 3D architectural
    /// timber surround (lintel, jambs, sill, snow shelf, and physical 3D muntins)
    /// so they catch sunlight cleanly with zero Z-fighting or pop-in.
    pub fn pane(&mut self, at: Vec3, w: f32, h: f32, gable: bool, colour: Colour, frame: Colour) {
        self.window_ex(at, w, h, gable, colour, frame, None);
    }

    /// Deeply recessed alpine window (or solid door) with optional open timber shutters.
    #[allow(clippy::too_many_arguments)]
    pub fn window_ex(
        &mut self,
        at: Vec3,
        w: f32,
        h: f32,
        gable: bool,
        colour: Colour,
        frame: Colour,
        shutter: Option<Colour>,
    ) {
        let is_glass = colour == WINDOW || colour == GLASS;
        if !is_glass {
            let (size, rim) = if gable {
                (v(0.12, h, w), v(0.16, h + 0.24, w + 0.24))
            } else {
                (v(w, h, 0.12), v(w + 0.24, h + 0.24, 0.16))
            };
            self.block(at, rim, 0., frame);
            self.block(at, size, 0., colour);
            return;
        }
        // Outward face normal from building center (`at.x` for gable, `at.z` for front/back).
        let sign = if gable {
            if at.x >= 0. { 1.0f32 } else { -1.0 }
        } else if at.z >= 0. {
            1.0
        } else {
            -1.0
        };
        let out = if gable {
            v(sign, 0., 0.)
        } else {
            v(0., 0., sign)
        };
        let across = if gable { v(0., 0., 1.) } else { v(1., 0., 0.) };
        let up = Vec3::Y;

        let hw = w * 0.5;
        let hh = h * 0.5;
        // Build a true recessed surround: outer jambs & head lintel project +0.18..0.22 m
        // proud of `at`, while the glass sits safely recessed at +0.075 m proud of `at`
        // (far enough from the wall behind to eliminate depth-buffer Z-fighting/pop-in).
        let jamb_w = 0.12;
        let jamb_d = 0.18;
        let glass_off = 0.078;
        let mut box_at = |c: Vec3, along_w: f32, along_h: f32, along_d: f32, col: Colour| {
            let size = if gable {
                v(along_d, along_h, along_w)
            } else {
                v(along_w, along_h, along_d)
            };
            self.block(c, size, 0., col);
        };
        // Dark recessed shadow back-plate just behind the glass so frame reveals are watertight.
        box_at(
            at + out * (glass_off - 0.025),
            w + 0.06,
            h + 0.06,
            0.04,
            BLACK,
        );
        // Left & right deep timber jamb casings.
        for side in [-1.0f32, 1.0] {
            box_at(
                at + across * (side * (hw + jamb_w * 0.5)) + out * (jamb_d * 0.5),
                jamb_w,
                h + 0.04,
                jamb_d,
                frame,
            );
        }
        // Heavy projecting head lintel with corbel overhang + subtle snow cap.
        let head_c = at + up * (hh + 0.085) + out * 0.11;
        box_at(head_c, w + jamb_w * 2.0 + 0.22, 0.16, 0.22, frame);
        if at.y + hh > 0.8 {
            box_at(
                head_c + up * 0.10 + out * 0.01,
                w + jamb_w * 2.0 + 0.16,
                0.055,
                0.19,
                SNOW,
            );
        }
        // Chunky projecting timber/stone sill + soft snow shelf.
        let sill_c = at - up * (hh + 0.075) + out * 0.125;
        box_at(sill_c, w + jamb_w * 2.0 + 0.24, 0.13, 0.25, frame);
        if sill_c.y > 0.35 {
            box_at(
                sill_c + up * 0.085 + out * 0.015,
                w + jamb_w * 2.0 + 0.16,
                0.055,
                0.20,
                SNOW,
            );
        }
        // Physical 3D timber muntin crossbars seated cleanly in front of the glass plane
        // (eliminates 1-pixel shader mullion aliasing/pop-in and catches real sunlight!).
        let muntin_c = at + out * (glass_off + 0.022);
        box_at(muntin_c, 0.052, h + 0.02, 0.044, frame);
        box_at(muntin_c, w + 0.02, 0.052, 0.044, frame);

        // Optional open alpine wooden shutters flanking the casing with horizontal battens.
        if let Some(scol) = shutter {
            let sw = (w * 0.44).clamp(0.36, 0.54);
            for side in [-1.0f32, 1.0] {
                let sc = at + across * (side * (hw + jamb_w + sw * 0.5 + 0.02)) + out * 0.085;
                box_at(sc, sw, h + 0.02, 0.055, scol);
                // Top & bottom raised timber rail battens + dark wrought-iron hinge straps.
                for ry in [-hh * 0.65, hh * 0.65] {
                    box_at(sc + up * ry + out * 0.032, sw - 0.04, 0.075, 0.025, scol);
                    box_at(
                        sc + up * ry - across * (side * sw * 0.22) + out * 0.045,
                        sw * 0.52,
                        0.032,
                        0.016,
                        IRON,
                    );
                }
            }
        }

        self.glass(at + out * glass_off, out, w, h, colour);
    }

    /// Outward-facing glass with a full interior view on each pane.
    pub fn glass(&mut self, gc: Vec3, out: Vec3, w: f32, h: f32, colour: Colour) {
        let (hw, hh) = (w * 0.5, h * 0.5);
        let up = Vec3::Y;
        let right = up.cross(out).normalize();
        let pts = [
            gc - right * hw - up * hh,
            gc + right * hw - up * hh,
            gc + right * hw + up * hh,
            gc - right * hw + up * hh,
        ];
        let uvs = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        self.face_mat(
            gc - out,
            [pts[0], pts[1], pts[2]],
            [uvs[0], uvs[1], uvs[2]],
            colour,
            [1.; 3],
            [0.; 3],
            PropMat::Window,
            0.,
        );
        self.face_mat(
            gc - out,
            [pts[0], pts[2], pts[3]],
            [uvs[0], uvs[2], uvs[3]],
            colour,
            [1.; 3],
            [0.; 3],
            PropMat::Window,
            0.,
        );
    }
}

/// Cuts a convex solid with the plane `normal . p = reach` and closes the cut.
fn split(faces: &mut Vec<Vec<Vec3>>, normal: Vec3, reach: f32) {
    let mut rim: Vec<Vec3> = vec![];
    for face in faces.iter_mut() {
        let mut kept = vec![];
        for (i, &a) in face.iter().enumerate() {
            let b = face[(i + 1) % face.len()];
            let (p, q) = (normal.dot(a) - reach, normal.dot(b) - reach);
            if p <= 0. {
                kept.push(a);
            }
            if p * q < 0. {
                let c = a.lerp(b, p / (p - q));
                kept.push(c);
                rim.push(c);
            }
        }
        *face = kept;
    }
    faces.retain(|f| f.len() > 2);
    if rim.len() < 3 {
        return;
    }
    let mid = rim.iter().sum::<Vec3>() / rim.len() as f32;
    let side = normal.any_orthonormal_vector();
    let up = normal.cross(side);
    let angle = |p: &Vec3| (*p - mid).dot(up).atan2((*p - mid).dot(side));
    rim.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    rim.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
    faces.push(rim);
}
