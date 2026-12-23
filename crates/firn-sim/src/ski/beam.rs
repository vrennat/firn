//! One end of a ski as a bending and twisting beam clamped at the binding.
//!
//! Hermite cubic elements for bending, linear ones for twist. Each node has
//! three unknowns: deflection `w`, slope `dw/ds` and twist. Node 0 is the clamp
//! and moves with the boot.

use alloc::vec::Vec;

use super::shape::{CLAMP, SkiShape};

/// Unknowns per node.
pub const DOF: usize = 3;
/// Entries on and below the diagonal in the band.
pub const BAND: usize = 2 * DOF;
/// Most nodes per end, including the clamp. Enough for the 32-element test.
pub const MAX_NODES: usize = 17;
pub const MAX_DOF: usize = MAX_NODES * DOF;

/// Banded symmetric matrix. `m[i][j]` is row `i`, column `i - j`.
pub type Banded = [[f64; BAND]; MAX_DOF];

#[derive(Clone, Debug)]
pub struct Beam {
    /// +1 for the front half, -1 for the back.
    pub sign: f64,
    /// Elements.
    pub n: usize,
    /// Element length, m.
    pub h: f64,
    /// Elastic stiffness.
    pub stiffness: Banded,
    /// Mass at each unknown, lumped.
    pub mass: [f64; MAX_DOF],
    /// Node positions along the ski, signed.
    pub nodes: Vec<f64>,
}

/// Where a point falls in the beam, and its shape functions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Interp {
    /// First unknown of the element.
    pub at: usize,
    /// Deflection from the element's six unknowns.
    pub w: [f64; 6],
    /// Slope along `s` from the same unknowns.
    pub dw: [f64; 6],
    /// Twist.
    pub t: [f64; 6],
}

impl Interp {
    // Only the first two unknowns of each node bend. The third twists.
    #[inline]
    fn bending(&self, q: &[f64; MAX_DOF], weights: &[f64; 6]) -> f64 {
        let v = &q[self.at..self.at + 6];
        weights[0] * v[0] + weights[1] * v[1] + weights[3] * v[3] + weights[4] * v[4]
    }

    #[inline]
    pub(super) fn bend(&self, q: &[f64; MAX_DOF]) -> f64 {
        self.bending(q, &self.w)
    }

    #[inline]
    pub(super) fn slope(&self, q: &[f64; MAX_DOF]) -> f64 {
        self.bending(q, &self.dw)
    }

    #[inline]
    pub(super) fn twist(&self, q: &[f64; MAX_DOF]) -> f64 {
        self.t[2] * q[self.at + 2] + self.t[5] * q[self.at + 5]
    }
}

impl Beam {
    pub fn new(shape: &SkiShape, front: bool, n: usize) -> Self {
        let n = n.min(MAX_NODES - 1);
        let sign = if front { 1.0 } else { -1.0 };
        let end = if front { shape.tip() } else { -shape.tail() };
        let h = (end - CLAMP) / n as f64;
        let mut stiffness = [[0.0; BAND]; MAX_DOF];
        for e in 0..n {
            // Average stiffness over the element (Simpson).
            let at = |t: f64| sign * (CLAMP + (e as f64 + t) * h);
            let avg = |f: &dyn Fn(f64) -> f64| (f(at(0.0)) + 4.0 * f(at(0.5)) + f(at(1.0))) / 6.0;
            let ei = avg(&|s| shape.bend(s));
            let gj = avg(&|s| shape.twist(s));
            let b = ei / (h * h * h);
            // Slopes are along `s`, which runs backward on the tail.
            let g = h * sign;
            let k = [
                [12.0 * b, 6.0 * g * b, 0.0, -12.0 * b, 6.0 * g * b, 0.0],
                [
                    6.0 * g * b,
                    4.0 * h * h * b,
                    0.0,
                    -6.0 * g * b,
                    2.0 * h * h * b,
                    0.0,
                ],
                [0.0, 0.0, gj / h, 0.0, 0.0, -gj / h],
                [-12.0 * b, -6.0 * g * b, 0.0, 12.0 * b, -6.0 * g * b, 0.0],
                [
                    6.0 * g * b,
                    2.0 * h * h * b,
                    0.0,
                    -6.0 * g * b,
                    4.0 * h * h * b,
                    0.0,
                ],
                [0.0, 0.0, -gj / h, 0.0, 0.0, gj / h],
            ];
            for i in 0..6 {
                for j in 0..=i {
                    stiffness[e * DOF + i][i - j] += k[i][j];
                }
            }
        }
        let mut mass = [0.0; MAX_DOF];
        for i in 0..=n {
            let share = if i == 0 || i == n { 0.5 } else { 1.0 };
            let (m, roll) = shape.line_mass(sign * (CLAMP + i as f64 * h));
            mass[i * DOF] = m * h * share;
            mass[i * DOF + 1] = m * h * h * h / 78.0 * share;
            mass[i * DOF + 2] = roll * h * share;
        }
        let nodes = (0..=n).map(|i| sign * (CLAMP + i as f64 * h)).collect();
        Self {
            sign,
            n,
            h,
            stiffness,
            mass,
            nodes,
        }
    }

    pub fn dofs(&self) -> usize {
        (self.n + 1) * DOF
    }

    /// Shape functions at `s`, which must lie on this end of the ski.
    #[inline]
    pub fn interp(&self, s: f64) -> Interp {
        let u = ((s * self.sign - CLAMP) / self.h).clamp(0.0, self.n as f64);
        let e = (u as usize).min(self.n - 1);
        let t = u - e as f64;
        let (t2, t3) = (t * t, t * t * t);
        let g = self.h * self.sign;
        let ds = 1.0 / g;
        Interp {
            at: e * DOF,
            w: [
                1.0 - 3.0 * t2 + 2.0 * t3,
                (t - 2.0 * t2 + t3) * g,
                0.0,
                3.0 * t2 - 2.0 * t3,
                (t3 - t2) * g,
                0.0,
            ],
            dw: [
                (6.0 * t2 - 6.0 * t) * ds,
                1.0 - 4.0 * t + 3.0 * t2,
                0.0,
                (6.0 * t - 6.0 * t2) * ds,
                3.0 * t2 - 2.0 * t,
                0.0,
            ],
            t: [0.0, 0.0, 1.0 - t, 0.0, 0.0, t],
        }
    }
}

/// `y += m * x` for a banded symmetric matrix.
pub fn multiply(m: &Banded, n: usize, x: &[f64; MAX_DOF], y: &mut [f64; MAX_DOF]) {
    for i in 0..n {
        y[i] += m[i][0] * x[i];
        for j in 1..BAND.min(i + 1) {
            y[i] += m[i][j] * x[i - j];
            y[i - j] += m[i][j] * x[i];
        }
    }
}

/// `L D L^T` in place, skipping the first `skip` rows (the clamp).
pub fn factor(m: &mut Banded, skip: usize, n: usize) {
    for i in skip..n {
        for j in (1..BAND).rev() {
            if i < skip + j {
                continue;
            }
            let c = i - j;
            let mut v = m[i][j];
            for k in (j + 1)..BAND {
                if i >= skip + k && k - j < BAND {
                    v -= m[i][k] * m[c][k - j] * m[i - k][0];
                }
            }
            m[i][j] = v / m[c][0];
        }
        let mut d = m[i][0];
        for k in 1..BAND {
            if i >= skip + k {
                d -= m[i][k] * m[i][k] * m[i - k][0];
            }
        }
        m[i][0] = d;
    }
}

/// Solves with a matrix from [`factor`]. The plain version of [`solve_many`].
#[cfg(test)]
pub fn solve(m: &Banded, skip: usize, n: usize, x: &mut [f64; MAX_DOF]) {
    for i in skip..n {
        for k in 1..BAND {
            if i >= skip + k {
                x[i] -= m[i][k] * x[i - k];
            }
        }
    }
    for i in skip..n {
        x[i] /= m[i][0];
    }
    for i in (skip..n).rev() {
        for k in 1..BAND {
            if i >= skip + k {
                x[i - k] -= m[i][k] * x[i];
            }
        }
    }
}

/// Solves six right-hand sides at once.
pub fn solve_many(m: &Banded, skip: usize, n: usize, x: &mut [[f64; 6]; MAX_DOF]) {
    for i in skip..n {
        let mut row = x[i];
        for k in 1..BAND.min(i - skip + 1) {
            let v = m[i][k];
            for c in 0..6 {
                row[c] -= v * x[i - k][c];
            }
        }
        x[i] = row;
    }
    for i in skip..n {
        let d = 1.0 / m[i][0];
        for c in 0..6 {
            x[i][c] *= d;
        }
    }
    for i in (skip..n).rev() {
        let row = x[i];
        for k in 1..BAND.min(i - skip + 1) {
            let v = m[i][k];
            for c in 0..6 {
                x[i - k][c] -= v * row[c];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ski::SkiPreset;

    /// SPEC stage 2, "Beam": tip deflection and twist of a uniform cantilever.
    #[test]
    fn uniform_cantilever_matches_textbook() {
        let mut shape = SkiShape::preset(SkiPreset::AllMountain);
        (shape.bend_mid, shape.bend_tip, shape.bend_tail) = (120.0, 120.0, 120.0);
        (shape.twist_mid, shape.twist_end) = (80.0, 80.0);
        for front in [true, false] {
            let beam = Beam::new(&shape, front, 8);
            let n = beam.dofs();
            let len = beam.h * beam.n as f64;
            let mut m = beam.stiffness;
            factor(&mut m, DOF, n);
            let mut x = [0.0; MAX_DOF];
            x[n - 3] = 50.0;
            x[n - 1] = 5.0;
            solve(&m, DOF, n, &mut x);
            let w = 50.0 * len * len * len / (3.0 * 120.0);
            let slope = beam.sign * 50.0 * len * len / (2.0 * 120.0);
            let twist = 5.0 * len / 80.0;
            assert!((x[n - 3] / w - 1.0).abs() < 0.01);
            assert!((x[n - 2] / slope - 1.0).abs() < 0.01);
            assert!((x[n - 1] / twist - 1.0).abs() < 0.01);
            // Multiplying back returns the load.
            let mut f = [0.0; MAX_DOF];
            multiply(&beam.stiffness, n, &x, &mut f);
            assert!((f[n - 3] - 50.0).abs() < 1.0e-6);
            assert!((f[0] + 50.0).abs() < 1.0e-6, "the clamp carries the load");
        }
    }

    #[test]
    fn interpolation_reproduces_rigid_motion() {
        let shape = SkiShape::preset(SkiPreset::Carver);
        for front in [true, false] {
            let beam = Beam::new(&shape, front, 8);
            let mut q = [0.0; MAX_DOF];
            for (i, s) in beam.nodes.iter().enumerate() {
                q[i * DOF] = 0.3 - 0.2 * s;
                q[i * DOF + 1] = -0.2;
                q[i * DOF + 2] = 0.1;
            }
            let s = beam.sign * 0.537;
            let it = beam.interp(s);
            let dot = |c: &[f64; 6]| (0..6).map(|i| c[i] * q[it.at + i]).sum::<f64>();
            assert!((dot(&it.w) - (0.3 - 0.2 * s)).abs() < 1.0e-12);
            assert!((dot(&it.dw) + 0.2).abs() < 1.0e-12);
            assert!((dot(&it.t) - 0.1).abs() < 1.0e-12);
        }
    }
}
