//! Into a heap of loose snow behind a finish.
use firn_sim::{
    glam::{DVec2, DVec3},
    heap::Heap,
    input::InputFrame,
    sim::{FallCause, Setup, Sim, Spawn, TICK},
    snapshot::SkierMode,
    snow::SnowPreset,
    test_hill::Plane,
};

/// The slopes behind the finishes: the gentlest, one between and the steepest.
const SLOPES: [f64; 3] = [10.2, 20., 28.7];

#[derive(Debug)]
struct Dive {
    fell: Option<FallCause>,
    /// Speed as the skier came in, and 15 m after that or at the end, m/s.
    speed: [f64; 2],
    /// Metres from the front of the heap to where they came to rest, if they did.
    rest: Option<f64>,
    /// The highest the body got over the snow, m.
    high: f64,
}

fn dive(slope: f64, speed: f64, across: f64) -> Dive {
    let hill = Plane::preset(slope, SnowPreset::FirmGroomed);
    let spawn = Spawn {
        x: across,
        z: 0.,
        heading: DVec3::Z,
        speed,
    };
    let mut sim = Sim::new(&hill, spawn, Setup::default());
    sim.heap = Some(Heap {
        at: DVec2::new(0., 12.),
        way: DVec2::Y,
    });
    let mut d = Dive {
        fell: None,
        speed: [0.; 2],
        rest: None,
        high: 0.,
    };
    for _ in 0..8000 {
        sim.step(&hill, &InputFrame::default());
        let s = sim.snapshot();
        let v = s.velocity.length();
        if s.com.z < 7. {
            d.speed[0] = v;
        } else if s.com.z < 22. {
            d.speed[1] = v;
        } else {
            break;
        }
        if s.mode == SkierMode::Crashed {
            d.fell = d.fell.or(sim.fall_cause());
        }
        let ground = -s.com.z * firn_sim::math::tan(slope.to_radians());
        d.high = d.high.max(s.com.y - ground);
        if s.com.z > 7. && v < 0.5 {
            d.rest = Some(s.com.z - 7.);
            break;
        }
    }
    d
}

#[test]
fn slow_skiers_stop_on_their_feet_and_fast_ones_go_over_inside_it() {
    let mut wrong = vec![];
    for slope in SLOPES {
        for speed in [4., 8., 11., 16., 20., 25., 32.] {
            for across in [0., 3.] {
                let d = dive(slope, speed, across);
                let line = format!("{slope} deg, {speed} m/s, {across} m across: {d:?}");
                let fast = d.speed[0] > 13.5;
                let slow = d.speed[0] < 11.5;
                // The heap is 10 m long.
                let held = d.rest.is_some_and(|far| far < 9.);
                let as_meant = match d.fell {
                    None => !fast,
                    Some(cause) => !slow && cause == FallCause::Heap,
                };
                if !(held && as_meant && d.high < 3.) {
                    wrong.push(line);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn whoever_goes_round_it_notices_nothing() {
    let hill = Plane::preset(20., SnowPreset::FirmGroomed);
    let run = |heap| {
        let spawn = Spawn {
            x: 9.,
            z: 0.,
            heading: DVec3::Z,
            speed: 20.,
        };
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        sim.heap = heap;
        for _ in 0..(1.5 / TICK) as usize {
            sim.step(&hill, &InputFrame::default());
        }
        sim.snapshot().com
    };
    let heap = Heap {
        at: DVec2::new(0., 12.),
        way: DVec2::Y,
    };
    assert_eq!(run(Some(heap)), run(None));
}
