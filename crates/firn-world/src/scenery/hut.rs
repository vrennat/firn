//! The bent roof and boarded shell of the wind hut. Its doorway faces
//! along the rope, but the hut sits on its own bench away from the drive.
use glam::DVec3;

pub const PROFILE: [(f64, f64); 4] = [(-2.85, 2.), (-1.86, 4.20), (-1.32, 3.45), (2.85, 1.80)];

pub fn height(x: f64) -> f64 {
    let i = PROFILE[1..3].partition_point(|&(at, _)| at < x);
    let (a, h) = PROFILE[i];
    let (b, k) = PROFILE[i + 1];
    h + (k - h) * (x - a) / (b - a)
}

pub(super) fn contacts(mut add: impl FnMut(DVec3, DVec3, f64)) {
    let p = DVec3::new;
    // Fit the steep shoulder along its slope so skis cannot thread through.
    for &[(x, y), (u, v)] in PROFILE.array_windows() {
        let n = (firn_sim::math::hypot(u - x, v - y) / 0.18).ceil() as i32;
        for i in 0..=n {
            let t = f64::from(i) / f64::from(n);
            let x = x + (u - x) * t;
            let y = y + (v - y) * t + 0.15;
            add(p(x, y, -1.95), p(x, y, 1.95), 0.15);
        }
    }
    // The leaf and window are set farther in than the timber.
    for i in 0..=24 {
        let x = -2.36 + 4.72 * f64::from(i) / 24.;
        add(p(x, 0., -1.61), p(x, height(x), -1.61), 0.14);
        let post = |z| p(x, 0., z);
        if (-1.6..-0.4).contains(&x) {
            add(post(1.50), p(x, 2.30, 1.50), 0.14);
            add(p(x, 2.43, 1.61), p(x, height(x), 1.61), 0.14);
        } else if (0.28..1.88).contains(&x) {
            add(post(1.61), p(x, 1.02, 1.61), 0.14);
            add(p(x, 1.15, 1.55), p(x, 1.53, 1.55), 0.14);
            add(p(x, 1.66, 1.61), p(x, height(x), 1.61), 0.14);
        } else {
            add(post(1.61), p(x, height(x), 1.61), 0.14);
        }
    }
    for x in [-2.36, 2.36] {
        for j in 0..=17 {
            let z = -1.61 + 3.22 * f64::from(j) / 17.;
            add(p(x, 0., z), p(x, height(x), z), 0.14);
        }
    }
    add(p(-2.05, 0., 1.95), p(-2.05, 1.74, 1.78), 0.12);
}
