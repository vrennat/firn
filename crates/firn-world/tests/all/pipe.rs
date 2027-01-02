//! Spillway and the other curved walls, as they stand on the mountain with snow on it.

use super::{home, spillway};
use firn_sim::sim::Setup;
use firn_sim::skier::SkierTuning;
use firn_sim::terrain::Terrain;
use firn_sim::walls::{Keys, ride};

/// Nobody trips over the edge between the hill and a shape.
#[test]
fn the_hill_meets_every_shape() {
    let w = home();
    for s in &w.shapes().unwrap().list {
        let ((x, z), reach) = s.circle();
        let step = 0.1;
        let n = (2.0 * reach / 0.9) as i32;
        for i in (0..=n).step_by(6) {
            // Lines straight across and straight down the whole shape.
            let side = f64::from(i) * 0.9 - reach;
            for (dx, dz, from) in [
                (0.0, step, (x + side, z - reach)),
                (step, 0.0, (x - reach, z + side)),
            ] {
                let mut p = from;
                let mut last = w.surface(p.0, p.1);
                for _ in 0..(2.0 * reach / step) as i32 {
                    p = (p.0 + dx, p.1 + dz);
                    let now = w.surface(p.0, p.1);
                    // As high as the slopes at both ends say, or part of a wall.
                    let slope = |s: &firn_sim::terrain::SurfacePoint| s.dhdx * dx + s.dhdz * dz;
                    let (a, b) = (slope(&last), slope(&now));
                    let rise = now.height - last.height;
                    let (low, high) = (a.min(b), a.max(b));
                    assert!(
                        rise > low - 0.05 && rise < high + 0.05,
                        "{}: a step of {rise:.2} m at {p:.1?}, slopes {a:.2} {b:.2}",
                        s.plan.name
                    );
                    last = now;
                }
            }
        }
    }
}

/// The superpipe must link repeated airs from a normal two-key start.
#[test]
fn two_keys_link_the_superpipe() {
    let keys = Keys {
        first: 1.0,
        ..Keys::default()
    };
    let r = ride(
        home(),
        spillway(8.3),
        Setup::default(),
        SkierTuning::default(),
        keys,
        45.0,
        |_, _| {},
    );
    assert!(r.fall.is_none(), "{:?}", r.fall);
    assert!(r.hits.len() >= 6);
    assert!(r.hits.iter().filter(|h| h.over > 1.0).count() >= 3);
}
