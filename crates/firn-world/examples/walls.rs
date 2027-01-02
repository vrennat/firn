//! Rides the walls of the superpipe with two keys:
//! `cargo run --release -p firn-world --example walls`. `SPEED` sets how fast they come
//! in, `FIRST` and `KEY` how hard the keys are pressed,
//! `TRACE` prints every so many ticks, after `FROM` seconds. `AT=x,z,bearing` starts
//! somewhere else.
use firn_sim::sim::Setup;
use firn_sim::terrain::Terrain;
use firn_sim::walls::{Keys, line, ride};
use firn_sim::weather::presets;
use firn_world::rehearsal;
use glam::DVec3;

#[allow(dead_code)]
#[path = "../../firn-sim/examples/knobs/mod.rs"]
mod knobs;
mod place;

fn number(name: &str, usual: f64) -> f64 {
    std::env::var(name).map_or(usual, |v| v.parse().expect("a number"))
}

fn main() {
    let world = rehearsal::world(&presets()[number("WEATHER", 0.0) as usize]);
    // Heights and slopes going south along `ALONG=x,from,to`.
    if let Ok(v) = std::env::var("ALONG") {
        let v: Vec<f64> = v.split(',').map(|v| v.parse().unwrap()).collect();
        let mut z = v[1];
        while z <= v[2] {
            let p = world.surface(v[0], z);
            println!(
                "{z:7.2} {:9.3} {:7.2} {:7.2}",
                p.height,
                p.dhdz.atan().to_degrees(),
                p.dhdx.atan().to_degrees()
            );
            z += 0.25;
        }
        return;
    }
    let read = |v: String| {
        v.split(',')
            .map(|v| v.parse().unwrap())
            .collect::<Vec<f64>>()
    };
    let anywhere = std::env::var("AT").ok().map(read);
    let every = number("TRACE", 0.0) as u64;
    let mut spawn = place::spillway(&world, number("SPEED", 8.3));
    if let Some(at) = &anywhere {
        (spawn.x, spawn.z) = (at[0], at[1]);
        let (sin, cos) = at[2].to_radians().sin_cos();
        spawn.heading = DVec3::new(sin, 0.0, -cos);
    }
    let keys = Keys {
        first: number("FIRST", 1.0),
        turn: number("KEY", 1.0),
        ..Keys::default()
    };
    let mut n = 0;
    let r = ride(
        &world,
        spawn,
        Setup::default(),
        knobs::tuned(),
        keys,
        45.0,
        |sim, i| {
            n += 1;
            if every > 0 && n % every == 0 && n as f64 * 0.001 >= number("FROM", 0.0) {
                match line(sim, i, &world) {
                    Some(line) => println!("{line}"),
                    None => println!(
                        "{:6.3} {:.1} {:.1?} feet {:.2} loads {:.0} {:.0} legs {:.2} {:?}",
                        n as f64 * 0.001,
                        sim.skier.velocity().length(),
                        sim.skier.com().to_array(),
                        sim.skier.feet[0].pose.p.z,
                        sim.skier.skis[0].report.load,
                        sim.skier.skis[1].report.load,
                        sim.skier.legs[0].length,
                        sim.fall()
                    ),
                }
            }
        },
    );
    println!(
        "{} hits, {:.1} m in {:.1} s, ends at {:.1} m/s{}",
        r.hits.len(),
        r.reached,
        r.time,
        r.speed,
        r.fall.map_or(String::new(), |(t, why)| format!(
            ", FELL at {t:.2} s: {why}"
        ))
    );
    for hit in &r.hits {
        println!("   {hit}");
    }
}
