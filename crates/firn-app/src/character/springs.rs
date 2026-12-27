//! Springs that come out the same at any frame rate.

use glam::DVec3;
use std::ops::{Add, Div, Mul, Sub};

/// What a spring has become after a while: where it started, its speed at the start
/// and its target each count for so much. The exact solution of
/// `x'' + 2 * zeta * omega * x' + omega^2 * (x - target) = 0`, so that any `dt`
/// is stable and the frame rate makes no difference.
enum Decay {
    /// Near the critical damping: rate and what is left.
    Critical { w: f64, e: f64 },
    /// Swings: damped part of the rate, rate of the swing, sine, cosine, what is left.
    Under {
        zw: f64,
        wd: f64,
        s: f64,
        c: f64,
        e: f64,
    },
    /// Creeps: both rates and what is left of each.
    Over { r1: f64, r2: f64, e1: f64, e2: f64 },
}

/// A number or a vector.
trait Quantity:
    Copy + Add<Output = Self> + Sub<Output = Self> + Mul<f64, Output = Self> + Div<f64, Output = Self>
{
}

impl Quantity for f64 {}
impl Quantity for DVec3 {}

impl Decay {
    /// `None` when no time goes by.
    fn over(omega: f64, zeta: f64, dt: f64) -> Option<Self> {
        if dt <= 0.0 || !dt.is_finite() {
            return None;
        }
        let w = omega.max(0.1);
        let z = zeta.max(0.05);
        Some(if (z - 1.0).abs() < 1e-4 {
            let e = (-w * dt).exp();
            Self::Critical { w, e }
        } else if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            Self::Under {
                zw: z * w,
                wd,
                s,
                c,
                e,
            }
        } else {
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let (e1, e2) = ((r1 * dt).exp(), (r2 * dt).exp());
            Self::Over { r1, r2, e1, e2 }
        })
    }

    /// Place and speed `dt` later.
    fn apply<T: Quantity>(&self, pos: T, v: T, target: T, dt: f64) -> (T, T) {
        let dx = pos - target;
        match *self {
            Self::Critical { w, e } => {
                let c2 = v + dx * w;
                let x = dx + c2 * dt;
                (target + x * e, (c2 - x * w) * e)
            }
            Self::Under { zw, wd, s, c, e } => {
                let c2 = (v + dx * zw) / wd;
                (
                    target + (dx * c + c2 * s) * e,
                    ((c2 * wd - dx * zw) * c - (dx * wd + c2 * zw) * s) * e,
                )
            }
            Self::Over { r1, r2, e1, e2 } => {
                let c1 = (v - dx * r2) / (r1 - r2);
                let c2 = dx - c1;
                (target + c1 * e1 + c2 * e2, c1 * (r1 * e1) + c2 * (r2 * e2))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DampedSpring1 {
    pub pos: f64,
    pub vel: f64,
}

impl DampedSpring1 {
    pub fn new(pos: f64) -> Self {
        Self { pos, vel: 0.0 }
    }

    pub fn step(&mut self, target: f64, omega: f64, zeta: f64, dt: f64) {
        let Some(decay) = Decay::over(omega, zeta, dt) else {
            return;
        };
        (self.pos, self.vel) = decay.apply(self.pos, self.vel, target, dt);
        if !self.pos.is_finite() || !self.vel.is_finite() {
            *self = Self::new(target);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DampedSpring3 {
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
        let Some(decay) = Decay::over(omega, zeta, dt) else {
            return;
        };
        (self.pos, self.vel) = decay.apply(self.pos, self.vel, target, dt);
        // All of it, also when only one axis is lost.
        if !self.pos.is_finite() || !self.vel.is_finite() {
            *self = Self::new(target);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The formulas change over close to the critical damping, and must agree there.
    #[test]
    fn springs_are_smooth_across_the_critical_damping() {
        let run = |zeta: f64| {
            let mut one = DampedSpring1 { pos: 0.4, vel: -3. };
            let mut three = DampedSpring3 {
                pos: DVec3::new(0.4, 0., -0.4),
                vel: DVec3::new(-3., 0., 3.),
            };
            for _ in 0..24 {
                one.step(0.1, 14., zeta, 1. / 120.);
                three.step(DVec3::new(0.1, 0., -0.1), 14., zeta, 1. / 120.);
                assert_eq!(one.pos, three.pos.x);
                assert_eq!(one.vel, three.vel.x);
                assert!((three.pos.x + three.pos.z).abs() < 1e-12);
            }
            one
        };
        let at = run(1.);
        for zeta in [1. - 1.1e-4, 1. - 0.9e-4, 1. + 0.9e-4, 1. + 1.1e-4] {
            let near = run(zeta);
            assert!((near.pos - at.pos).abs() < 2e-5, "{zeta}");
            assert!((near.vel - at.vel).abs() < 4e-4, "{zeta}");
        }
    }

    #[test]
    fn a_lost_spring_comes_back_at_rest_on_its_target() {
        let mut spring = DampedSpring3::new(DVec3::new(f64::NAN, 1., 1.));
        spring.step(DVec3::Y, 10., 0.5, 0.01);
        assert_eq!((spring.pos, spring.vel), (DVec3::Y, DVec3::ZERO));
        spring.step(DVec3::X, 10., 0.5, f64::NAN);
        spring.step(DVec3::X, 10., 0.5, -1.);
        assert_eq!(spring.pos, DVec3::Y);
    }
}
