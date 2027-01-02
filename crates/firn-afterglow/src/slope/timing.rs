//! Convert song seconds to positions before making the terrain. Both
//! sides of the conversion follow the same fixed landmarks.
use super::{CRUISE, MIN_BETWEEN, distance_at, gap, time_at};

#[derive(Default)]
pub(super) struct Timing {
    // Distance on the initial clock and the matching distance on the snow.
    lips: Vec<[f64; 2]>,
}

impl Timing {
    pub(super) fn new(takeoffs: &[(f64, f64)]) -> Self {
        let Some(&(first, _)) = takeoffs.first() else {
            return Self::default();
        };
        // These estimates follow a rider who glides straight down. A
        // turn or a brake costs time and brings the lip up later.
        let mut z = 49.4 + 37.3 * first;
        let mut lips = Vec::with_capacity(takeoffs.len() + 1);
        lips.push([0., 0.]);
        lips.push([distance_at(first), z]);
        for pair in takeoffs.windows(2) {
            let (a, size) = pair[0];
            let (b, _) = pair[1];
            let dt = b - a;
            // A launch and recovery cost about 55 m compared with
            // uninterrupted snow. Glide speed drops about 0.4 m/s per
            // km as the air gets denser lower down.
            let middle = z + 0.5 * CRUISE * dt;
            let speed = 38.6 - 0.00037 * middle;
            z += (speed * dt - 54.8).max(gap(size) + MIN_BETWEEN);
            lips.push([distance_at(b), z]);
        }
        Self { lips }
    }

    // Interpolate between lips. Past the last, keep the original pace.
    fn project(&self, value: f64, from: usize) -> f64 {
        let to = 1 - from;
        let i = self.lips.partition_point(|p| p[from] <= value);
        if i == 0 {
            return value;
        }
        let a = self.lips[i - 1];
        let scale = self
            .lips
            .get(i)
            .map_or(1., |b| (b[to] - a[to]) / (b[from] - a[from]));
        a[to] + (value - a[from]) * scale
    }

    pub(super) fn distance_at(&self, seconds: f64) -> f64 {
        self.project(distance_at(seconds), 0)
    }

    pub(super) fn time_at(&self, z: f64) -> f64 {
        time_at(self.project(z, 1))
    }
}
