//! Measures the ground along each suggested line, 100 m at a time:
//! `cargo run --release --example lines`. `WEATHER` picks a preset.
//!
//! For each stretch: the mean and steepest pitch over 6 m, the most the pitch
//! changes within 12 m, the steepest ground within 12 m either side, and the
//! share of that strip which shows rock.

use firn_sim::{snow::SnowTuning, snow::SurfaceKind, terrain::Terrain, weather::presets};
use firn_world::{DEFAULT_SEED, MOUNTAIN, Mountain, World};

fn main() {
    let weather = std::env::var("WEATHER").ok().and_then(|w| w.parse().ok());
    let mut world = World::generate(DEFAULT_SEED).expect("mountain");
    world.apply_conditions(&presets()[weather.unwrap_or(2)], &SnowTuning::default());
    let mountain = Mountain::parse(MOUNTAIN).expect("mountain");
    for (i, d) in world.drop_points().iter().enumerate() {
        println!("{} {}", i + 1, d.name);
        let path: Vec<_> = mountain.route(i).collect();
        let y: Vec<f64> = path.iter().map(|p| world.height(p.0, p.1)).collect();
        let pitch = |k: usize| {
            let (a, b) = (k.saturating_sub(3), (k + 3).min(path.len() - 1));
            let run = (path[b].0 - path[a].0).hypot(path[b].1 - path[a].1);
            ((y[a] - y[b]) / run).atan().to_degrees()
        };
        for (n, part) in path.chunks(100).enumerate() {
            let at = |k: usize| n * 100 + k;
            let all: Vec<f64> = (0..part.len()).map(|k| pitch(at(k))).collect();
            let mean = all.iter().sum::<f64>() / all.len() as f64;
            let top = all.iter().copied().fold(f64::MIN, f64::max);
            let bend = (0..part.len())
                .map(|k| (pitch((at(k) + 12).min(path.len() - 1)) - pitch(at(k))).abs())
                .fold(0.0, f64::max);
            let (mut side, mut rock, mut count) = (0.0_f64, 0, 0);
            for &(x, z) in part.iter().step_by(4) {
                for off in -3..=3 {
                    let x = x + f64::from(off) * 4.0;
                    side = side.max(world.surface(x, z).normal().y.acos().to_degrees());
                    rock += usize::from(world.appearance(x, z).dominant() == SurfaceKind::Rock);
                    count += 1;
                }
            }
            println!(
                "  z {:4.0}  pitch {mean:3.0}  steepest {top:3.0}  bend {bend:3.0}  strip {side:3.0}  rock {:3}%",
                part[0].1,
                100 * rock / count,
            );
        }
    }
}
