//! Scalar maths from `libm`, poses, and the project's random generator.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

pub use libm::{
    acos, asin, atan, atan2, cbrt, ceil, cos, exp, fabs, floor, fmax, fmin, hypot, log as ln, pow,
    sin, sqrt, tan, tanh,
};

pub const PI: f64 = core::f64::consts::PI;
pub const TAU: f64 = core::f64::consts::TAU;
/// Standard gravity, m/s².
pub const G: f64 = 9.81;

/// `hypot` for the small numbers of the ground. The one in `libm` rounds the sum to 32 bits
/// before the root, and is off in the last digit more often than those of the systems.
pub fn hypotf(x: f32, y: f32) -> f32 {
    let (x, y) = (f64::from(x), f64::from(y));
    sqrt(x * x + y * y) as f32
}

/// How far along each of two segments they come closest.
pub fn closest(a: [DVec3; 2], b: [DVec3; 2]) -> (f64, f64) {
    let (d, e, r) = (a[1] - a[0], b[1] - b[0], a[0] - b[0]);
    let (dd, ee, de) = (
        fmax(d.length_squared(), 1e-9),
        fmax(e.length_squared(), 1e-9),
        d.dot(e),
    );
    let (dr, er) = (d.dot(r), e.dot(r));
    let det = dd * ee - de * de;
    let s = if det > 1e-6 * dd * ee {
        ((de * er - ee * dr) / det).clamp(0., 1.)
    } else {
        0.5
    };
    let t = ((de * s + er) / ee).clamp(0., 1.);
    (((de * t - dr) / dd).clamp(0., 1.), t)
}

/// Point of a triangular face nearest a line segment. If the closest
/// projection falls outside, the minimum lies on one of the three edges.
pub fn closest_on_face(line: [DVec3; 2], [a, b, c]: [DVec3; 3]) -> DVec3 {
    let edges = [[a, b], [b, c], [c, a]];
    let n = (b - a).cross(c - a);
    let area = n.length_squared();
    if area > 1e-24 {
        let h = line.map(|p| n.dot(p - a));
        let t = if h[0] == h[1] {
            0.5
        } else {
            (h[0] / (h[0] - h[1])).clamp(0., 1.)
        };
        let point = line[0].lerp(line[1], t);
        let foot = point - n * (n.dot(point - a) / area);
        if edges
            .iter()
            .all(|&[p, q]| (q - p).cross(foot - p).dot(n) >= 0.)
        {
            return foot;
        }
    }
    let mut best = (f64::INFINITY, a);
    for edge in edges {
        let (t, u) = closest(line, edge);
        let p = edge[0].lerp(edge[1], u);
        let d = p.distance_squared(line[0].lerp(line[1], t));
        if d < best.0 {
            best = (d, p);
        }
    }
    best.1
}

#[inline]
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

#[inline]
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// 0 below `a`, 1 above `b`, smooth between.
#[inline]
pub fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Wraps an angle to `(-PI, PI]`.
#[inline]
pub fn wrap_angle(a: f64) -> f64 {
    let mut a = a - floor(a / TAU) * TAU;
    if a > PI {
        a -= TAU;
    }
    a
}

/// Position and orientation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub p: DVec3,
    pub q: DQuat,
}

impl Default for Pose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Pose {
    pub const IDENTITY: Self = Self {
        p: DVec3::ZERO,
        q: DQuat::IDENTITY,
    };

    pub fn new(p: DVec3, q: DQuat) -> Self {
        Self { p, q }
    }

    /// Body point to world point.
    #[inline]
    pub fn point(&self, local: DVec3) -> DVec3 {
        self.p + self.q * local
    }

    /// World point to body point.
    #[inline]
    pub fn inv_point(&self, world: DVec3) -> DVec3 {
        self.q.conjugate() * (world - self.p)
    }

    #[inline]
    pub fn left(&self) -> DVec3 {
        self.q * DVec3::X
    }
    #[inline]
    pub fn up(&self) -> DVec3 {
        self.q * DVec3::Y
    }
    #[inline]
    pub fn forward(&self) -> DVec3 {
        self.q * DVec3::Z
    }

    /// Interpolates for drawing.
    pub fn mix(&self, other: &Self, t: f64) -> Self {
        // Keep exact tick poses, including the last frame of a replay.
        // Even slerping a rotation with itself can renormalize it.
        if t == 0.0 {
            return *self;
        }
        if t == 1.0 {
            return *other;
        }
        Self {
            p: self.p.lerp(other.p, t),
            q: self.q.slerp(other.q, t),
        }
    }
}

/// Rotation whose forward is `forward` and whose up is as close to `up` as possible.
pub fn look_rotation(forward: DVec3, up: DVec3) -> DQuat {
    let z = forward.normalize();
    let x = up.cross(z).normalize();
    let y = z.cross(x);
    DQuat::from_mat3(&glam::DMat3::from_cols(x, y, z))
}

/// PCG32 (XSH-RR). Small, fast and the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pcg32 {
    state: u64,
    inc: u64,
}

impl Pcg32 {
    pub fn new(seed: u64, stream: u64) -> Self {
        let mut rng = Self {
            state: 0,
            inc: (stream << 1) | 1,
        };
        rng.next_u32();
        rng.state = rng.state.wrapping_add(seed);
        rng.next_u32();
        rng
    }

    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        xorshifted.rotate_right((old >> 59) as u32)
    }

    /// Uniform in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        f64::from(self.next_u32()) * (1.0 / 4_294_967_296.0)
    }

    /// Uniform in `[lo, hi)`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    /// Standard normal (Box-Muller, one value per call).
    pub fn normal(&mut self) -> f64 {
        let u = 1.0 - self.unit();
        let v = self.unit();
        sqrt(-2.0 * ln(u)) * cos(TAU * v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_rotation_matches_axes() {
        let f = DVec3::new(0.3, -0.4, 0.8).normalize();
        let pose = Pose::new(DVec3::ZERO, look_rotation(f, DVec3::Y));
        assert!((pose.forward() - f).length() < 1e-12);
        assert!(pose.up().dot(DVec3::Y) > 0.8);
        // +X is left: up cross forward.
        assert!((pose.up().cross(pose.forward()) - pose.left()).length() < 1e-12);
    }

    #[test]
    fn pcg_is_stable() {
        let mut rng = Pcg32::new(42, 54);
        assert_eq!(rng.next_u32(), 0xa15c_02b7);
        assert_eq!(rng.next_u32(), 0x7b47_f409);
    }

    #[test]
    fn a_segment_can_meet_a_rock_face_on_its_interior_edge_or_corner() {
        let tri = [DVec3::ZERO, DVec3::X, DVec3::Y];
        for (p, near) in [
            (DVec3::new(0.2, 0.4, 0.), DVec3::new(0.2, 0.4, 0.)),
            (DVec3::ONE.with_z(0.), DVec3::new(0.5, 0.5, 0.)),
            (-DVec3::X, DVec3::ZERO),
        ] {
            assert!(closest_on_face([p - DVec3::Z, p + DVec3::Z], tri).distance(near) < 1e-9);
        }
    }

    #[test]
    fn angles_wrap() {
        assert!((wrap_angle(3.0 * PI) - PI).abs() < 1e-12);
        assert!((wrap_angle(-0.5) + 0.5).abs() < 1e-12);
    }
}
