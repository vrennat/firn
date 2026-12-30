use super::*;
use firn_sim::{
    sim::{Setup, Sim, Spawn},
    snapshot::{SimEvent, SkierMode, Snapshot},
    test_hill::{Lane, TestHill},
};
use glam::DVec3;

fn ride() -> InputOptions {
    InputOptions {
        riding: true,
        layout: SkiControls::Carve,
        ..Default::default()
    }
}

#[test]
fn pressure_follows_the_outside_foot_and_the_bumper_always_brakes() {
    let mut c = test_controls(HashSet::new());
    let mut sample = |pad, opt| c.frame_with_pad(pad, 1. / 60., opt);
    for sign in [-1., 1.] {
        for lx in [0., 0.10, 0.20, 0.35, 0.65, 1.] {
            let mut lean = 0.;
            for lt in [0., 0.35, 0.7, 1.] {
                let p = PadSnapshot {
                    lx: lx * sign,
                    lt,
                    rt: 0.8,
                    ..Default::default()
                };
                let a = sample(p, ride()).0;
                assert_eq!((a.slow, a.slide()), (0, 0.));
                if lx <= 0.10 || lt == 0. {
                    assert_eq!((a.side, a.pressure), (0, 0));
                } else {
                    assert!(a.steer() * sign > 0. && a.side() * sign > lean);
                    assert!(a.pressure() * sign < 0.);
                    lean = a.side() * sign;
                }
                let switch = sample(
                    p,
                    InputOptions {
                        backwards: true,
                        ..ride()
                    },
                )
                .0;
                assert_eq!(
                    switch,
                    InputFrame {
                        pressure: -a.pressure,
                        ..a
                    }
                );
                let brake = PadSnapshot { rb: true, ..p };
                let (stop, _, menu) = sample(brake, ride());
                assert_eq!((stop.slow(), stop.pressure()), (1., 0.));
                assert_eq!(stop.slide() != 0., lx >= 0.65);
                assert!(!menu.camera_cycle);
                sample(PadSnapshot::default(), ride());
                let straight = sample(brake, ride()).0;
                let classic = sample(
                    PadSnapshot { lt: 1., ..p },
                    InputOptions {
                        layout: SkiControls::Classic,
                        ..ride()
                    },
                )
                .0;
                assert_eq!(straight, classic);
                assert_eq!(a.go, classic.go);
            }
        }
    }
    let up = PadSnapshot {
        dpad_up: true,
        ..Default::default()
    };
    assert!(sample(up, ride()).2.camera_cycle);
    let map = PadSnapshot {
        lt: 1.,
        lx: 1.,
        dpad_left: true,
        ..Default::default()
    };
    let (zoom, _, menu) = sample(map, ride());
    assert!(menu.mountain_map);
    assert_eq!((zoom.slow(), zoom.pressure(), zoom.side()), (1., 0., 0.));
}

fn drive(
    start: Spawn,
    hz: i32,
    millis: i32,
    mut pad: impl FnMut(i32) -> PadSnapshot,
    mut trace: impl FnMut(&Snapshot),
) -> Snapshot {
    let hill = TestHill::with_obstacles(Vec::new());
    let mut c = test_controls(HashSet::new());
    let mut sim = Sim::new(&hill, start, Setup::default());
    let mut tick = 0;
    for frame in 1..=hz * millis / 1000 {
        let s = sim.snapshot();
        let aloft = s.mode == SkierMode::Airborne
            || s.mode == SkierMode::Skiing && s.skis.iter().all(|k| k.load < 1.);
        let until = (frame * 1000 + hz / 2) / hz;
        let dt = f64::from(until - tick) * 0.001;
        let input = c
            .frame_with_pad(pad(tick), dt, InputOptions { aloft, ..ride() })
            .0;
        while tick < until {
            sim.step(&hill, &input);
            tick += 1;
            trace(sim.snapshot());
        }
        sim.spray.drain_new();
        sim.marks.drain();
    }
    sim.snapshot().clone()
}

#[test]
fn a_pop_keeps_its_carve_until_each_stick_axis_releases_or_reverses() {
    let mut c = test_controls(HashSet::new());
    let mut frame = |p, aloft| {
        c.frame_with_pad(p, 1. / 60., InputOptions { aloft, ..ride() })
            .0
    };
    let lean = PadSnapshot {
        lt: 1.,
        lx: 0.7,
        ly: 0.7,
        ..Default::default()
    };
    let crouch = frame(PadSnapshot { ry: -1., ..lean }, false);
    assert!(crouch.steer() > 0.6 && crouch.body() == -1.);
    let pop = frame(PadSnapshot { ry: 1., ..lean }, false);
    assert!(pop.steer() < 0.6 && pop.stance() < 0.6 && pop.body() == 1.);
    assert_eq!(frame(lean, true), InputFrame::default());
    let brush = frame(lean, false);
    assert!(brush.steer() < 0.6 && brush.stance() < 0.6 && brush.side() < 0.6);
    assert_eq!(frame(PadSnapshot { rx: -1., ..lean }, false).side(), -1.);
    let held = PadSnapshot { lt: 0., ..lean };
    assert_eq!(frame(held, true), InputFrame::default());
    let reverse = frame(PadSnapshot { lx: -0.7, ..held }, true);
    assert!(reverse.steer() < -0.6 && reverse.stance == 0);
    frame(PadSnapshot::default(), true);
    let grab = frame(PadSnapshot { rx: -1., ..held }, true);
    assert!(grab.steer() > 0.6 && grab.stance() > 0.6 && grab.side() == -1.);
}

#[test]
fn a_deeper_pull_tightens_the_line_without_skidding() {
    let start = Spawn {
        x: Lane::Groomed.centre(),
        z: 60.,
        speed: 18.,
        heading: DVec3::Z,
    };
    for (hz, sign) in [(60, 1.), (120, -1.)] {
        let mut last = 0.;
        for lt in [0., 0.35, 0.7, 1.] {
            let pad = |tick| PadSnapshot {
                lt,
                lx: if tick < 500 { 0. } else { sign * 0.65 },
                ..Default::default()
            };
            let mut slip = 0.;
            let mut samples = 0;
            let end = drive(start, hz, 1500, pad, |s| {
                if s.tick > 500 {
                    for ski in &s.skis {
                        if ski.load > 1. {
                            slip += ski.slip_speed.abs();
                            samples += 1;
                        }
                    }
                }
            });
            let v = end.velocity;
            let heading = sign * (-v.x).atan2(v.z).to_degrees();
            assert!(
                heading > last + 0.2,
                "{hz} Hz at {lt}: {heading} after {last}"
            );
            assert!(end.mode == SkierMode::Skiing && v.length() > 18.);
            assert!(
                slip < f64::from(samples),
                "{slip} over {samples} ski contacts"
            );
            last = heading;
        }
    }
}

#[test]
fn braking_into_a_loaded_turn_stops_on_the_groomed_lane() {
    let start = Spawn {
        x: Lane::Groomed.centre(),
        z: 60.,
        speed: 18.,
        heading: DVec3::Z,
    };
    for sign in [-1., 1.] {
        let pad = |tick| PadSnapshot {
            lt: 1.,
            lx: sign
                * match tick {
                    0..500 => 0.,
                    500..1200 => 0.65,
                    _ => 1.,
                },
            rb: tick >= 1200,
            ..Default::default()
        };
        let mut from = None;
        let mut distance = None;
        let end = drive(start, 60, 4500, pad, |s| {
            if s.tick == 1200 {
                from = Some(s.com);
            } else if s.velocity.length() < 1. && distance.is_none() {
                distance = from.map(|at| s.com.distance(at));
            }
        });
        assert!(distance.is_some_and(|d| d < 35.), "{sign}: {distance:?}");
        assert_eq!(end.mode, SkierMode::Skiing);
    }
}

#[test]
fn a_carve_carries_over_the_lip_but_a_deliberate_windup_still_spins() {
    let start = Spawn {
        x: Lane::Drop.centre(),
        z: 190.,
        speed: 16.,
        heading: DVec3::Z,
    };
    // At 120 Hz the back-left diagonal briefly puts a ski back on the
    // lip, which used to turn a weight shift into a one-frame mute.
    for (hz, sign) in [(60, 1), (120, -1)] {
        for (lt, from, x, y) in [
            (1., 1500, 0.96, 0.),
            (0.7, 1680, 0.96, 0.),
            (1., 1680, 0.7, -0.7),
            (0., 1700, 0.96, 0.),
        ] {
            let (mut jumped, mut touched, mut trick) = (false, false, None);
            let pad = |tick| {
                let held = (from..2300).contains(&tick);
                PadSnapshot {
                    lt,
                    lx: if held { x * f64::from(sign) } else { 0. },
                    ly: if held { y } else { 0. },
                    ry: match tick {
                        1180..1600 => -0.99,
                        1600..1710 => 0.98,
                        _ => 0.,
                    },
                    ..Default::default()
                }
            };
            let end = drive(start, hz, 4000, pad, |s| {
                assert!(s.trick.grab.is_none());
                for event in &s.events {
                    match event {
                        SimEvent::Takeoff => jumped = true,
                        SimEvent::Landing { .. } => touched = true,
                        SimEvent::Trick { landed, trick: t } => {
                            trick = Some((*landed, t.spins, t.flips, t.grab))
                        }
                        _ => {}
                    }
                }
            });
            assert!(jumped && touched && end.mode == SkierMode::Skiing);
            let spin = (lt == 0.).then_some((firn_sim::skier::Landed::Clean, 2 * sign, 0, None));
            assert_eq!(trick, spin);
        }
    }
}
