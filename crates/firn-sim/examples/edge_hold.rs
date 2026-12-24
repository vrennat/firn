//! How much sideways force a ski holds at each edge angle, and what a barely
//! edged ski does at speed. The balance controller is built on these numbers.
//! `cargo run --release --example edge_hold`

use firn_sim::glam::DVec3;
use firn_sim::ski::{ExternalLoad, SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

const DT: f64 = 1.0e-3;
const PRESETS: [SnowPreset; 5] = [
    SnowPreset::ColdPowder,
    SnowPreset::SoftGroomed,
    SnowPreset::FirmGroomed,
    SnowPreset::Hardpack,
    SnowPreset::Ice,
];

fn sled(edge: f64) -> Sled {
    Sled::new(
        &SkiShape::preset(SkiPreset::AllMountain),
        90.0,
        edge,
        SnowTuning::default(),
        SolverTuning::default(),
    )
}

/// Heading held, sideways push rising 0.25 g a second. Returns push over
/// weight when the skis reach each slip speed.
fn hold(preset: SnowPreset, edge: f64, speed: f64) -> String {
    let plane = Plane::preset(0.0, preset);
    let mut s = sled(edge);
    s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
    let marks = [0.05, 0.3, 1.0, 2.0];
    let mut at = [f64::NAN; 4];
    let mut limit = f64::NAN;
    for i in 0..10_000 {
        let push = f64::from((i - 500).max(0)) * DT * 0.25;
        let f = s.body.pose.forward();
        let weight = 90.0 * 9.81;
        let v = s.body.velocity;
        let load = ExternalLoad {
            force: DVec3::X * push * weight + DVec3::Z * (speed - v.z) * 90.0 * 4.0,
            torque: DVec3::Y * (-4000.0 * f.x.atan2(f.z) - 300.0 * s.body.spin.y),
            ..ExternalLoad::default()
        };
        s.step_with(&plane, &load, DT);
        for (m, a) in marks.iter().zip(&mut at) {
            if a.is_nan() && i > 500 && v.x > *m {
                *a = push;
                if limit.is_nan() {
                    limit = (s.skis[0].report.side_limit + s.skis[1].report.side_limit) / weight;
                }
            }
        }
        if v.x > 2.5 {
            break;
        }
    }
    format!(
        "{:5.2} {:5.2} {:5.2} {:5.2} (limit {limit:5.2})",
        at[0], at[1], at[2], at[3]
    )
}

/// Free to turn. Returns sideways acceleration over g and slip angle.
fn free(preset: SnowPreset, edge: f64, speed: f64) -> String {
    let plane = Plane::preset(0.0, preset);
    let mut s = sled(edge);
    s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
    let (mut a, mut slip) = (0.0, 0.0);
    for i in 0..2500 {
        let before = s.body.velocity;
        s.step_towed(&plane, speed, DT);
        if i >= 1500 {
            let v = s.body.velocity;
            a += (before.cross(v).y / v.length() / DT / 9.81).abs() / 1000.0;
            let r = s.skis[0].report;
            slip += (r.slip_speed / r.forward_speed).atan().to_degrees() / 1000.0;
        }
    }
    format!("{a:5.2} g {slip:6.2} deg")
}

fn main() {
    std::thread::scope(|scope| {
        let jobs = PRESETS.map(|p| {
            scope.spawn(move || {
                let mut out = format!("{p:?}\n edge | held to slip 0.05/0.3/1/2 m/s (share of weight), and the reported limit | free turn at 8, 14, 22 m/s\n");
                for edge in [0.0, 2.0, 5.0, 10.0, 20.0, 35.0, 50.0] {
                    out += &format!("{edge:5} | {} |", hold(p, edge, 12.0));
                    for v in [8.0, 14.0, 22.0] {
                        out += &format!(" {} |", free(p, edge, v));
                    }
                    out.push('\n');
                }
                out
            })
        });
        for j in jobs {
            println!("{}", j.join().unwrap());
        }
    });
}
