use super::*;
use firn_sim::{
    sim::{Setup, Sim, Spawn},
    skier::{Grab, Landed},
    snapshot::{SimEvent, SkierMode, Snapshot},
    test_hill::{Lane, TestHill},
};
use glam::DVec3;

fn ride() -> InputOptions {
    InputOptions {
        riding: true,
        layout: SkiControls::Advanced,
        ..Default::default()
    }
}

#[test]
fn a_brake_never_biases_the_outside_leg_or_delays_the_change_of_edge() {
    for backwards in [false, true] {
        for lx in [-1., 1.] {
            let mut c = test_controls(HashSet::new());
            let mut turn = |edge| {
                let ski_edge = edge * lx * if backwards { -1. } else { 1. };
                c.frame_with_pad(
                    PadSnapshot {
                        lx,
                        lt: 0.5,
                        ..Default::default()
                    },
                    1. / 60.,
                    InputOptions {
                        backwards,
                        ski_edge,
                        ..ride()
                    },
                )
                .0
            };
            let held = turn(0.8);
            assert_eq!((held.steer(), held.pressure()), (lx, 0.));
            assert!(held.slow() > 0. && held.slow() < 1.);
            for edge in [-0.8, -0.35, 0.] {
                assert_eq!(turn(edge), held);
            }
        }
    }
}

#[test]
fn the_trigger_brakes_progressively_and_the_bumper_always_brakes_fully() {
    let mut c = test_controls(HashSet::new());
    let mut sample = |pad, opt| c.frame_with_pad(pad, 1. / 60., opt);
    for sign in [-1., 1.] {
        for lx in [0., 0.10, 0.20, 0.35, 0.65, 1.] {
            let mut brake_before = -1.;
            for lt in [0., 0.35, 0.7, 1.] {
                let p = PadSnapshot {
                    lx: lx * sign,
                    lt,
                    rt: 0.8,
                    ..Default::default()
                };
                let a = sample(p, ride()).0;
                assert_eq!((a.pressure, a.slide(), a.side()), (0, 0., 0.));
                assert!(a.slow() > brake_before);
                brake_before = a.slow();
                let classic = sample(
                    p,
                    InputOptions {
                        layout: SkiControls::Classic,
                        ..ride()
                    },
                )
                .0;
                assert_eq!(a, classic);
                let held = sample(p, ride()).0;
                assert_eq!(held, a);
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
            .live_frame(
                pad(tick),
                dt,
                InputOptions {
                    aloft,
                    surface: Surface::at(s),
                    grab_hand: s.trick.hand,
                    ..ride()
                },
            )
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
    assert_eq!(frame(PadSnapshot { rx: -1., ..lean }, false).slide(), -1.);
    let held = PadSnapshot { lt: 0., ..lean };
    assert_eq!(frame(held, true), InputFrame::default());
    let reverse = frame(PadSnapshot { lx: -0.7, ..held }, true);
    assert!(reverse.steer() < -0.6 && reverse.stance == 0);
    frame(PadSnapshot::default(), true);
    let grab = frame(PadSnapshot { rx: -1., ..held }, true);
    assert!(grab.steer() > 0.6 && grab.stance() > 0.6 && grab.side() == -1.);
}

#[test]
fn easing_the_trigger_leaves_the_skis_across_the_line() {
    let start = Spawn {
        x: Lane::Groomed.centre(),
        z: 60.,
        speed: 18.,
        heading: DVec3::Z,
    };
    for (hz, sign) in [(60, 1.), (120, -1.)] {
        let mut last = f64::INFINITY;
        for lt in [0., 0.35, 0.7, 1.] {
            let pad = |tick| PadSnapshot {
                lt: if tick >= 1100 { lt } else { 0. },
                rx: if tick >= 500 { sign } else { 0. },
                ..Default::default()
            };
            let s = drive(start, hz, 1700, pad, |_| {});
            let speed = s.velocity.length();
            let angle = s
                .skis
                .iter()
                .map(|ski| ski.slip_angle.abs().to_degrees())
                .fold(0., f64::max);
            assert_eq!(s.mode, SkierMode::Skiing);
            assert!(
                speed < last && angle > 70.,
                "{hz} Hz {lt}: {speed} after {last}, {angle} degrees"
            );
            last = speed;
        }
    }
}

#[test]
fn hard_braking_into_a_turn_stops_on_the_groomed_lane() {
    let start = Spawn {
        x: Lane::Groomed.centre(),
        z: 60.,
        speed: 18.,
        heading: DVec3::Z,
    };
    for sign in [-1., 1.] {
        let pad = |tick| PadSnapshot {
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
            // A pop gives one push against the snow. A full turn takes
            // holding on well into the flight.
            let until = if lt == 0. { 2700 } else { 2300 };
            let pad = |tick| {
                let held = (from..until).contains(&tick);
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
            let spin = (lt == 0.).then_some((Landed::Clean, 2 * sign, 0, None));
            assert_eq!(trick, spin);
        }
    }
}

/// Both sticks at once, in the middle unless named.
fn right(x: f64, y: f64) -> PadSnapshot {
    PadSnapshot {
        rx: x,
        ry: y,
        ..Default::default()
    }
}

#[test]
fn the_right_stick_swings_the_skis_further_the_further_it_goes() {
    for side in [-1., 1.] {
        let mut c = test_controls(HashSet::new());
        let mut slide = |x: f64| {
            let f = c.frame_with_pad(right(side * x, 0.), 1. / 60., ride()).0;
            // It never throws the weight to the side as well, steers, or presses a trigger.
            assert_eq!((f.side(), f.steer, f.go, f.slow), (0., 0, 0, 0));
            assert_eq!(f.mirrored().slide(), -f.slide());
            side * f.slide()
        };
        let steps = [0., 0.2, 0.35, 0.5, 0.65, 0.8, 0.9, 1.].map(&mut slide);
        assert_eq!(steps[..3], [0.; 3]);
        assert!(steps[2..].windows(2).all(|w| w[1] > w[0]), "{steps:?}");
        assert_eq!(steps[7], 1.);
        assert_eq!(slide(0.), 0.);
    }
}

#[test]
fn swinging_the_skis_keeps_the_brake_and_outranks_the_bumper_sweep() {
    let mut c = test_controls(HashSet::new());
    let mut frame = |p| c.frame_with_pad(p, 1. / 60., ride()).0;
    let carve = PadSnapshot {
        lx: 0.7,
        lt: 1.,
        ..Default::default()
    };
    let held = frame(carve);
    let check = frame(PadSnapshot { rx: 0.6, ..carve });
    let full = frame(PadSnapshot { rx: 1., ..carve });
    assert_eq!((held.slow(), check.slow(), full.slow()), (1., 1., 1.));
    assert!(held.slide() == 0. && check.slide() > 0. && check.slide() < 1.);
    assert_eq!((full.slide(), full.pressure), (1., 0));
    assert_eq!(full.steer, held.steer);
    let stop = frame(PadSnapshot {
        rx: -1.,
        rb: true,
        ..carve
    });
    assert_eq!((stop.slide(), stop.slow()), (-1., 1.));
}

#[test]
fn a_crooked_crouch_or_pop_never_starts_a_slide() {
    for hz in [30, 60, 120, 240] {
        let dt = 1. / f64::from(hz);
        for degrees in [-30_f64, -20., -8., 8., 20., 30.] {
            let mut c = test_controls(HashSet::new());
            let (x, y) = degrees.to_radians().sin_cos();
            let mut pops = false;
            // Down in 80 ms, held, up through the middle in 90 ms on the same side of it,
            // and back. The thumb passes level with the centre while still off to the side.
            for frame in 0..=hz {
                let t = f64::from(frame) * dt;
                let travel = match t {
                    ..0.08 => -t / 0.08,
                    ..0.45 => -1.,
                    ..0.54 => -1. + 2. * (t - 0.45) / 0.09,
                    ..0.62 => 1.,
                    _ => (1. - (t - 0.62) / 0.08).max(0.),
                };
                let aside = if t < 0.54 { 1. } else { travel };
                let aside = aside.min((t / 0.08).min(1.));
                let pad = right(x * aside, y * travel);
                let f = c.frame_with_pad(pad, dt, ride()).0;
                assert_eq!(f.slide(), 0., "{degrees}° at {t:.3} s and {hz} Hz");
                assert_eq!(f.side(), 0.);
                pops |= f.body() > 0.5;
            }
            assert!(pops);
            // The thumb can still go straight over into a full slide.
            c.frame_with_pad(right(0., -1.), dt, ride());
            let side = x.signum();
            let full = c.frame_with_pad(right(side, 0.), dt, ride()).0;
            assert_eq!(full.slide(), side);
        }
    }
}

#[test]
fn a_slide_needs_a_fresh_thumb_after_a_grab_a_look_or_a_lost_window() {
    for side in [-1., 1.] {
        let mut c = test_controls(HashSet::new());
        let pad = right(side, 0.);
        let air = InputOptions {
            aloft: true,
            ..ride()
        };
        let mut frame = |p, o| c.frame_with_pad(p, 0.01, o);
        let grab = frame(pad, air).0;
        assert_eq!((grab.side(), grab.slide()), (side, 0.));
        let touch = frame(pad, ride()).0;
        assert_eq!((touch.side(), touch.slide()), (0., 0.));
        frame(PadSnapshot::default(), ride());
        assert_eq!(frame(pad, ride()).0.slide(), side);
        let (look, view, _) = frame(PadSnapshot { lb: true, ..pad }, ride());
        assert_eq!((look.side(), look.slide()), (0., 0.));
        assert!(view.x * side > 0.);
        assert_eq!(frame(pad, ride()).0.slide(), 0.);
        frame(PadSnapshot::default(), ride());
        assert_eq!(frame(pad, ride()).0.slide(), side);
    }
}

#[test]
fn keyboard_map_and_replay_work_as_in_classic() {
    let classic = InputOptions {
        layout: SkiControls::Classic,
        ..ride()
    };
    let keys = HashSet::from([KeyS, KeyD, Space, KeyC]);
    let typed = |o| test_controls(keys.clone()).frame_with_pad(PadSnapshot::default(), 0.016, o);
    assert_eq!(typed(ride()), typed(classic));
    let pad = PadSnapshot {
        lx: 0.6,
        rx: 1.,
        lt: 0.8,
        rb: true,
        ..Default::default()
    };
    let menu = |o| {
        let o = InputOptions { riding: false, ..o };
        test_controls(HashSet::new()).frame_with_pad(pad, 0.016, o)
    };
    assert_eq!(menu(ride()), menu(classic));
}

#[test]
fn a_slide_points_the_skis_across_and_slows_the_skier() {
    let start = Spawn {
        x: Lane::Groomed.centre(),
        z: 60.,
        speed: 18.,
        heading: DVec3::Z,
    };
    for (hz, side) in [(60, -1.), (120, 1.)] {
        let [straight, half, full] = [0., 0.75, 1.].map(|x| {
            let pad = |tick| right(if tick < 500 { 0. } else { side * x }, 0.);
            let mut skid = 0_f64;
            let end = drive(start, hz, 1700, pad, |s| {
                if s.tick > 700 {
                    skid = skid.max(s.skis.iter().map(|k| k.slip_angle.abs()).fold(0., f64::max));
                }
            });
            assert_eq!(end.mode, SkierMode::Skiing, "{side} {x}");
            (skid.to_degrees(), end.velocity.length())
        });
        println!("{hz} Hz: {straight:.1?} {half:.1?} {full:.1?}");
        assert!(straight.0 + 5. < half.0 && half.0 + 5. < full.0);
        assert!(straight.1 > half.1 + 0.5 && half.1 > full.1 + 0.5);
    }
}

#[test]
fn every_grab_still_works_off_the_drop_and_lands_without_a_slide() {
    let start = Spawn {
        x: Lane::Drop.centre(),
        z: 190.,
        speed: 16.,
        heading: DVec3::Z,
    };
    for (hz, grab, x, y) in [
        (60, Grab::Mute, -1., 0.),
        (120, Grab::Tail, 0., -1.),
        (60, Grab::TruckDriver, 0., 1.),
        (120, Grab::Safety, 0., 0.),
    ] {
        let pad = |tick| match tick {
            1180..1600 => right(0.3, -0.95),
            1600..1710 => right(0.3, 0.95),
            1880..2170 => PadSnapshot {
                rb: true,
                ..right(x, y)
            },
            _ => PadSnapshot::default(),
        };
        let mut landed = None;
        let end = drive(start, hz, 4000, pad, |s| {
            for event in &s.events {
                if let SimEvent::Trick { landed: l, trick } = event {
                    landed = Some((*l, trick.spins, trick.flips, trick.grab));
                }
            }
        });
        assert_eq!(landed, Some((Landed::Clean, 0, 0, Some(grab))));
        assert_eq!(end.mode, SkierMode::Skiing);
    }
}

mod load;
