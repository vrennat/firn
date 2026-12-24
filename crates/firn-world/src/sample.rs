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
        let (r, rx, rz) = drifts(x, z);
        height += amplitude * r;
        dhdx += amplitude * rx + r * 3. * u * (1. - u) * (b + t * d);
        dhdz += amplitude * rz + r * 3. * v * (1. - v) * (c + s * d);
    }
    SurfacePoint { height, dhdx, dhdz }
}

/// Wind-worked snow, about -1 to 1, and its slope along x and z. The drifts must
/// never repeat: skis crossing even ripples hop in time with them.
fn drifts(x: f64, z: f64) -> (f64, f64, f64) {
    let (mut height, mut dx, mut dz) = (0., 0., 0.);
    // Long low drifts, then shorter ones across them. Metres between drifts
    // along and across the wind, its direction, and their share of the height.
    // Halving the spacing makes a ski hop four times as hard, so the short ones
    // are lower still.
    for (seed, along, across, (cos, sin), share) in [
        (0x51u64, 6.1, 9.7, (0.819, 0.574), 0.85),
        (0xa7, 3.3, 5.2, (0.643, 0.766), 0.15),
    ] {
        let (p, q) = ((x * cos + z * sin) / along, (z * cos - x * sin) / across);
        let (h, hp, hq) = bumps(seed, p, q);
        height += share * h;
        dx += share * (hp * cos / along - hq * sin / across);
        dz += share * (hp * sin / along + hq * cos / across);
    }
    (height, dx, dz)
}

/// Smooth random bumps one unit apart, -1 to 1, with their slopes.
#[inline]
fn bumps(seed: u64, p: f64, q: f64) -> (f64, f64, f64) {
    let (a, b) = (p.floor(), q.floor());
    let at = |i: f64, j: f64| {
        let mut h = seed
            ^ ((a + i) as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ ((b + j) as i64 as u64).wrapping_mul(0xd1b5_4a32_d192_ed03);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h >> 32) as f64 / 2147483648. - 1.
    };
    // Fifth-order blend: the curvature is continuous too, so nothing clicks.
    let blend = |f: f64| {
        (
            f * f * f * (f * (6. * f - 15.) + 10.),
            30. * f * f * (f - 1.) * (f - 1.),
        )
    };
    let ((s, ds), (t, dt)) = (blend(p - a), blend(q - b));
    let (o, e, n, c) = (at(0., 0.), at(1., 0.), at(0., 1.), at(1., 1.));
    let (e, n, c) = (e - o, n - o, c - e - n + o);
    (
        o + e * s + t * (n + c * s),
        ds * (e + c * t),
        dt * (n + c * s),
    )
}
