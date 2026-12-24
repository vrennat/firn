//! Springs that come out the same at any frame rate.

use glam::DVec3;

/// Exact closed-form 1D damped harmonic oscillator:
/// `x'' + 2 * zeta * omega * x' + omega^2 * (x - target) = 0`.
///
/// Unconditionally stable and frame-rate independent for any `dt > 0`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DampedSpring1 {
    pub pos: f64,
    pub vel: f64,
}

impl DampedSpring1 {
    pub fn new(pos: f64) -> Self {
        Self { pos, vel: 0.0 }
    }

    pub fn step(&mut self, target: f64, omega: f64, zeta: f64, dt: f64) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let w = omega.max(0.1);
        let z = zeta.max(0.05);
        let dx = self.pos - target;
        let v = self.vel;

        if (z - 1.0).abs() < 1e-4 {
            let e = (-w * dt).exp();
            let c1 = dx;
            let c2 = v + dx * w;
            self.pos = target + (c1 + c2 * dt) * e;
            self.vel = (c2 - (c1 + c2 * dt) * w) * e;
        } else if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let c1 = dx;
            let c2 = (v + dx * (z * w)) / wd;
            self.pos = target + (c1 * c + c2 * s) * e;
            self.vel = ((c2 * wd - c1 * (z * w)) * c - (c1 * wd + c2 * (z * w)) * s) * e;
        } else {
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let denom = r1 - r2;
            let c1 = (v - dx * r2) / denom;
            let c2 = dx - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            self.pos = target + c1 * e1 + c2 * e2;
            self.vel = c1 * (r1 * e1) + c2 * (r2 * e2);
        }

        if !self.pos.is_finite() || !self.vel.is_finite() {
            self.pos = target;
            self.vel = 0.0;
        }
    }
}

/// Exact closed-form 3D damped harmonic oscillator.
#[derive(Clone, Copy, Debug)]
pub(super) struct DampedSpring3 {
    pub pos: DVec3,
    pub vel: DVec3,
}

impl DampedSpring3 {
    pub fn new(pos: DVec3) -> Self {
        Self {
            pos,
            vel: DVec3::ZERO,
        }
    }

    pub fn step(&mut self, target: DVec3, omega: f64, zeta: f64, dt: f64) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let w = omega.max(0.1);
        let z = zeta.max(0.05);
        let dx = self.pos - target;
        let v = self.vel;

        if (z - 1.0).abs() < 1e-4 {
            let e = (-w * dt).exp();
            let c1 = dx;
            let c2 = v + dx * w;
            let disp = (c1 + c2 * dt) * e;
            let vel = (c2 - (c1 + c2 * dt) * w) * e;
            self.pos = target + disp;
            self.vel = vel;
        } else if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let c1 = dx;
            let c2 = (v + dx * (z * w)) / wd;
            let disp = (c1 * c + c2 * s) * e;
            let vel = ((c2 * wd - c1 * (z * w)) * c - (c1 * wd + c2 * (z * w)) * s) * e;
            self.pos = target + disp;
            self.vel = vel;
        } else {
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let denom = r1 - r2;
            let c1 = (v - dx * r2) / denom;
            let c2 = dx - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            self.pos = target + c1 * e1 + c2 * e2;
            self.vel = c1 * (r1 * e1) + c2 * (r2 * e2);
        }

        if !self.pos.is_finite() || !self.vel.is_finite() {
            self.pos = target;
            self.vel = DVec3::ZERO;
        }
    }
}

pub(super) fn substep_spring(
    spring: &mut DampedSpring3,
    target: DVec3,
    omega: f64,
    zeta: f64,
    dt: f64,
) {
    const MAX_SUB_DT: f64 = 1.0 / 240.0;
    let steps = (dt / MAX_SUB_DT).ceil().clamp(1.0, 32.0) as usize;
    let h = dt / steps as f64;
    for _ in 0..steps {
        spring.step(target, omega, zeta, h);
    }
}
