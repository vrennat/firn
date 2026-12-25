//! How the skis answer the stick: `cargo run --release -p firn-sim --example stick`.
//! The edge angle, how fast the path turns and the lean of the body, over time, after the stick goes over, and
//! after it goes from one side to the other. `SET` changes gains.

#[path = "knobs/mod.rs"]
mod knobs;

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

const AT: [usize; 11] = [50, 100, 150, 200, 300, 400, 600, 800, 1000, 1400, 1900];

/// Edge angle, degrees, turn rate of the path, degrees/s, and lean of the body, degrees,
/// each millisecond, and the fastest the chest turns, turns against the skis and tips,
/// degrees/s.
fn trace(
    slope: f64,
    snow: SnowPreset,
    speed: f64,
    stick: f64,
    from: f64,
) -> (Vec<[f64; 3]>, [f64; 3]) {
    let hill = Plane::preset(slope, snow);
    let spawn = Spawn {
        heading: DVec3::Z,
        speed,
        ..Spawn::default()
    };
    let setup = Setup {
        ski: SkiPreset::AllMountain,
        ..Setup::default()
    };
    let mut sim = Sim::with_tuning(&hill, spawn, setup, knobs::tuned());
    let hold = |s: f64| InputFrame::from_axes(s, 0.0, 0.0, 0.0, Buttons::default());
    for _ in 0..1000 {
        sim.step(&hill, &hold(from));
    }
    let way = |s: &Sim| {
        let v = s.skier.velocity();
        (-v.x).atan2(v.z).to_degrees()
    };
    let (mut out, mut ways, mut chest) = (vec![], vec![way(&sim)], [0.0f64; 3]);
    for _ in 0..2000 {
        sim.step(&hill, &hold(stick));
        let e = sim.skier.control.sense.edge;
        ways.push(way(&sim));
        let n = ways.len();
        let back = n.saturating_sub(81);
        let rate = (ways[n - 1] - ways[back]) / ((n - 1 - back) as f64 * TICK);
        let lean = sim.skier.control.sense.lean.to_degrees();
        let f = &sim.skier.control.sense;
        let (spin, turn) = (sim.skier.upper.spin, -f.yaw_rate);
        let about = spin.dot(f.normal);
        for (most, now) in chest
            .iter_mut()
            .zip([about, about - turn, spin.dot(f.heading)])
        {
            *most = most.max(now.abs().to_degrees());
        }
        out.push([(0.5 * (e[0] + e[1])).to_degrees(), rate, lean]);
    }
    (out, chest)
}

fn main() {
    println!(
        "ms after the stick moves:          {}  | 90% of the end",
        AT.map(|t| format!("{t:5}")).join("")
    );
    for (name, slope, snow) in [
        ("firm", 12.0, SnowPreset::FirmGroomed),
        ("firm", 25.0, SnowPreset::FirmGroomed),
        ("ice", 20.0, SnowPreset::Ice),
        ("powder", 25.0, SnowPreset::SettledPowder),
    ] {
        for speed in [9.0, 16.0] {
            for (stick, from) in [(0.6, 0.0), (1.0, 0.0), (1.0, -1.0)] {
                let (t, chest) = trace(slope, snow, speed, stick, from);
                for (k, what) in ["edge", "turn", "lean"].iter().enumerate() {
                    let end = t[1500..].iter().map(|r| r[k]).sum::<f64>() / 500.0;
                    let when = t.iter().position(|r| r[k] / end > 0.9).unwrap_or(9999);
                    println!(
                        "{name:6} {slope:2} deg {speed:2} m/s {from:4.1} > {stick:.1} {what} {}  | {end:4.0}, {when} ms",
                        AT.map(|i| format!("{:5.0}", t[i][k])).join("")
                    );
                }
                let end = t[1500..].iter().map(|r| r[1]).sum::<f64>() / 500.0;
                let good = t.iter().position(|r| r[1] / end > 0.7).unwrap_or(1400);
                let least = t[good.min(1399)..1400].iter().map(|r| r[1] / end);
                let least = least.fold(f64::MAX, f64::min);
                let [turns, against, tips] = chest;
                println!(
                    "{:18}turn 70% after {good} ms, then at least {:.0}%; chest at most {turns:.0}/s, {against:.0}/s against the skis, tips {tips:.0}/s",
                    "",
                    least * 100.0
                );
            }
        }
    }
}
