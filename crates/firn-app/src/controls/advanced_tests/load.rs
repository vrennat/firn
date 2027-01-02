use super::*;
use firn_sim::{snow::SnowPreset, test_hill::Plane};

struct Turn {
    end: Snapshot,
    arc: f64,
    lean: f64,
    early: f64,
}

fn run(
    layout: SkiControls,
    hz: i32,
    slope: f64,
    snow: SnowPreset,
    speed: f64,
    end: i32,
    pad: impl std::ops::Fn(i32) -> PadSnapshot,
) -> Turn {
    let hill = Plane::preset(slope, snow);
    let start = Spawn {
        x: 0.,
        z: 0.,
        speed,
        heading: DVec3::Z,
    };
    let mut sim = Sim::new(&hill, start, Setup::default());
    let mut controls = test_controls(HashSet::new());
    let mut tick = 0;
    let downhill = DVec3::new(0., -slope.to_radians().sin(), slope.to_radians().cos());
    let heading = |v: DVec3| v.x.atan2(v.dot(downhill));
    let mut entry = 0.;
    let mut length = 0.;
    let mut arc = 0.;
    let mut lean = 0_f64;
    let mut early = 0.;
    for frame in 1..=hz * end / 1000 {
        let until = (frame * 1000 + hz / 2) / hz;
        let s = sim.snapshot();
        let opts = InputOptions {
            layout,
            ski_edge: (s.skis[0].edge_angle + s.skis[1].edge_angle) * 0.5,
            aloft: s.mode == SkierMode::Airborne,
            ..ride()
        };
        let input = controls
            .frame_with_pad(pad(tick), (until - tick) as f64 * 0.001, opts)
            .0;
        while tick < until {
            let previous = sim.snapshot().com;
            sim.step(&hill, &input);
            tick += 1;
            let s = sim.snapshot();
            assert_eq!(s.mode, SkierMode::Skiing);
            if tick == 500 {
                entry = heading(s.velocity);
            }
            if (501..=1500).contains(&tick) && slope > 0. {
                length += s.com.distance(previous);
                lean = lean.max(sim.skier.control.sense.lean.abs());
                if tick == 800 {
                    early = (heading(s.velocity) - entry).abs();
                }
                if tick == 1500 {
                    arc = length / (heading(s.velocity) - entry).abs();
                }
            }
        }
        sim.spray.drain_new();
        sim.marks.drain();
    }
    Turn {
        end: sim.snapshot().clone(),
        arc,
        lean,
        early,
    }
}

#[test]
fn both_layouts_carve_the_same_line_and_roll_off_the_edge_together() {
    for snow in [
        SnowPreset::FirmGroomed,
        SnowPreset::WindPacked,
        SnowPreset::ColdPowder,
        SnowPreset::Ice,
    ] {
        for (hz, sign) in [(60, 1.), (120, -1.)] {
            for mph in [35., 60., 80.] {
                let [classic, advanced] =
                    [SkiControls::Classic, SkiControls::Advanced].map(|layout| {
                        run(layout, hz, 14., snow, mph * 0.44704, 1750, |tick| {
                            PadSnapshot {
                                lx: if (500..1500).contains(&tick) {
                                    sign
                                } else {
                                    0.
                                },
                                ..Default::default()
                            }
                        })
                    });
                assert!(classic.early > 0. && classic.arc.is_finite() && classic.lean > 0.);
                assert_eq!(
                    (classic.early, classic.arc, classic.lean),
                    (advanced.early, advanced.arc, advanced.lean)
                );
                assert_eq!(classic.end.velocity, advanced.end.velocity);
                assert_eq!(classic.end.com, advanced.end.com);
            }
        }
    }
}

#[test]
fn squeezing_and_releasing_the_brake_cannot_add_speed_on_flat_snow() {
    for hz in [60, 120] {
        let [plain, braked] = [false, true].map(|braking| {
            run(
                SkiControls::Advanced,
                hz,
                0.,
                SnowPreset::FirmGroomed,
                18.,
                3000,
                |tick| PadSnapshot {
                    lt: f64::from(braking && tick < 2000 && tick % 500 < 250),
                    ..Default::default()
                },
            )
            .end
        });
        assert!(braked.velocity.length() < plain.velocity.length());
        assert!(braked.com.z < plain.com.z);
    }
}
