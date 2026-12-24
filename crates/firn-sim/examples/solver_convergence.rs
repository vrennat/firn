//! cargo run --release -p firn-sim --example solver_convergence
//! Same tow and 100 ms arc windows as tests/sled.rs, with peak forces.
//! Compare one change at a time against the 1 kHz, 20 mm, 8 element row.

use firn_sim::glam::DVec3;
use firn_sim::math::{G, atan2, cos, sqrt, tan};
use firn_sim::ski::{SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

fn main() {
    println!("surface,edge_deg,hz,slice_mm,elements_per_end,radius_m,arc_sd_m,peak_N,late_peak_N");
    for surface in [
        SnowPreset::SoftGroomed,
        SnowPreset::FirmGroomed,
        SnowPreset::Ice,
        SnowPreset::ColdPowder,
        SnowPreset::Crust,
    ] {
        for edge in [30.0, 45.0, 50.0] {
            for (hz, mm, elements) in [
                (1000, 20, 8),
                (2000, 20, 8),
                (500, 20, 8),
                (1000, 10, 8),
                (1000, 25, 8),
                (1000, 30, 8),
                (1000, 20, 16),
            ] {
                run(surface, edge, hz, mm, elements);
            }
        }
    }
}

fn run(surface: SnowPreset, edge: f64, hz: usize, mm: u32, elements: usize) {
    let plane = Plane::preset(0.0, surface);
    let shape = SkiShape::preset(SkiPreset::Carver);
    let angle = edge.to_radians();
    let radius = shape.radius * cos(angle);
    let speed = sqrt(0.5 * G * radius * tan(angle));
    let solver = SolverTuning {
        elements,
        slice: f64::from(mm) * 0.001,
        ..SolverTuning::default()
    };
    let mut sled = Sled::new(&shape, 90.0, edge, SnowTuning::default(), solver);
    sled.place(&plane, 0.0, 0.0, DVec3::Z, speed);

    let dt = 1.0 / hz as f64;
    let mut last = sled.body.velocity;
    let (mut peak, mut late_peak) = (0.0_f64, 0.0_f64);
    let mut radii = [0.0; 20];
    for window in 0..40 {
        for _ in 0..hz / 10 {
            sled.step_towed(&plane, speed, dt);
            let force = (sled.skis[0].report.force + sled.skis[1].report.force).length();
            assert!(force.is_finite());
            peak = peak.max(force);
            if window >= 20 {
                late_peak = late_peak.max(force);
            }
        }
        let v = sled.body.velocity;
        if window >= 20 {
            let turned = atan2(last.cross(v).y, last.dot(v)).abs();
            radii[window - 20] = v.length() * 0.1 / turned.max(1.0e-9);
        }
        last = v;
    }
    let mean = radii.iter().sum::<f64>() / radii.len() as f64;
    let sd = sqrt(radii.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / radii.len() as f64);
    assert!(mean.is_finite() && sd.is_finite());
    println!("{surface:?},{edge},{hz},{mm},{elements},{mean:.6},{sd:.6},{peak:.6},{late_peak:.6}");
}
