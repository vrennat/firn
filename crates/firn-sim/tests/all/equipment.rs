//! Matched runs. Only the skis change between the two riders.
use firn_sim::{
    glam::DVec3,
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset::{self, FlatTail, TwinTip, UltraCompact},
    snow::SnowPreset,
    terrain::Terrain,
    test_hill::Plane,
};

fn rider(hill: &Plane, speed: f64, ski: SkiPreset) -> Sim {
    Sim::new(
        hill,
        Spawn {
            speed,
            heading: DVec3::Z,
            ..Default::default()
        },
        Setup {
            ski,
            ..Default::default()
        },
    )
}

#[test]
fn short_skis_turn_more_tightly_at_low_speed_then_slip_under_load() {
    let hill = Plane::preset(5., SnowPreset::FirmGroomed);
    let turn = |ski, speed| {
        let mut sim = rider(&hill, speed, ski);
        let mut slip = 0.;
        for ms in 0..2300 {
            let steer = if ms >= 1300 { 0.8 } else { 0. };
            sim.step(
                &hill,
                &InputFrame::from_axes(steer, 0., 0., 0., Buttons::default()),
            );
            assert!(sim.fall().is_none(), "{ski:?} at {ms} ms");
            if ms >= 1800 {
                for foot in &sim.snapshot().skis {
                    slip += foot.slip_speed.abs() / 1000.;
                }
            }
        }
        let v = sim.snapshot().velocity;
        (v.x.atan2(v.z).abs().to_degrees(), slip)
    };
    let short = turn(UltraCompact, 6.);
    let long = turn(TwinTip, 6.);
    assert!(short.0 > long.0 + 10., "{short:?} vs {long:?}");
    let short = turn(UltraCompact, 10.);
    let long = turn(TwinTip, 10.);
    assert!(short.1 > long.1 + 0.3, "{short:?} vs {long:?}");
}

#[test]
fn the_leading_tail_changes_how_the_ski_floats_in_switch() {
    let hill = Plane::preset(18., SnowPreset::ColdPowder);
    let backwards = |ski, speed| {
        let mut sim = rider(&hill, speed, ski);
        let mut tail = 0.;
        let mut depth = 0.;
        for ms in 0..2300 {
            let button = if ms == 500 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let steer = if (500..600).contains(&ms) { 0.2 } else { 0. };
            sim.step(&hill, &InputFrame::from_axes(steer, 0., 0., 0., button));
            assert!(sim.fall().is_none(), "{ski:?} at {ms} ms");
            if ms >= 1800 {
                for foot in &sim.snapshot().skis {
                    let node = foot.nodes[0];
                    let p = foot.pose.point(DVec3::new(0., node.height, node.s));
                    tail += (p.y - hill.height(p.x, p.z)) / 1000.;
                    depth += foot.sinkage / 1000.;
                }
            }
        }
        let s = sim.snapshot();
        let heading = s.boots[0].forward() + s.boots[1].forward();
        assert!(heading.normalize().dot(s.velocity.normalize()) < -0.9);
        (tail, depth)
    };
    let twin = backwards(TwinTip, 12.);
    let flat = backwards(FlatTail, 12.);
    assert!(twin.0 > flat.0 + 0.05, "{twin:?} vs {flat:?}");
    assert!(twin.1 < flat.1 - 0.005, "{twin:?} vs {flat:?}");
    // The shortest running surface used to dive during the pivot.
    for speed in [16., 20.] {
        backwards(UltraCompact, speed);
    }
}
