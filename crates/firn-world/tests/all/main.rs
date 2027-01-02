mod course;
mod feel;
mod hard_stops;
mod lips;
mod pipe;
mod rails;
mod tricks;

use firn_sim::sim::Spawn;
use firn_world::{World, rehearsal};
use glam::DVec3;
use std::sync::LazyLock;

/// The mountain in clear weather.
fn home() -> &'static World {
    static HOME: LazyLock<World> =
        LazyLock::new(|| rehearsal::world(&firn_sim::weather::presets()[0]));
    &HOME
}

/// The way into the superpipe, just above its first wall, at a speed in m/s.
fn spillway(speed: f64) -> Spawn {
    const LINE: usize = 8;
    let way: Vec<_> = home().mountain().route(LINE).skip(60).take(10).collect();
    let ((x, z), (ax, az)) = (way[0], way[9]);
    Spawn {
        x,
        z,
        heading: DVec3::new(ax - x, 0.0, az - z).normalize(),
        speed,
    }
}

// The uphill entry to a flat lift pad must not act like a jump.
// Cross the centre at speed both from the bank and from below it.
#[test]
fn a_fast_uphill_approach_stays_under_the_drive() {
    use firn_sim::{sim::Sim, terrain::Terrain};
    let w = home();
    for (index, top, run, offset) in [
        (0, true, 12., 0.),
        (1, true, 12., 0.),
        (1, false, 12., 0.),
        (1, false, 24., 0.),
        (3, false, 12., 0.),
        (5, true, 12., -0.5),
        (5, true, 12., 0.),
        (5, true, 12., 0.5),
        (13, false, 12., 0.),
        (15, true, 12., -0.5),
        (15, true, 12., 0.),
        (15, true, 12., 0.5),
        (20, false, 12., 0.),
    ] {
        let rope = &w.ropes()[index];
        let end = if top {
            *rope.posts.last().unwrap()
        } else {
            rope.posts[0]
        };
        let dir = rope.along();
        let heading = DVec3::new(dir.x, 0., dir.y);
        let p = end - heading * run + DVec3::new(-dir.y, 0., dir.x) * offset;
        let start = Spawn {
            x: p.x,
            z: p.z,
            heading,
            speed: 22.,
        };
        let mut sim = Sim::new(w, start, Default::default());
        for _ in 0..2800 {
            sim.step(w, &Default::default());
            let q = sim.snapshot().com;
            let along = (q - end).dot(heading);
            if along.abs() < 3.5 {
                let height = q.y - w.height(q.x, q.z);
                assert!(
                    height < 2.5,
                    "lift {index} from {run} m, offset {offset}: {height} m high"
                );
            }
            assert!(
                sim.fall().is_none(),
                "lift {index} from {run} m, offset {offset}"
            );
            if along > 3.5 {
                break;
            }
        }
        assert!((sim.snapshot().com - end).dot(heading) > 3.5);
    }
}
