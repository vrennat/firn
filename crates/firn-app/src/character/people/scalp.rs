//! The top of a head as distances from its middle, so that hair and hats can be laid
//! on it: a place for every direction, however far from it.

use super::body::Form;
use super::head::{self, COLS};
use super::traits::Traits;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const AROUND: usize = 72;
const UP: usize = 44;
/// The lowest direction, rad.
const LOW: f32 = -1.05;
/// Middle of the skull, mm.
pub const MIDDLE: Vec3 = Vec3::new(0., 94., -4.);

/// In mm on the head, as `head.rs`.
pub struct Scalp(Vec<f32>);

impl Scalp {
    pub fn new(form: &Form) -> Self {
        // Keep the same scalp and drape as the original haircut. Edits to
        // the cheeks and jaw must not move the roots near the ears.
        let skull = Traits::new(form.features, form.woman, form.girth);
        // Level lines from under the ears to the top.
        const LEVELS: usize = 30;
        let rings: Vec<Vec<Vec3>> = (0..LEVELS)
            .map(|j| {
                let t = j as f32 / (LEVELS - 1) as f32;
                (0..=COLS)
                    .map(|k| {
                        let k = k % COLS;
                        let on = if t < 0.72 {
                            head::place(&skull, k, -20. + 190. * t / 0.72)
                        } else {
                            // Over the top.
                            let q = 1. - (t - 0.72) / 0.28 * 0.98;
                            let p = head::place(&skull, k, 170.);
                            Vec3::new(p.x * q, 170. + 20. * (1. - q.powf(2.1)), p.z * q)
                        };
                        on - MIDDLE
                    })
                    .collect()
            })
            .collect();
        let mut out = vec![0.; AROUND * UP];
        for a in 0..AROUND {
            let angle = a as f32 / AROUND as f32 * TAU - PI;
            let (s, c) = angle.sin_cos();
            // Where each line crosses this half plane.
            let mut cut: Vec<(f32, f32)> = vec![];
            for ring in &rings {
                for w in ring.windows(2) {
                    let side = |p: Vec3| p.x * c - p.z * s;
                    let (d, e) = (side(w[0]), side(w[1]));
                    if d * e > 0. || d == e {
                        continue;
                    }
                    let p = w[0].lerp(w[1], d / (d - e));
                    if p.x * s + p.z * c >= 0. {
                        cut.push((p.y.atan2(p.x.hypot(p.z)), p.length()));
                        break;
                    }
                }
            }
            cut.sort_by(|a, b| a.0.total_cmp(&b.0));
            let last = cut.len() - 1;
            for u in 0..UP {
                let e = LOW + u as f32 / (UP - 1) as f32 * (PI * 0.5 - LOW);
                let i = cut
                    .iter()
                    .position(|p| p.0 > e)
                    .unwrap_or(last)
                    .clamp(1, last);
                let (p, q) = (cut[i - 1], cut[i]);
                let t = ((e - p.0) / (q.0 - p.0).max(1e-5)).clamp(0., 1.);
                out[u * AROUND + a] = p.1 + (q.1 - p.1) * t;
            }
        }
        // The lines are of few points.
        for _ in 0..2 {
            let old = out.clone();
            for u in 1..UP - 1 {
                for a in 0..AROUND {
                    let at = |u: usize, a: usize| old[u * AROUND + a % AROUND];
                    let near = at(u, a + 1) + at(u, a + AROUND - 1) + at(u - 1, a) + at(u + 1, a);
                    out[u * AROUND + a] = at(u, a) * 0.5 + near * 0.125;
                }
            }
        }
        Self(out)
    }

    fn far(&self, way: Vec3) -> f32 {
        let n = way.normalize_or(Vec3::Y);
        let a = (n.x.atan2(n.z) + PI) / TAU * AROUND as f32;
        let u = ((n.y.asin() - LOW) / (PI * 0.5 - LOW)).clamp(0., 1.) * (UP - 1) as f32;
        let (i, j) = (a as usize, (u as usize).min(UP - 2));
        let (f, g) = (a - i as f32, u - j as f32);
        let at = |i: usize, j: usize| self.0[j * AROUND + i % AROUND];
        let low = at(i, j) * (1. - f) + at(i + 1, j) * f;
        let high = at(i, j + 1) * (1. - f) + at(i + 1, j + 1) * f;
        low * (1. - g) + high * g
    }

    /// The place on the skin under or over `p`, and the way out there.
    pub fn on(&self, p: Vec3) -> (Vec3, Vec3) {
        let way = (p - MIDDLE).normalize_or(Vec3::Y);
        let side = way.any_orthonormal_vector();
        let other = way.cross(side);
        let at = |v: Vec3| v.normalize() * self.far(v);
        const STEP: f32 = 0.10;
        let across = at(way + side * STEP) - at(way - side * STEP);
        let along = at(way + other * STEP) - at(way - other * STEP);
        (MIDDLE + at(way), across.cross(along).normalize_or(way))
    }
}

/// Angle around the head from the face, 0 to 180 degrees on both sides.
pub fn around(p: Vec3) -> f32 {
    let q = Vec2::new(p.x, p.z - MIDDLE.z);
    q.x.abs().atan2(q.y).to_degrees()
}
