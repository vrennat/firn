//! Compare like resolutions (2 m) with equal weight per DEM crop.
use crate::Relief;
use firn_sim::math::{atan, hypot};
use serde::{Deserialize, Serialize};
#[derive(Default, Copy, Clone, Debug, Serialize, Deserialize)]
pub struct Stats {
    /// Bins split at 15, 25, 35, 45 and 55 degrees.
    pub slope: [f64; 6],
    pub cliff_fraction: f64,
    /// Mean absolute departure from chord midpoint, 2/8/32 m half spans.
    pub roughness: [f64; 3],
    pub gully_spacing: f64,
    /// Mean absolute Laplacian, per metre.
    pub curvature: f64,
}
#[derive(Serialize, Deserialize)]
pub struct Source {
    pub tile: String,
    pub url: String,
    pub licence: String,
    pub date: String,
    pub input_spacing: f64,
    pub crop_origin: [usize; 2],
    pub stats: Stats,
}
#[derive(Serialize, Deserialize)]
pub struct Targets {
    pub unfitted: bool,
    pub sources: Vec<Source>,
    pub mean: Stats,
    pub tolerance: Stats,
    pub fit: Relief,
}
impl Stats {
    pub fn zip(self, b: Self, f: impl Fn(f64, f64) -> f64) -> Self {
        Self {
            slope: std::array::from_fn(|i| f(self.slope[i], b.slope[i])),
            cliff_fraction: f(self.cliff_fraction, b.cliff_fraction),
            roughness: std::array::from_fn(|i| f(self.roughness[i], b.roughness[i])),
            gully_spacing: f(self.gully_spacing, b.gully_spacing),
            curvature: f(self.curvature, b.curvature),
        }
    }
    pub fn values(self) -> [f64; 12] {
        let mut v = [0.; 12];
        v[..6].copy_from_slice(&self.slope);
        v[6] = self.cliff_fraction;
        v[7..10].copy_from_slice(&self.roughness);
        v[10] = self.gully_spacing;
        v[11] = self.curvature;
        v
    }
}
impl Targets {
    pub fn error(&self, s: Stats) -> Stats {
        s.zip(self.mean, |a, b| (a - b).abs())
            .zip(self.tolerance, |v, t| v / t)
    }
}
pub(crate) fn measure(h: &[f32], n: usize) -> Stats {
    let mut s = Stats::default();
    let mut gullies = 0u64;
    for j in 16..n - 16 {
        for i in 16..n - 16 {
            let k = j * n + i;
            let delta = |d| (h[k + d] - h[k - d]) as f64 * 0.25;
            let chord = |d| ((h[k + d] - h[k]) + (h[k - d] - h[k])) as f64 * 0.5;
            let grade = hypot(delta(1), delta(n));
            let deg = atan(grade).to_degrees();
            s.slope[[15., 25., 35., 45., 55.].partition_point(|&a| deg >= a)] += 1.;
            if deg >= 55. {
                s.cliff_fraction += 1.
            }
            for (r, d) in [1, 4, 16].into_iter().enumerate() {
                s.roughness[r] += (chord(d).abs() + chord(n * d).abs()) * 0.5;
            }
            s.curvature += 0.5 * (chord(1) + chord(n)).abs();
            // Count depressions deeper than 1 m across 32 m transects.
            for d in [1, n] {
                if chord(d * 8) > 1. && h[k] < h[k - d] && h[k] <= h[k + d] {
                    gullies += 1
                }
            }
        }
    }
    let count = ((n - 32) * (n - 32)) as f64;
    s = s.zip(s, |a, _| a / count);
    s.gully_spacing = 4. * count / gullies.max(1) as f64;
    s
}
