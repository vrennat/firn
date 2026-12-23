//! Tensor Catmull-Rom. Mirror the edge so clamping outside stays C1.
use firn_sim::terrain::SurfacePoint;

#[inline(always)]
pub(crate) fn cubic([a, b, c, d]: [f64; 4], t: f64) -> (f64, f64) {
    let m = 0.5 * (c - a);
    let k = m + 0.5 * (d - b) - 2. * (c - b);
    let q = c - b - m - k;
    (b + t * (m + t * (q + t * k)), m + t * (2. * q + 3. * t * k))
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Sample {
    pub y: f32,
    pub amplitude: f32,
}
#[inline]
pub(crate) fn sample(grid: &[Sample], n: usize, x: f64, z: f64) -> SurfacePoint {
    let axis = |p: f64| {
        let u = (p * 0.5).clamp(0., (n - 1) as f64);
        let i = (u as usize).min(n - 2);
        (
            [i.abs_diff(1), i, i + 1, if i + 2 == n { i } else { i + 2 }],
            u - i as f64,
        )
    };
    let (xs, u) = axis(x);
    let (zs, v) = axis(z);
    let rows = zs.map(|j| {
        let row = &grid[j * n..][..n];
        cubic(xs.map(|i| row[i].y as f64), u)
    });
    let (mut height, dy) = cubic(rows.map(|p| p.0), v);
    let mut dhdz = 0.5 * dy;
    let mut dhdx = 0.5 * cubic(rows.map(|p| p.1), v).0;
    // Ease the fine relief envelope separately, with zero tangents at knots.
    let amp = |i: usize, j: usize| grid[zs[j] * n + xs[i]].amplitude as f64;
    let a = amp(1, 1);
    let b = amp(2, 1) - a;
    let c = amp(1, 2) - a;
    let d = amp(2, 2) - a - b - c;
    let s = u * u * (3. - 2. * u);
    let t = v * v * (3. - 2. * v);
    let amplitude = a + b * s + t * (c + s * d);
    if amplitude != 0. {
        // Periodic quartic with matching value and first derivative at wrap.
        let wave = |phase: f64| {
            let f = phase - phase.floor();
            let p = f * (1. - f);
            (32. * p * p - 1., 64. * p * (1. - 2. * f))
        };
        let (p, dp) = wave(x * 0.39 + z * 0.27);
        let (q, dq) = wave(x * 1.6 - z * 0.42);
        let r = p + 0.21 * q;
        height += amplitude * r;
        dhdx += amplitude * (0.39 * dp + 0.336 * dq) + r * 3. * u * (1. - u) * (b + t * d);
        dhdz += amplitude * (0.27 * dp - 0.0882 * dq) + r * 3. * v * (1. - v) * (c + s * d);
    }
    SurfacePoint { height, dhdx, dhdz }
}
