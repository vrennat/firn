//! Compare skis and equipped mass independently on fresh snow.
//! Run with cargo run --release -p firn-sim --example sizes
use firn_sim::{
    glam::DVec3,
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset,
    skier::{SkierSize, SkierTuning},
    snow::SnowPreset,
    test_hill::Plane,
};

fn main() {
    println!("snow,speed,ski,kg,depth_mm,turn_deg,fell");
    for snow in [SnowPreset::FirmGroomed, SnowPreset::ColdPowder] {
        let hill = Plane::preset(20.0, snow);
        for speed in [10., 13., 16.] {
            let spawn = Spawn {
                x: 0.,
                z: 0.,
                heading: DVec3::Z,
                speed,
            };
            for ski in SkiPreset::ALL {
                for size in SkierSize::ALL {
                    let kg = size.kg();
                    let setup = Setup {
                        ski,
                        ..Default::default()
                    };
                    let tune = SkierTuning {
                        size,
                        ..Default::default()
                    };
                    let mut sim = Sim::with_tuning(&hill, spawn, setup, tune);
                    assert!((sim.skier.mass() - kg).abs() < 1e-9);
                    let mut depth = 0.;
                    let turn = InputFrame::from_axes(1., 0., 0., 0., Buttons::default());
                    for tick in 0..2000 {
                        let input = if tick < 1000 {
                            InputFrame::default()
                        } else {
                            turn
                        };
                        sim.step(&hill, &input);
                        if sim.fall().is_some() {
                            depth = f64::NAN;
                            break;
                        }
                        if (500..1000).contains(&tick) {
                            for ski in &sim.skier.skis {
                                // 500 ticks x two skis, metres to millimetres.
                                depth += ski.report.depth_mid;
                            }
                        }
                    }
                    let v = sim.snapshot().velocity;
                    println!(
                        "{snow:?},{speed},{ski:?},{kg},{depth:.2},{:.2},{}",
                        -v.x.atan2(v.z).to_degrees(),
                        sim.fall().is_some()
                    );
                }
            }
        }
    }
}
