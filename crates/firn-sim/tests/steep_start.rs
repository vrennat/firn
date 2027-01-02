//! A slow start across a very steep groomed face.

use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::SkierMode;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;
use glam::DVec3;

/// How much the skis swing to and fro, deg/s: what the turn rate does from one 16 ms
/// to the next beyond a steady change, over a few starts.
fn shaking(tune: &SkierTuning) -> f64 {
    let (mut sum, mut count) = (0.0, 0.0);
    for (slope, speed, side) in [
        (51.0, 3.0, 1.0),
        (53.0, 4.0, 1.0),
        (53.0, 4.0, -1.0),
        (53.0, 5.0, 1.0),
        (55.0, 3.5, -1.0),
        (55.0, 4.5, 1.0),
    ] {
        let hill = Plane::preset(slope, SnowPreset::FirmGroomed);
        let spawn = Spawn {
            x: 0.0,
            z: 0.0,
            heading: DVec3::new(side, 0.0, 0.0),
            speed,
        };
        let mut sim = Sim::with_tuning(&hill, spawn, Setup::default(), tune.clone());
        let mut rate = Vec::new();
        for tick in 0..1500 {
            sim.step(&hill, &InputFrame::default());
            assert_eq!(
                sim.snapshot().mode,
                SkierMode::Skiing,
                "fell at {slope} degrees"
            );
            if tick >= 200 && tick % 16 == 0 {
                rate.push(sim.skier.control.sense.yaw_rate.to_degrees());
            }
        }
        for w in rate.windows(3) {
            sum += (w[0] - 2.0 * w[1] + w[2]).powi(2);
            count += 1.0;
        }
    }
    f64::sqrt(sum / count)
}

#[test]
fn skis_do_not_shake_in_a_slow_start_across_a_very_steep_face() {
    let tune = SkierTuning::default();
    let mut loose = tune.clone();
    loose.perched_damp = loose.boot_damp;
    let (now, without) = (shaking(&tune), shaking(&loose));
    assert!(now < 0.85 * without, "{now:.1} against {without:.1} deg/s");
}
