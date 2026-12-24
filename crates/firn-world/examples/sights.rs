//! How much there is to look at on the way down each marked line:
//! `cargo run --release -p firn-world --example sights`. Things count when they
//! stand clear of the snow. `ALL=1` prints every 100 m.

mod place;

use firn_sim::{snow::SnowTuning, terrain::Terrain, weather::presets};
use firn_world::World;

/// Ground that turns less than this on the way down it, degrees, looks blank.
const BLANK: f64 = 2.5;

struct Stop {
    at: usize,
    near: usize,
    middle: usize,
    /// Spread of the ground's tilt from 8 to 60 m ahead, degrees.
    shape: f64,
}

fn look(world: &World, path: &[(f64, f64)], at: usize) -> Stop {
    let (x, z) = path[at];
    let mut stop = Stop {
        at,
        near: 0,
        middle: 0,
        shape: 0.0,
    };
    world.sights(x, z, 200.0, &mut |p, height| {
        if p.y + height < world.height(p.x, p.z) + 0.3 {
            return;
        }
        if (p.x - x).hypot(p.z - z) < 30.0 {
            stop.near += 1;
        } else {
            stop.middle += 1;
        }
    });
    let (a, b) = path[(at + 12).min(path.len() - 1)];
    let length = (a - x).hypot(b - z).max(1e-9);
    let (dx, dz) = ((a - x) / length, (b - z) / length);
    // Side by side, how much each strip of snow turns on its way down. A trough
    // that runs on and on without a change counts as blank.
    let mut spread = 0.0;
    for j in -6..=6 {
        let normals: [_; 14] = std::array::from_fn(|i| {
            let (run, side) = (8.0 + 4.0 * i as f64, 4.0 * f64::from(j));
            let s = world.surface(x + dx * run + dz * side, z + dz * run - dx * side);
            s.normal()
        });
        let mean = normals.iter().sum::<glam::DVec3>().normalize();
        let turns = normals.iter().map(|n| n.angle_between(mean).powi(2));
        spread += turns.sum::<f64>() / (13.0 * 14.0);
    }
    stop.shape = spread.sqrt().to_degrees();
    stop
}

fn main() {
    let mountain = place::place();
    let mut world = World::build(mountain).expect("mountain");
    world.apply_conditions(&presets()[0], &SnowTuning::default());
    println!(
        "{:22} {:>6} {:>9} {:>9} {:>10} {:>12} {:>11}",
        "drop", "length", "<30 m", "30-200 m", "none <30 m", "longest gap", "blank snow"
    );
    for (i, d) in world.drop_points().iter().enumerate() {
        let path: Vec<_> = mountain.route(i).collect();
        let stops: Vec<_> = (0..path.len())
            .step_by(5)
            .map(|at| look(&world, &path, at))
            .collect();
        if std::env::var("ALL").is_ok() {
            for s in stops.iter().step_by(20) {
                println!(
                    "  {:4} m  near {:3}  middle {:4}  shape {:4.1}",
                    s.at, s.near, s.middle, s.shape
                );
            }
        }
        let n = stops.len() as f64;
        let mean = |f: fn(&Stop) -> usize| stops.iter().map(f).sum::<usize>() as f64 / n;
        let share =
            |f: &dyn Fn(&Stop) -> bool| 100.0 * stops.iter().filter(|s| f(s)).count() as f64 / n;
        let gap = (stops.split(|s| s.near > 0).map(<[_]>::len).max()).unwrap_or(0);
        println!(
            "{:22} {:5} m {:9.1} {:9.1} {:8.0} % {:10} m {:9.0} %",
            format!("{} {}", i + 1, d.name),
            path.len(),
            mean(|s| s.near),
            mean(|s| s.middle),
            share(&|s| s.near == 0),
            gap * 5,
            share(&|s| s.shape < BLANK),
        );
    }
}
