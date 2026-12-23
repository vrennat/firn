//! Prints what the sled does: `cargo run --release --example sled -- <preset> <edge> <speed>`.

use firn_sim::glam::DVec3;
use firn_sim::ski::{SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let number = |i: usize, d: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(d);
    let preset = SnowPreset::ALL[number(1, 4.0) as usize];
    let edge = number(2, 45.0);
    let speed = number(3, 8.0);
    let slope = number(4, 0.0);
    let dt = 1.0 / number(5, 1000.0);
    let plane = Plane::preset(slope, preset);
    let mut sled = Sled::new(
        &SkiShape::preset(SkiPreset::Carver),
        90.0,
        edge,
        SnowTuning::default(),
        SolverTuning::default(),
    );
    sled.place(&plane, 0.0, 0.0, DVec3::Z, speed);
    sled.skis[0].record_trace = true;
    println!("{preset:?} edge {edge} speed {speed} slope {slope}");
    let start = std::time::Instant::now();
    let steps = (4.0 / dt) as usize;
    let mut passes = 0;
    for i in 0..steps {
        passes += sled.step(&plane, dt);
        if i % (steps / 20) == 0 || i < 5 {
            let v = sled.body.velocity;
            let w = sled.body.spin.dot(sled.body.pose.up());
            let (a, b) = (sled.skis[0].report, sled.skis[1].report);
            println!(
                "t {:5.3} v {:5.2} R {:7.2} slip {:5.2} | L {:6.0} side {:6.0} e {:6.2}/{:5.2}/{:5.2} mm grip {:4.2} | R {:6.0} {:6.0} | y {:7.4} it {}",
                (i + 1) as f64 * dt,
                v.length(),
                v.length() / w.abs().max(1.0e-6),
                a.slip_speed,
                a.load,
                a.side,
                a.depth_front * 1e3,
                a.depth_mid * 1e3,
                a.depth_back * 1e3,
                a.grip_used,
                b.load,
                b.side,
                sled.body.pose.p.y,
                a.iterations,
            );
        }
        if !v_ok(&sled) {
            println!("blew up at {i}");
            break;
        }
    }
    let t = start.elapsed().as_secs_f64();
    for p in sled.skis[0].trace.iter().step_by(4) {
        println!(
            "s {:6.3} F {:7.0} grip {:7.0} lat {:7.0} / {:6.0} depth {:6.2} mm {}{}{}",
            p.s,
            p.force,
            p.grip,
            p.lateral,
            p.capacity,
            p.depth * 1e3,
            if p.loading { "L" } else { "-" },
            if p.slipping { "S" } else { "-" },
            if p.failed { "F" } else { "-" },
        );
    }
    println!(
        "{:.1} us a tick, {:.2} passes, tiles {}, net mass {:.2e}",
        t * 1e6 / steps as f64,
        passes as f64 / steps as f64,
        sled.tiles.len(),
        sled.tiles.net_mass()
    );
}

fn v_ok(sled: &Sled) -> bool {
    sled.body.velocity.is_finite() && sled.body.velocity.length() < 200.0
}
