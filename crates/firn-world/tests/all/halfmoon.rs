//! The place with the pipes, as it is built with snow on it.

use std::sync::OnceLock;

use firn_sim::sim::{Setup, Spawn};
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::walls::{Keys, Ride, ride};
use firn_sim::weather::presets;
use firn_world::World;
use glam::DVec3;

fn halfmoon() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut w = World::build(firn_world::mountain("halfmoon").unwrap()).unwrap();
        w.apply_conditions(&presets()[0], &SnowTuning::default());
        w
    })
}

/// Rides from a start of the place with a key held one way up one wall and the
/// other way up the next.
fn from_drop(name: &str, speed: f64) -> Ride {
    let w = halfmoon();
    let drops = w.drop_points();
    let drop = drops.iter().find(|d| d.name == name).unwrap();
    let spawn = Spawn {
        x: drop.position.x,
        z: drop.position.z,
        heading: drop.facing.with_y(0.0).normalize_or(DVec3::Z),
        speed,
    };
    let keys = Keys {
        first: 1.0,
        ..Keys::default()
    };
    let r = ride(
        w,
        spawn,
        Setup::default(),
        SkierTuning::default(),
        keys,
        45.0,
        |_, _| {},
    );
    r
}

/// Nobody trips over the edge between the hill and a shape.
#[test]
fn the_hill_meets_every_shape() {
    let w = halfmoon();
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

/// Restarting goes back to the top of the pipe one is in, and from the open slope below
/// them all to the top of the one that was ridden, wherever one comes to a stand there.
#[test]
fn a_restart_goes_to_the_top_of_the_same_pipe() {
    let w = halfmoon();
    let start = |name: &str| {
        let all = w.drop_points();
        let drop = all.iter().find(|d| d.name == name).unwrap();
        (drop.position.x, drop.position.z)
    };
    for (from, at, to) in [
        ("Superpipe", (200.0, 150.0), "Superpipe"),
        ("Drop In", (200.0, 150.0), "Drop In"),
        ("Superpipe", (110.0, 180.0), "Old Riverbed"),
        // Where robots stood below the superpipe. Two of these are nearer to the riverbed.
        ("Superpipe", (157.0, 467.0), "Superpipe"),
        ("Superpipe", (126.0, 445.0), "Superpipe"),
        ("Superpipe", (245.0, 468.0), "Superpipe"),
        ("Mini Pipe", (470.0, 440.0), "Mini Pipe"),
        ("Banks", (440.0, 440.0), "Banks"),
    ] {
        let back = w.again(at.0, at.1, start(from)).unwrap();
        assert_eq!((back.x, back.z), start(to), "from {from} at {at:?}");
    }
    assert!(w.lap(157.0, 467.0).unwrap().over);
    assert!(!w.lap(200.0, 150.0).unwrap().over);
}

/// The superpipe must link repeated airs from a normal two-key start.
#[test]
fn two_keys_link_the_superpipe() {
    let r = from_drop("Superpipe", 2.4);
    assert!(r.fall.is_none(), "{:?}", r.fall);
    assert!(r.hits.len() >= 6);
    assert!(r.hits.iter().filter(|h| h.over > 1.0).count() >= 3);
}
