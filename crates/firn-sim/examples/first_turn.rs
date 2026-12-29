//! Compare one right turn on three kinds of snow, without a window or a GPU.
//! Run with cargo run --locked -p firn-sim --example first_turn
use firn_sim::glam::DVec3;
use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

fn main() {
    let start = Spawn {
        heading: DVec3::Z,
        speed: 12.0, // metres per second
        ..Spawn::default()
    };
    for snow in [
        SnowPreset::FirmGroomed,
        SnowPreset::ColdPowder,
        SnowPreset::Ice,
    ] {
        let hill = Plane::preset(15.0, snow); // degrees downhill along +Z
        let mut skier = Sim::new(&hill, start, Setup::default());
        println!("\n{snow:?}");
        println!(" time   x (+left)   downhill    speed    left / right load");
        for tick in 0..2000 {
            // Coast for half a second, roll onto the edges, then release.
            let seconds = f64::from(tick) * TICK;
            let steer = if (0.5..1.5).contains(&seconds) {
                0.65
            } else {
                0.0
            };
            let input = InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Default::default());
            skier.step(&hill, &input);
            let s = skier.snapshot();
            if s.tick.is_multiple_of(500) {
                println!(
                    "{:>4.1}s {:>9.2}m {:>9.2}m {:>6.2}m/s {:>6.0} / {:>4.0} N",
                    s.time,
                    s.com.x,
                    s.com.z,
                    s.velocity.length(),
                    s.skis[0].load,
                    s.skis[1].load
                );
            }
        }
    }
}
