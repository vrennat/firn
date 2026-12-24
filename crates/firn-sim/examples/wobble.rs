//! How much each ski shakes in a held turn on perfectly smooth snow.
//!
//! `cargo run --release -p firn-sim --example wobble`. Gains can be tried with
//! `SET='leg_each=800'`.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

#[allow(dead_code)]
mod knobs;

/// Quarter of a second centred moving average, taken off: what is left shakes.
fn shake(v: &[f64]) -> Vec<f64> {
    const HALF: usize = 120;
    (HALF..v.len() - HALF)
        .map(|i| v[i] - v[i - HALF..=i + HALF].iter().sum::<f64>() / (2 * HALF + 1) as f64)
        .collect()
}

fn rms(v: &[f64]) -> f64 {
    (v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

/// Times a second it swings there and back.
fn beat(v: &[f64]) -> f64 {
    let ups = v.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 * 1000.0 / v.len().max(1) as f64
}

fn main() {
    let tune = knobs::tuned();
    println!("snow       stick  m/s | inside ski: load N, edge, yaw deg | outside | beats/s");
    let mut all = Vec::new();
    for (name, slope, snow) in [
        ("firm 15", 15.0, SnowPreset::FirmGroomed),
        ("hard 20", 20.0, SnowPreset::Hardpack),
        ("powder 20", 20.0, SnowPreset::SettledPowder),
    ] {
        for steer in [0.5, 1.0] {
            for speed in [10.0, 18.0] {
                let hill = Plane::preset(slope, snow);
                let spawn = Spawn {
                    x: 0.0,
                    z: 0.0,
                    heading: DVec3::Z,
                    speed,
                };
                let mut sim = Sim::with_tuning(&hill, spawn, Setup::default(), tune.clone());
                for _ in 0..500 {
                    sim.step(&hill, &InputFrame::default());
                }
                let input = InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default());
                let mut seen: [[Vec<f64>; 3]; 2] = Default::default();
                for i in 0..2000 {
                    sim.step(&hill, &input);
                    if sim.fall().is_some() {
                        break;
                    }
                    if i < 500 {
                        continue;
                    }
                    let k = &sim.skier;
                    // Turning right, the right ski is inside.
                    for (row, ski) in seen.iter_mut().zip([1, 0]) {
                        let f = k.feet[ski].pose.forward();
                        row[0].push(k.skis[ski].report.load);
                        row[1].push(k.control.sense.edge[ski].to_degrees());
                        row[2].push(f.x.atan2(f.z).to_degrees());
                    }
                }
                if seen[0][0].len() < 600 {
                    println!("{name:10} {steer:4.1} {speed:5.0} | fell");
                    continue;
                }
                let [inside, outside] = seen.map(|row| row.map(|v| shake(&v)));
                let r = |row: &[Vec<f64>; 3]| {
                    format!(
                        "{:5.0} {:5.2} {:5.2}",
                        rms(&row[0]),
                        rms(&row[1]),
                        rms(&row[2])
                    )
                };
                all.push([rms(&inside[0]), rms(&inside[1]), rms(&inside[2])]);
                println!(
                    "{name:10} {steer:4.1} {speed:5.0} | {} | {} | {:4.1}",
                    r(&inside),
                    r(&outside),
                    beat(&inside[0]),
                );
            }
        }
    }
    let mean = |j: usize| all.iter().map(|a| a[j]).sum::<f64>() / all.len().max(1) as f64;
    println!(
        "all inside: {:5.0} N {:5.2} {:5.2} deg",
        mean(0),
        mean(1),
        mean(2)
    );
}
