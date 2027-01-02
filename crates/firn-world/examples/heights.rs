//! Draws the ground a mountain starts from:
//!
//! `cargo run --release --example heights`
//!
//! Append `-- horseshoe` to draw Horseshoe instead of Alderhorn.
//! It writes `data/mountains/<place>.heights`, a height every 8 m in rows from north
//! to south as little-endian `u16`. The two heights it tells belong to 0 and 65535
//! and go into `heights` in the matching RON file. Run `cargo xtask world <place>`
//! afterwards to rebuild the relief map.

use firn_sim::math::{lerp, smoothstep as ease};

#[path = "heights/alderhorn.rs"]
mod alderhorn;
#[path = "heights/horseshoe.rs"]
mod horseshoe;

/// Metres between the posts of a stored ground.
const STEP: f64 = 8.;

fn main() -> std::io::Result<()> {
    let (path, grid) = match std::env::args().nth(1).as_deref() {
        None | Some("alderhorn") => ("data/mountains/alderhorn.heights", alderhorn::draw()),
        Some("horseshoe") => ("data/mountains/horseshoe.heights", horseshoe::draw()),
        _ => return Err(std::io::Error::other("expected alderhorn or horseshoe")),
    };
    let (low, high) = grid.write(path)?;
    println!("{path}: {low:.1} to {high:.1} m");
    Ok(())
}

/// Square heights, rows from north to south.
struct Grid {
    posts: usize,
    y: Vec<f64>,
}

impl Grid {
    fn new(size: f64, height: impl Fn(f64, f64) -> f64) -> Self {
        let posts = (size / STEP) as usize + 1;
        let y = (0..posts * posts)
            .map(|k| height((k % posts) as f64 * STEP, (k / posts) as f64 * STEP))
            .collect();
        Self { posts, y }
    }

    fn write(&self, path: &str) -> std::io::Result<(f64, f64)> {
        let low = self.y.iter().copied().fold(f64::MAX, f64::min).floor();
        let high = self.y.iter().copied().fold(f64::MIN, f64::max).ceil();
        let bytes: Vec<u8> = self
            .y
            .iter()
            .flat_map(|y| (((y - low) / (high - low) * 65535.).round() as u16).to_le_bytes())
            .collect();
        std::fs::write(path, bytes)?;
        Ok((low, high))
    }

    /// Height at a place in metres from the north-west corner.
    fn at(&self, x: f64, z: f64) -> f64 {
        let axis = |v: f64| {
            let t = (v / STEP).clamp(0., (self.posts - 1) as f64);
            let i = (t as usize).min(self.posts - 2);
            (i, t - i as f64)
        };
        let ((i, u), (j, v)) = (axis(x), axis(z));
        let k = j * self.posts + i;
        lerp(
            lerp(self.y[k], self.y[k + 1], u),
            lerp(self.y[k + self.posts], self.y[k + self.posts + 1], u),
            v,
        )
    }

    /// Gaussian blur, `spread` in metres.
    fn blur(mut self, spread: f64) -> Self {
        let s = spread / STEP;
        let reach = (3. * s).ceil() as isize;
        let weights: Vec<f64> = (-reach..=reach)
            .map(|k| (-0.5 * (k as f64 / s).powi(2)).exp())
            .collect();
        let total: f64 = weights.iter().sum();
        let n = self.posts;
        for along in [1, n] {
            let old = self.y.clone();
            for (k, y) in self.y.iter_mut().enumerate() {
                let (from, i) = if along == 1 {
                    (k - k % n, k % n)
                } else {
                    (k % n, k / n)
                };
                *y = (-reach..=reach)
                    .zip(&weights)
                    .map(|(d, w)| {
                        w * old[from + along * i.saturating_add_signed(d).min(n - 1)] / total
                    })
                    .sum();
            }
        }
        self
    }

    fn change(&mut self, height: impl Fn(f64, f64, f64) -> f64) {
        for (k, y) in self.y.iter_mut().enumerate() {
            let (x, z) = ((k % self.posts) as f64, (k / self.posts) as f64);
            *y = height(x * STEP, z * STEP, *y);
        }
    }

    /// Cuts or fills a way with an even fall. Its middle runs through `path`,
    /// (x, z, height), `half` metres to either side are nearly level across, and
    /// the hill takes over again within another `blend` metres.
    fn grade(&mut self, path: &[(f64, f64, f64)], half: f64, blend: f64, dish: f64) {
        let heights: Vec<f64> = path.iter().map(|p| p.2).collect();
        let mut along = vec![0.];
        for w in path.windows(2) {
            along.push(along[along.len() - 1] + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
        }
        let knots: Vec<_> = along.iter().copied().zip(heights).collect();
        let last = along[along.len() - 1];
        self.change(|x, z, y| {
            let (mut near, mut run) = (f64::MAX, 0.);
            for (k, w) in path.windows(2).enumerate() {
                let (dx, dz) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                let length = dx.hypot(dz);
                let t = (((x - w[0].0) * dx + (z - w[0].1) * dz) / length.powi(2)).clamp(0., 1.);
                let d = (x - w[0].0 - t * dx).hypot(z - w[0].1 - t * dz);
                if d < near {
                    (near, run) = (d, along[k] + t * length);
                }
            }
            let ends = ease(0., 40., run) * ease(last, last - 60., run);
            let weight = ends * ease(half + blend, half, near);
            let side = (near / half).min(1.5);
            lerp(y, curve(&knots, run) + dish * side * side, weight)
        });
    }
}

/// Lets water cut valleys. Each step follows the steepest way down from every
/// post, gathers the area above it, and lowers the post toward the next one by
/// `cut` for the water it carries, while `creep` rounds the slopes between.
fn erode(ground: &mut Grid, steps: usize, cut: f64, creep: f64) {
    let n = ground.posts;
    let inner = |k: usize| k >= n && k < n * (n - 1) && !k.is_multiple_of(n) && k % n != n - 1;
    for step in 0..steps {
        let y = &mut ground.y;
        let mut order: Vec<usize> = (0..n * n).collect();
        order.sort_unstable_by(|&a, &b| y[a].total_cmp(&y[b]));
        let mut next = vec![None; n * n];
        for k in (0..n * n).filter(|&k| inner(k)) {
            let mut steepest = 0.;
            for (j, far) in [
                (k - 1, 1.),
                (k + 1, 1.),
                (k - n, 1.),
                (k + n, 1.),
                (k - n - 1, 1.414),
                (k - n + 1, 1.414),
                (k + n - 1, 1.414),
                (k + n + 1, 1.414),
            ] {
                // A little chance, so that streams do not run along the grid.
                let chance = noise(step as u64, j as f64 + 0.5, k as f64 * 0.37);
                let fall = (y[k] - y[j]) / far * (1. + 0.5 * chance);
                if fall > steepest {
                    (steepest, next[k]) = (fall, Some((j, far)));
                }
            }
        }
        let mut water = vec![1.; n * n];
        for &k in order.iter().rev() {
            if let Some((j, _)) = next[k] {
                water[j] += water[k];
            }
        }
        for &k in &order {
            if let Some((j, far)) = next[k] {
                let pull = cut * f64::sqrt(water[k]) / far;
                y[k] = (y[k] + pull * y[j]) / (1. + pull);
            }
        }
        let old = y.clone();
        for k in (0..n * n).filter(|&k| inner(k)) {
            y[k] += creep * (old[k - 1] + old[k + 1] + old[k - n] + old[k + n] - 4. * old[k]);
        }
    }
}

/// Smooth curve through rising knots, without overshoot.
fn curve(knots: &[(f64, f64)], at: f64) -> f64 {
    let end = knots.len() - 1;
    let i = (1..end).find(|&k| knots[k].0 >= at).unwrap_or(end);
    let slope = |k: usize| {
        let (a, b) = (knots[k.max(1) - 1], knots[k.max(1)]);
        (b.1 - a.1) / (b.0 - a.0)
    };
    let tangent = |k: usize| {
        if k == 0 || k == end {
            return slope(k.max(1));
        }
        let (a, b) = (slope(k), slope(k + 1));
        if a * b <= 0. {
            0.
        } else {
            2. * a * b / (a + b)
        }
    };
    let ((a, h), (b, k)) = (knots[i - 1], knots[i]);
    let w = b - a;
    let t = ((at - a) / w).clamp(0., 1.);
    let (p, q) = (tangent(i - 1) * w, tangent(i) * w);
    let (s, r) = (t * t, t * t * t);
    h * (2. * r - 3. * s + 1.) + p * (r - 2. * s + t) + k * (3. * s - 2. * r) + q * (r - s)
}

/// Smooth random values, one unit apart, about -1 to 1.
fn noise(seed: u64, x: f64, z: f64) -> f64 {
    let (a, b) = (x.floor(), z.floor());
    let at = |i: f64, j: f64| {
        let mut h = seed.wrapping_mul(0x9e6c_63d0_876a_68de)
            ^ ((a + i) as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ ((b + j) as i64 as u64).wrapping_mul(0xd1b5_4a32_d192_ed03);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h >> 32) as f64 / 2_147_483_648. - 1.
    };
    let (u, v) = (ease(0., 1., x - a), ease(0., 1., z - b));
    lerp(
        lerp(at(0., 0.), at(1., 0.), u),
        lerp(at(0., 1.), at(1., 1.), u),
        v,
    )
}
