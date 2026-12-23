//! Turn radius of the fixed-edge sled against edge angle, on several snows:
//! `cargo run --release --example sled_sweep -- [rate] [elements] [slice_mm] [lean]`.

use firn_sim::glam::DVec3;
use firn_sim::ski::{SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

fn main() {
    let args: Vec<f64> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let rate = args.first().copied().unwrap_or(1000.0);
    let elements = args.get(1).copied().unwrap_or(8.0) as usize;
    let slice = args.get(2).copied().unwrap_or(20.0) * 1.0e-3;
    let shape = SkiShape::preset(SkiPreset::Carver);
    println!(
        "snow          edge  speed |  radius +- sd   formula ratio | slip deg | outer load  front/mid/back mm | grip | passes  us/tick"
    );
    let presets = [
        SnowPreset::SoftGroomed,
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
        SnowPreset::Ice,
    ];
    std::thread::scope(|scope| {
        let jobs: Vec<_> = presets
            .iter()
            .map(|&preset| {
                let shape = &shape;
                scope.spawn(move || {
                    [20.0, 30.0, 40.0, 45.0, 50.0, 60.0]
                        .map(|edge| run(shape, preset, edge, rate, elements, slice))
                })
            })
            .collect();
        for job in jobs {
            for line in job.join().unwrap() {
                println!("{line}");
            }
        }
    });
}

fn run(
    shape: &SkiShape,
    preset: SnowPreset,
    edge: f64,
    rate: f64,
    elements: usize,
    slice: f64,
) -> String {
    let dt = 1.0 / rate;
    let formula = shape.radius * edge.to_radians().cos();
    // The speed at which the turn's force leans as far as the edge would like,
    // scaled down so the sled does not tip.
    let speed = (0.5 * 9.81 * formula * edge.to_radians().tan()).sqrt();
    let plane = Plane::preset(0.0, preset);
    let mut sled = Sled::new(
        shape,
        90.0,
        edge,
        SnowTuning::default(),
        SolverTuning {
            elements,
            slice,
            ..SolverTuning::default()
        },
    );
    sled.place(&plane, 0.0, 0.0, DVec3::Z, speed);
    let window = (0.1 * rate) as usize;
    let mut last = sled.body.velocity;
    let mut radii = Vec::new();
    let (mut slip, mut load, mut depth, mut grip, mut n) = (0.0, 0.0, [0.0; 3], 0.0, 0.0);
    let mut passes = 0;
    let steps = (4.0 * rate) as usize;
    let start = std::time::Instant::now();
    for i in 0..steps {
        passes += sled.step_towed(&plane, speed, dt);
        if i * 2 >= steps {
            let r = sled.skis[0].report;
            slip += (r.slip_speed / r.forward_speed).atan().to_degrees();
            load += r.load;
            depth[0] += r.depth_front;
            depth[1] += r.depth_mid;
            depth[2] += r.depth_back;
            grip += r.grip_used;
            n += 1.0;
        }
        if (i + 1) % window == 0 {
            let v = sled.body.velocity;
            let turned = last.cross(v).y.atan2(last.dot(v)).abs();
            if i * 2 >= steps {
                radii.push(v.length() * 0.1 / turned.max(1.0e-9));
            }
            last = v;
        }
    }
    let us = start.elapsed().as_secs_f64() * 1.0e6 / steps as f64;
    let mean = radii.iter().sum::<f64>() / radii.len() as f64;
    let sd = (radii.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / radii.len() as f64).sqrt();
    format!(
        "{:12} {edge:5.0} {speed:6.1} | {mean:7.2} +- {sd:5.2} {formula:7.2} {:5.2} | {:7.2} | {:6.0}  {:5.2}/{:5.2}/{:5.2} | {:4.2} | {:4.2} {us:6.0}",
        format!("{preset:?}"),
        mean / formula,
        slip / n,
        load / n,
        depth[0] / n * 1e3,
        depth[1] / n * 1e3,
        depth[2] / n * 1e3,
        grip / n,
        passes as f64 / steps as f64,
    )
}
