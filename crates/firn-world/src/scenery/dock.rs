//! West Dock in terminal coordinates. The span leaves along +Z.
use super::{Solid, station_rails};
use glam::DVec3;

/// Through the far corners of the low eave.
pub(super) const PAD: f64 = 17.2;
pub const FEET: [f64; 2] = [-6.25, 1.55];
pub(super) const POSTS: [Solid; 4] = [
    Solid::Post(-5.35, FEET[0], 0.40, 0.46),
    Solid::Post(5.35, FEET[0], 0.40, 0.46),
    Solid::Post(-5.35, FEET[1], 0.40, 0.46),
    Solid::Post(5.35, FEET[1], 0.40, 0.46),
];

pub fn ceiling(z: f64) -> f64 {
    9.10 + 0.375 * z
}

pub fn cap(z: f64) -> f64 {
    ceiling(z) + 0.80 - 0.01 * z
}

/// A deep tip stiffens the high end. The rear legs meet the fascia.
pub fn support(z: f64) -> f64 {
    (ceiling(z) - 0.18).min(7.38)
}

/// Keep the centre as wide as the passage between the two warm rooms.
/// The narrow decks meet the same sills with the plates stowed.
pub const LANE_HALF: f64 = 1.60;
pub const DECK_EDGE: f64 = 2.20;

pub fn guards() -> impl Iterator<Item = (DVec3, DVec3)> {
    station_rails().map(|(mid, size)| {
        (
            mid.with_x(mid.x.signum() * (LANE_HALF + size.x * 0.5)),
            size,
        )
    })
}

pub(super) fn contacts(mut add: impl FnMut(DVec3, DVec3, f64)) {
    let p = DVec3::new;
    boarding(&mut add, 5.36);
    for side in [-1., 1.] {
        let x = 5.35 * side;
        for z in FEET {
            for end in [-1., 1.] {
                add(
                    p(x, 0.32, z),
                    p(x, support(z + end * 1.05), z + end * 1.05),
                    0.16,
                );
                add(p(x, 0.21, z + end * 0.25), p(x, 0.21, z + end * 0.25), 0.25);
            }
        }
        // The cheek is shallow at the rear, deep at the nose.
        add(p(x, support(-8.), -8.), p(x, support(-3.8), -3.8), 0.18);
        for i in 0..=9 {
            let t = f64::from(i) / 9.;
            add(
                p(x, 7.52, -3.65),
                p(x, 7.54 + 2.86 * t, 2.5 + 1.30 * t),
                0.20,
            );
        }
        add(
            p(5.74 * side, 0., -15.90),
            p(5.74 * side, 3.12, -15.90),
            0.06,
        );
        // Both rooms are closed, including the glass and door leaves.
        for i in 0..=10 {
            let x = side * (1.8 + 0.36 * f64::from(i));
            for z in [-14.8, -8.2] {
                add(p(x, 0., z), p(x, ceiling(z), z), 0.20);
            }
        }
        for x in [side * 1.8, side * 5.4] {
            for i in 0..=17 {
                let z = -14.8 + 6.60 * f64::from(i) / 17.;
                add(p(x, 0., z), p(x, ceiling(z), z), 0.20);
            }
        }
        for z in [-1.90, 1.90] {
            add(p(side * 1.7, 5.52, z), p(side * 1.7, ceiling(z), z), 0.15);
        }
    }
    for i in -5..=5 {
        let x = f64::from(i) * 0.35;
        add(p(x, 5.54, -2.), p(x, 5.54, 2.), 0.18);
    }
    // Across the roof rather than along it, so the strips can taper.
    for i in 0..=31 {
        let z = -15.55 + 19.18 * f64::from(i) / 31.;
        let r = (cap(z) - ceiling(z)) * 0.5;
        let y = ceiling(z) + r;
        add(p(-6.2 + r, y, z), p(6.2 - r, y, z), r);
    }
    for z in [-7.72, -7.575, -7.43] {
        add(p(2.08, 0.45, z), p(5.12, 0.45, z), 0.08);
        for x in [2.08, 5.12] {
            add(p(x, 0., z), p(x, 0.40, z), 0.08);
        }
    }
    add(p(-2.40, 0., -7.6), p(-2.40, 1.73, -7.94), 0.12);
}

/// Matching platform rails, edges, drive guides and bullwheel.
pub(super) fn boarding(mut add: impl FnMut(DVec3, DVec3, f64), height: f64) {
    let p = DVec3::new;
    for (mid, size) in guards() {
        let half = (size - DVec3::splat(size.x)) * 0.5;
        add(mid - half, mid + half, 0.04);
    }
    for side in [-1., 1.] {
        // Walkable decks, with low stops along the edges.
        for edge in [LANE_HALF + 0.10, DECK_EDGE - 0.10] {
            add(
                p(side * edge, 0.10, -3.25),
                p(side * edge, 0.10, 3.25),
                0.10,
            );
        }
        for z in [-3.25, 3.25] {
            add(
                p(side * (LANE_HALF + 0.10), 0.10, z),
                p(side * (DECK_EDGE - 0.10), 0.10, z),
                0.10,
            );
        }
        add(p(side * 1.88, 4.63, -1.9), p(side * 3.40, 4.63, -1.9), 0.32);
        add(p(side * 1.7, 4.95, -1.9), p(side * 1.7, height, -1.9), 0.12);
    }
    add(p(0., 4.76, 0.), p(0., height, 0.), 0.32);
    for i in -8..=8 {
        let x = f64::from(i) * 0.24;
        let z = (2.05_f64.powi(2) - x * x).sqrt() - 0.13;
        add(p(x, 4.63, -z), p(x, 4.63, z), 0.13);
    }
}
