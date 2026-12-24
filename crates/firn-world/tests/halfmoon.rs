//! The place with the pipes, as it is built with snow on it.

use std::sync::OnceLock;

use firn_sim::sim::{Setup, Spawn};
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::transition::{Form, Shape};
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

fn shape(name: &str) -> &'static Shape {
    let all = &halfmoon().shapes().unwrap().list;
    all.iter().find(|s| s.plan.name == name).unwrap()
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
    println!(
        "{name} from {speed} m/s: {} hits, fall {:?}",
        r.hits.len(),
        r.fall
    );
    for h in &r.hits {
        println!("  {h}");
    }
    r
}

/// Sizes that the World Cup asks for: FIS, "HP Venue Requirements".
#[test]
fn the_superpipe_has_the_size_of_the_rules() {
    let (w, s) = (halfmoon(), shape("Superpipe"));
    let height = |a: f64, b: f64| {
        let (x, z) = s.world(a, b);
        w.surface(x, z).height
    };
    let Form::Pipe { floor, length, .. } = s.plan.form else {
        unreachable!()
    };
    // Where the walls stand in full.
    let (from, to) = (s.plan.ends.0, length - s.plan.ends.1);
    let mut a = from;
    while a <= to {
        // A wall is measured square to the floor, which falls away.
        let rise = (height(a, 11.5) - height(a, 0.0)) * s.plan.pitch.to_radians().cos();
        assert!((rise - 6.7).abs() < 0.15, "a wall of {rise:.2} m at {a}");
        // From lip to lip at half a metre below the top.
        let edge = (0..4000)
            .map(|i| f64::from(i) * 0.005)
            .find(|b| height(a, *b) - height(a, 0.0) > 6.2);
        let wide = 2.0 * edge.unwrap();
        assert!((18.8..22.0).contains(&wide), "{wide:.1} m wide at {a}");
        a += 7.0;
    }
    assert!(to - from > 150.0, "{:.0} m to ride", to - from);
    let pitch = ((height(from, 0.0) - height(to, 0.0)) / (to - from))
        .atan()
        .to_degrees();
    assert!((16.0..=19.0).contains(&pitch), "{pitch:.1} degrees");
    assert!(floor > 3.0 && s.plan.deck >= 8.0);
}

/// Nobody trips over the edge between the hill and a shape.
#[test]
fn the_hill_meets_every_shape() {
    let w = halfmoon();
    for s in &w.shapes().unwrap().list {
        let ((x, z), reach) = s.circle();
        let step = 0.1;
        let n = (2.0 * reach / 0.9) as i32;
        for i in 0..=n {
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

/// Two keys, from every start, at four speeds. The superpipe is ridden without a
/// fall; from the other starts at most one ride of four may end in the snow.
#[test]
fn every_start_can_be_ridden_with_two_keys() {
    for (name, hits, falls) in [
        ("Superpipe", 6, 0),
        ("Drop In", 6, 1),
        ("Mini Pipe", 8, 1),
        ("Old Riverbed", 0, 1),
        ("Banks", 0, 1),
    ] {
        let rides = std::thread::scope(|s| {
            [2.1, 2.4, 2.7, 3.0]
                .map(|speed| s.spawn(move || from_drop(name, speed)))
                .map(|r| r.join().unwrap())
        });
        let fell = rides.iter().filter(|r| r.fall.is_some()).count();
        assert!(fell <= falls, "{name}: {fell} falls of 4");
        for r in rides.iter().filter(|r| r.fall.is_none()) {
            assert!(r.hits.len() >= hits, "{name}: {} hits", r.hits.len());
            if name == "Superpipe" {
                assert!(r.hits.iter().filter(|h| h.over > 1.0).count() >= 3);
            }
        }
    }
}
