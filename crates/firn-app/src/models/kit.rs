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
pub const LAMP: Colour = [1., 0.44, 0.09, -7.];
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

/// A mesh in the making.
pub struct Kit {
    pub mesh: PropMesh,
    pub rng: Pcg32,
}
impl Kit {
    pub fn new(seed: u64) -> Self {
        Self {
            mesh: PropMesh::default(),
            rng: Pcg32::new(seed, 457),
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
    /// A box whose top is `x` by `z`.
    pub fn taper(&mut self, mid: Vec3, size: Vec3, x: f32, z: f32, yaw: f32, colour: Colour) {
        let turn = spin(yaw);
        let half = size * 0.5;
        let at = |sx: f32, y: f32, sz: f32| {
            let (w, d) = if y > 0. {
                (x * 0.5, z * 0.5)
            } else {
                (half.x, half.z)
            };
            mid + turn * v(sx * w, y * half.y, sz * d)
        };
        let ring = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
        for i in 0..4 {
            let ((a, b), (c, d)) = (ring[i], ring[(i + 1) % 4]);
            self.quad(
                mid,
                [at(a, -1., b), at(c, -1., d), at(c, 1., d), at(a, 1., b)],
                colour,
            );
        }
        for y in [-1., 1.] {
            self.quad(mid, ring.map(|(a, b)| at(a, y, b)), colour);
        }
    }
    /// A straight bar with `n` sides from `a` to `b`, thinning from `r` to `s`.
    pub fn bar(&mut self, a: Vec3, b: Vec3, r: f32, s: f32, n: usize, colour: Colour) {
        let axis = (b - a).normalize_or(Vec3::Y);
        let side = axis.any_orthonormal_vector();
        let up = axis.cross(side);
        let ring = |p: Vec3, r: f32, i: usize| {
            let t = (i as f32 + 0.5) * std::f32::consts::TAU / n as f32;
            p + (side * t.cos() + up * t.sin()) * r
        };
        let mid = (a + b) * 0.5;
        for i in 0..n {
            let (p, q) = (ring(a, r, i), ring(a, r, i + 1));
            let (o, m) = (ring(b, s, i), ring(b, s, i + 1));
            if s > 0. {
                self.quad(mid, [p, q, m, o], colour);
                self.face(mid, [o, m, b], colour);
            } else {
                self.face(mid, [p, q, b], colour);
            }
            self.face(mid, [q, p, a], colour);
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
    /// Lumpy ball, flattened by `size`.
    pub fn blob(&mut self, mid: Vec3, size: Vec3, top: Colour, low: Colour) {
        const RINGS: [(f32, f32); 4] = [(0.62, -0.62), (1., -0.05), (0.72, 0.58), (0., 1.)];
        let n = 6;
        let turn = self.range(0., 6.);
        let points: Vec<Vec<Vec3>> = RINGS
            .iter()
            .map(|&(r, y)| {
                (0..n)
                    .map(|i| {
                        let t = turn + i as f32 * std::f32::consts::TAU / n as f32 + y;
                        let k = self.range(0.84, 1.16);
                        mid + size * v(t.cos() * r * k, y * k.sqrt(), t.sin() * r * k)
                    })
                    .collect()
            })
            .collect();
        for (k, pair) in points.windows(2).enumerate() {
            let colour = if k == 0 { low } else { top };
            for i in 0..n {
                let j = (i + 1) % n;
                self.quad(
                    mid,
                    [pair[0][i], pair[0][j], pair[1][j], pair[1][i]],
                    colour,
                );
            }
        }
        let (floor, under) = (&points[0], mid - Vec3::Y * size.y * 0.7);
        for i in 0..n {
            self.face(mid, [floor[i], floor[(i + 1) % n], under], low);
        }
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
    /// A pitched roof along x with thick snow, resting on walls `size.x` by
    /// `size.z`, its ridge `size.y` above `y`.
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
        for (low, high, colour, inside) in [
            (shell(0., 0.), shell(0.16, 0.), tile, y),
            (
                shell(0.16, -0.12),
                shell(0.16 + snow, 0.06),
                SNOW,
                y + snow * 0.5,
            ),
        ] {
            let mid = v(0., inside, 0.);
            let [a, b, c, d, e, f] = high;
            self.quad(mid, [a, b, c, d], colour);
            self.quad(mid, [d, c, f, e], colour);
            for (i, j) in [(0, 1), (5, 4), (1, 2), (2, 5), (4, 3), (3, 0)] {
                self.quad(mid, [low[i], low[j], high[j], high[i]], colour);
            }
            let [a, b, c, d, e, f] = low;
            self.quad(v(0., y + 9., 0.), [a, b, c, d], tile);
            self.quad(v(0., y + 9., 0.), [d, c, f, e], tile);
        }
    }
    /// Walls `size.x` by `size.z` up to `y`, with gables under a roof along x.
    pub fn walls(&mut self, y: f32, size: Vec3, colour: Colour) {
        let low = -1.2;
        self.block(
            v(0., (y + low) * 0.5, 0.),
            v(size.x, y - low, size.z),
            0.,
            colour,
        );
        for x in [-0.5, 0.5] {
            let x = x * size.x;
            let z = size.z * 0.5;
            let mid = v(0., y, 0.);
            self.face(mid, [v(x, y, -z), v(x, y, z), v(x, y + size.y, 0.)], colour);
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
        let n = (pos[1] - pos[0]).cross(pos[2] - pos[0]).normalize_or(Vec3::Y);
        tri_ext(&mut self.mesh, pos, [n; 3], uv, colour, ao, flex, mat, extra);
    }
    /// A window or door on a wall that looks along +z (or -z), or along x when
    /// `gable` is set. Glass panes carry explicit 0..1 UVs and `PropMat::Window`
    /// for 3D parallax interior room mapping.
    pub fn pane(&mut self, at: Vec3, w: f32, h: f32, gable: bool, colour: Colour, frame: Colour) {
        let (size, rim) = if gable {
            (v(0.1, h, w), v(0.07, h + 0.22, w + 0.22))
        } else {
            (v(w, h, 0.1), v(w + 0.22, h + 0.22, 0.07))
        };
        self.block(at, rim, 0., frame);
        let is_glass = colour == WINDOW || colour == GLASS;
        if !is_glass {
            self.block(at, size, 0., colour);
            return;
        }
        let hw = w * 0.5;
        let hh = h * 0.5;
        let depth = 0.052;
        if gable {
            for s in [-1.0f32, 1.0] {
                let x = at.x + s * depth;
                let pts = [
                    v(x, at.y - hh, at.z - hw * s),
                    v(x, at.y - hh, at.z + hw * s),
                    v(x, at.y + hh, at.z + hw * s),
                    v(x, at.y + hh, at.z - hw * s),
                ];
                let uvs = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
                self.face_mat(at, [pts[0], pts[1], pts[2]], [uvs[0], uvs[1], uvs[2]], colour, [1.; 3], [0.; 3], PropMat::Window, 0.);
                self.face_mat(at, [pts[0], pts[2], pts[3]], [uvs[0], uvs[2], uvs[3]], colour, [1.; 3], [0.; 3], PropMat::Window, 0.);
            }
        } else {
            for s in [-1.0f32, 1.0] {
                let z = at.z + s * depth;
                let pts = [
                    v(at.x - hw * s, at.y - hh, z),
                    v(at.x + hw * s, at.y - hh, z),
                    v(at.x + hw * s, at.y + hh, z),
                    v(at.x - hw * s, at.y + hh, z),
                ];
                let uvs = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
                self.face_mat(at, [pts[0], pts[1], pts[2]], [uvs[0], uvs[1], uvs[2]], colour, [1.; 3], [0.; 3], PropMat::Window, 0.);
                self.face_mat(at, [pts[0], pts[2], pts[3]], [uvs[0], uvs[2], uvs[3]], colour, [1.; 3], [0.; 3], PropMat::Window, 0.);
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_box_stays_closed() {
        let mut k = Kit::new(4);
        k.chunk(
            Vec3::ZERO,
            Vec3::ONE,
            Mat3::IDENTITY,
            9,
            0.2,
            &|_| BARK,
            SNOW,
        );
        // The areas of a closed solid, as vectors, add up to nothing.
        let corners = k.mesh.vertices.as_chunks::<3>().0;
        let sum: Vec3 = corners
            .iter()
            .map(|t| {
                let [a, b, c] = t.each_ref().map(|v| Vec3::from(v.position));
                (b - a).cross(c - a)
            })
            .sum();
        assert!(corners.len() > 20);
        assert!(sum.length() < 1e-3, "{sum}");
    }
}
