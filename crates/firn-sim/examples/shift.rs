//! What the right stick does to a turn: `cargo run --release -p firn-sim --example shift`.
//! Turn of the path in 2 s, lean of the body and of the chest, and falls. `SET` changes gains.

#[path = "knobs/mod.rs"]
mod knobs;

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

fn main() {
    println!(
        "snow            slope m/s | left right | turned deg | lean deg | chest deg | m/s after | fell"
    );
    std::thread::scope(|all| {
        let threads = [
            (SnowPreset::SoftGroomed, SkiPreset::AllMountain),
            (SnowPreset::ColdPowder, SkiPreset::Powder),
            (SnowPreset::Ice, SkiPreset::AllMountain),
        ]
        .map(|(snow, ski)| all.spawn(move || turns(snow, ski)));
        for t in threads {
            print!("{}", t.join().unwrap());
        }
    });
    // From side to side, the right stick with the left one, against it, later or alone.
    println!("both sticks from side to side: falls of 24, without the right one first");
    let falls = std::thread::scope(|all| {
        [
            (SnowPreset::SoftGroomed, 20.0),
            (SnowPreset::SoftGroomed, 32.0),
            (SnowPreset::ColdPowder, 20.0),
            (SnowPreset::ColdPowder, 32.0),
            (SnowPreset::Ice, 20.0),
            (SnowPreset::Ice, 32.0),
            (SnowPreset::Crust, 20.0),
            (SnowPreset::Crust, 32.0),
        ]
        .map(|(snow, slope)| all.spawn(move || thrown(snow, slope)))
        .map(|t| t.join().unwrap())
    });
    println!(
        "{:?}",
        [0, 1, 2, 3, 4].map(|way| falls.iter().map(|f| f[way]).sum::<i32>())
    );
}

fn turns(snow: SnowPreset, ski: SkiPreset) -> String {
    let mut out = String::new();
    for (slope, speed) in [(18.0, 12.0), (30.0, 20.0)] {
        for (left, right) in [
            (0.0, 0.0),
            (0.0, 1.0),
            (0.5, 0.0),
            (0.5, 1.0),
            (0.5, -1.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (1.0, -1.0),
        ] {
            let hill = Plane::preset(slope, snow);
            let spawn = Spawn {
                heading: DVec3::Z,
                speed,
                ..Spawn::default()
            };
            let setup = Setup {
                ski,
                ..Setup::default()
            };
            let mut sim = Sim::with_tuning(&hill, spawn, setup, knobs::tuned());
            let hold = |l: f64, r: f64| {
                InputFrame::from_axes(l, 0.0, 0.0, 0.0, Buttons::default()).with_body(0.0, r)
            };
            for _ in 0..1000 {
                sim.step(&hill, &hold(0.0, 0.0));
            }
            let (mut lean, mut chest) = (0.0, 0.0);
            for i in 0..2000 {
                sim.step(&hill, &hold(left, right));
                if i >= 1000 {
                    let f = &sim.skier.control.sense;
                    lean += f.lean.to_degrees() / 1000.0;
                    let up = sim.skier.upper.pose.q * DVec3::Y;
                    chest += up.dot(f.right).atan2(up.dot(f.normal)).to_degrees() / 1000.0;
                }
            }
            let v = sim.skier.velocity();
            let turned = (-v.x).atan2(v.z).to_degrees();
            for _ in 0..2000 {
                sim.step(&hill, &hold(left, right));
            }
            out += &format!(
                "{:<15} {slope:>5} {speed:>3} | {left:>4} {right:>5} | {turned:>10.0} | {lean:>8.0} | {chest:>9.0} | {:>9.1} | {}\n",
                format!("{snow:?}"),
                v.length(),
                sim.fall().is_some(),
            );
        }
    }
    out
}

fn thrown(snow: SnowPreset, slope: f64) -> [i32; 5] {
    let speed = 0.83 * slope - 2.6;
    let mut falls = [0; 5];
    for beat in [500, 900, 1500] {
        for (way, fell) in falls.iter_mut().enumerate() {
            let hill = Plane::preset(slope, snow);
            let spawn = Spawn {
                heading: DVec3::Z,
                speed,
                ..Spawn::default()
            };
            let mut sim = Sim::with_tuning(&hill, spawn, Setup::default(), knobs::tuned());
            for i in 0..8000 {
                let side = |i: usize| {
                    if (i / beat).is_multiple_of(2) {
                        1.0
                    } else {
                        -1.0
                    }
                };
                let (l, r) = match way {
                    0 => (side(i), 0.0),
                    1 => (side(i), side(i)),
                    2 => (side(i), -side(i)),
                    3 => (side(i), side(i + beat / 2)),
                    _ => (0.0, side(i)),
                };
                let set = InputFrame::from_axes(l, 0.0, 0.0, 0.0, Buttons::default());
                sim.step(&hill, &set.with_body(0.0, r));
            }
            *fell += i32::from(sim.fall().is_some());
        }
    }
    falls
}
