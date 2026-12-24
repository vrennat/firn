//! Steering torque needed to run an edged ski straight while the slope pulls it
//! sideways: `cargo run --release --example yaw_hold -- [edge] [push] [speed]`.

use firn_sim::glam::DVec3;
use firn_sim::ski::{ExternalLoad, SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

fn main() {
    let arg = |i: usize, d: f64| {
        std::env::args()
            .nth(i)
            .and_then(|a| a.parse().ok())
            .unwrap_or(d)
    };
    let (edge, push, speed) = (arg(1, 30.0), arg(2, 0.466), arg(3, 8.0));
    println!(
        "edge {edge} push {push} g at {speed} m/s, 87 kg on two skis: snow's yaw torque into the turn, N m"
    );
    println!("  skid  | load moved back by 0 / 0.1 / 0.2 m, then forward 0.1 (slip m/s)");
    for snow in [
        SnowPreset::FirmGroomed,
        SnowPreset::SoftGroomed,
        SnowPreset::Ice,
        SnowPreset::ColdPowder,
    ] {
        for skid in [-10.0f64, -5.0, 0.0, 2.0, 5.0, 10.0, 20.0] {
            let mut line = format!("{snow:?} {skid:4} |");
            for back in [0.0, 0.1, 0.2, -0.1] {
                let plane = Plane::preset(0.0, snow);
                let mut s = Sled::new(
                    &SkiShape::preset(if snow == SnowPreset::ColdPowder {
                        SkiPreset::Powder
                    } else {
                        SkiPreset::AllMountain
                    }),
                    87.0,
                    edge,
                    SnowTuning::default(),
                    SolverTuning::default(),
                );
                s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
                let w = 87.0 * 9.81;
                let (mut sum, mut slip, mut n) = (0.0, 0.0, 0.0);
                for i in 0..1500 {
                    let v = s.body.velocity;
                    let travel = v.normalize_or(DVec3::Z);
                    let h = s.body.pose.forward();
                    // Heading relative to travel, positive into the right turn.
                    let now = travel.cross(h).y;
                    let yaw = 6000.0 * (now + skid.to_radians().sin()) + 300.0 * s.body.spin.y;
                    let load = ExternalLoad {
                        force: DVec3::X * push * w * (f64::from(i) / 300.0).min(1.0)
                            + travel * (speed - v.length()) * 400.0,
                        torque: -DVec3::Y * yaw - s.body.pose.left() * (back * w),
                        ..ExternalLoad::default()
                    };
                    s.step_with(&plane, &load, 1.0e-3);
                    if i > 900 {
                        // The external torque balances the snow's.
                        sum += yaw;
                        slip += s.skis[0].report.slip_speed;
                        n += 1.0;
                    }
                }
                line += &format!(" {:7.0} ({:5.2})", -sum / n, slip / n);
            }
            println!("{line}");
        }
    }
}
