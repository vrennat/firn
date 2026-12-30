use super::{tests::test_controls, *};
use firn_sim::{
    sim::{Setup, Sim, Spawn},
    skier::{Grab, Landed},
    snapshot::{SimEvent, SkierMode},
    snow::SnowTuning,
    test_hill::{Lane, TestHill},
};
use glam::DVec3;

fn skiing(layout: SkiControls) -> InputOptions {
    InputOptions {
        layout,
        riding: true,
        ..Default::default()
    }
}

// Express the common trick tests in terms of the spin hand and the
// grab hand. Ground controls are exercised with physical stick inputs below.
fn trick_pad(layout: SkiControls, pad: PadSnapshot) -> PadSnapshot {
    if layout == SkiControls::TriggerTurns {
        PadSnapshot {
            lx: pad.rx,
            ly: pad.ry,
            rx: pad.lx,
            ry: pad.ly,
            ..pad
        }
    } else {
        pad
    }
}

#[test]
fn each_foot_has_its_own_edge_and_lead() {
    let mut c = test_controls(HashSet::new());
    let active = skiing(SkiControls::TwoFeet);
    let mut p = PadSnapshot {
        lx: 0.88,
        rx: 0.4,
        ly: 0.6,
        ry: -0.4,
        ..Default::default()
    };
    let a = c.frame_with_pad(p, 0.016, active).0;
    assert!(a.steer() > 0.5 && a.split() > 0.5 && a.pressure == 0 && a.lead() > 0.8);
    assert_eq!((a.slow, a.go, a.body, a.side, a.stance), (0, 0, 0, 0, 0));
    let b = c
        .frame_with_pad(
            PadSnapshot {
                lx: -p.rx,
                rx: -p.lx,
                ly: p.ry,
                ry: p.ly,
                ..p
            },
            0.016,
            active,
        )
        .0;
    assert_eq!(a.mirrored(), b);
    p.lb = true;
    let (look_frame, look, _) = c.frame_with_pad(p, 0.016, active);
    assert!(look.x > 0. && look.y < 0.);
    assert_eq!(
        (look_frame.lead, look_frame.body, look_frame.split),
        (0, 0, 0)
    );
    p.lb = false;
    p.rx = 0.4;
    let plain = c.frame_with_pad(p, 0.016, skiing(SkiControls::Classic)).0;
    assert_eq!((plain.split, plain.pressure, plain.lead), (0, 0, 0));
    assert!(plain.steer() > 0.85 && plain.side() > 0.3 && plain.body() < 0.);
}

#[test]
fn two_feet_matches_both_classic_speed_axes_at_every_trigger_position() {
    for hz in [30, 60, 120, 240] {
        let dt = 1. / f64::from(hz);
        let mut ski = test_controls(HashSet::new());
        let mut classic = test_controls(HashSet::new());
        for aloft in [false, true, false] {
            for n in 0..=255 {
                let p = f64::from(n) / 255.;
                for (lt, rt) in [(0., p), (p, 0.), (p, p), (p, 1. - p)] {
                    let pad = PadSnapshot {
                        lx: 0.82,
                        rx: 0.50,
                        lt,
                        rt,
                        ..Default::default()
                    };
                    let ride = |layout| InputOptions {
                        aloft,
                        ..skiing(layout)
                    };
                    let a = ski.frame_with_pad(pad, dt, ride(SkiControls::TwoFeet)).0;
                    let b = classic
                        .frame_with_pad(pad, dt, ride(SkiControls::Classic))
                        .0;
                    assert_eq!((a.go, a.slow, a.pressure), (b.go, b.slow, 0));
                    if !aloft {
                        assert!(a.steer() > 0.55 && a.steer() < 0.7);
                    }
                }
            }
        }
    }
}

#[test]
fn a_carve_or_staggered_release_over_the_lip_is_not_a_spin() {
    for layout in [SkiControls::TriggerTurns, SkiControls::TwoFeet] {
        for hz in [30, 60, 120, 240] {
            for side in [-1., 1.] {
                let dt = 1. / f64::from(hz);
                let mut c = test_controls(HashSet::new());
                let ride = skiing(layout);
                let air = InputOptions {
                    aloft: true,
                    ..ride
                };
                let paired = PadSnapshot {
                    lx: side,
                    rx: side,
                    ..Default::default()
                };
                let solo = PadSnapshot { rx: 0., ..paired };
                c.frame_with_pad(paired, dt, ride);
                for n in 0..hz / 2 {
                    let pad = if n < hz / 3 { paired } else { solo };
                    let s = c.frame_with_pad(trick_pad(layout, pad), dt, air).0;
                    assert_eq!(s.steer, 0);
                    assert!(!s.buttons.has(Buttons::AIR_SPIN));
                    assert_eq!((s.side, s.body), (0, 0));
                }
                let reverse = PadSnapshot { lx: -side, ..solo };
                let s = c.frame_with_pad(trick_pad(layout, reverse), dt, air).0;
                assert_eq!(s.steer(), -side);
                assert!(s.buttons.has(Buttons::AIR_SPIN));
            }
        }
    }
}

#[test]
fn trigger_spins_require_a_fresh_squeeze_and_leave_the_landing_alone() {
    let ride = skiing(SkiControls::TriggerTurns);
    let air = InputOptions {
        aloft: true,
        ..ride
    };
    let centre = PadSnapshot::default();
    for hz in [30, 60, 120, 240] {
        let dt = 1. / f64::from(hz);
        for side in [-1., 1.] {
            let mut c = test_controls(HashSet::new());
            let pull = PadSnapshot {
                lt: f64::from(side < 0.),
                rt: f64::from(side > 0.),
                ..centre
            };
            let both = PadSnapshot {
                lt: 1.,
                rt: 1.,
                ..centre
            };
            let pivot = PadSnapshot { lx: side, ..pull };
            assert_eq!(c.frame_with_pad(pivot, dt, ride).0.slide(), side);
            for p in [pivot, pull, both, pull, centre, both, pull, centre] {
                let frame = c.frame_with_pad(p, dt, air).0;
                assert_eq!(frame.steer, 0);
                assert!(!frame.buttons.has(Buttons::AIR_SPIN));
                assert_eq!((frame.body, frame.side), (0, 0));
            }
            let spin = c.frame_with_pad(pull, dt, air).0;
            assert_eq!(spin.steer(), side);
            assert!(spin.buttons.has(Buttons::AIR_SPIN));
            assert_eq!(
                (spin.body, spin.side, spin.pressure, spin.go, spin.slow),
                (0, 0, 0, 0, 0)
            );
            assert_eq!(c.frame_with_pad(pull, dt, ride).0.steer, 0);
            c.frame_with_pad(centre, dt, ride);
            assert_eq!(c.frame_with_pad(pull, dt, ride).0.steer(), side);
            c.frame_with_pad(centre, dt, ride);
            assert_eq!(c.frame_with_pad(pull, dt, air).0.steer(), side);
            assert_eq!(c.frame_with_pad(centre, dt, air).0.steer, 0);
            c.frame_with_pad(centre, dt, ride);
            c.frame_with_pad(PadSnapshot { lb: true, ..pull }, dt, air);
            assert_eq!(c.frame_with_pad(pull, dt, air).0.steer, 0);
            c.clear_on_focus_loss();
            assert_eq!(c.frame_with_pad(pull, dt, air).0.steer, 0);
        }
    }
}

#[test]
fn a_side_grab_can_follow_a_pop_without_a_neutral_frame() {
    for layout in [SkiControls::TriggerTurns, SkiControls::TwoFeet] {
        let mut c = test_controls(HashSet::new());
        let ride = skiing(layout);
        let air = InputOptions {
            aloft: true,
            ..ride
        };
        let up = PadSnapshot {
            ly: 1.,
            ry: 1.,
            ..Default::default()
        };
        c.frame_with_pad(up, 0.01, ride);
        let lift = c.frame_with_pad(up, 0.01, air).0;
        assert_eq!((lift.side, lift.stance), (0, 0));
        let grab = PadSnapshot {
            rx: -1.,
            ry: 0.3,
            ..Default::default()
        };
        assert_eq!(
            c.frame_with_pad(trick_pad(layout, grab), 0.01, air)
                .0
                .side(),
            -1.
        );
        assert_eq!(
            c.frame_with_pad(PadSnapshot::default(), 0.01, air).0.side,
            0
        );
    }
}

#[test]
fn the_left_thumb_trims_a_trigger_carve_before_releasing_the_edge() {
    let mut c = test_controls(HashSet::new());
    for side in [-1., 1.] {
        let pull = PadSnapshot {
            lt: if side < 0. { 0.70 } else { 0. },
            rt: if side > 0. { 0.70 } else { 0. },
            ..Default::default()
        };
        for deadzone in [0.02, 0.10, 0.40] {
            let ride = InputOptions {
                deadzone,
                ..skiing(SkiControls::TriggerTurns)
            };
            let mut steer = |x: f64| {
                let lx = side * x.signum() * (deadzone + x.abs() * (1. - deadzone));
                c.frame_with_pad(PadSnapshot { lx, ..pull }, 1. / 60., ride)
                    .0
            };
            let carve = steer(0.);
            let inside = steer(0.30);
            let outside = steer(-0.30);
            assert!(side * inside.steer() > side * carve.steer());
            assert!(side * outside.steer() < side * carve.steer());
            for frame in [inside, outside] {
                assert!(side * frame.pressure() < 0.);
                assert!(!frame.buttons.has(Buttons::SLIDE));
                assert_eq!((frame.go, frame.slow, frame.side), (0, 0, 0));
            }
            let check = steer(0.6);
            let pivot = steer(1.);
            assert!(side * check.slide() > 0. && side * check.slide() < 0.15);
            assert!(check.pressure.abs() < carve.pressure.abs());
            assert_eq!(
                (pivot.slide(), pivot.pressure, pivot.steer),
                (side, 0, carve.steer)
            );
            assert_eq!(steer(0.), carve);
        }
    }
}

#[test]
fn a_light_thumb_on_a_trigger_turn_keeps_the_skis_tracking() {
    let hill = TestHill::with_obstacles(Vec::new());
    let turn = |lx| {
        let mut c = test_controls(HashSet::new());
        let mut sim = Sim::new(
            &hill,
            Spawn {
                x: Lane::Groomed.centre(),
                z: 60.,
                speed: 18.,
                heading: DVec3::Z,
            },
            Setup::default(),
        );
        // Set the edge for half a second, then add the thumb for one second.
        let mut slip = 0.;
        let mut tick = 0;
        for poll in 1..=90 {
            let pad = PadSnapshot {
                lx: if tick < 500 { 0. } else { lx },
                rt: 0.70,
                ..Default::default()
            };
            let ride = InputOptions {
                aloft: sim.snapshot().skis.iter().all(|ski| ski.load < 1.),
                ..skiing(SkiControls::TriggerTurns)
            };
            let until = (poll * 1000 + 30) / 60;
            let frame = c
                .frame_with_pad(pad, f64::from(until - tick) * 0.001, ride)
                .0;
            while tick < until {
                sim.step(&hill, &frame);
                if tick >= 500 {
                    for ski in &sim.snapshot().skis {
                        slip += ski.slip_speed.abs();
                    }
                }
                tick += 1;
            }
        }
        let v = sim.snapshot().velocity;
        ((-v.x).atan2(v.z).to_degrees(), slip / 2000.)
    };
    let (carve, slip) = turn(0.);
    let (trim, checked) = turn(0.35);
    let (_, skid) = turn(1.);
    assert!(trim > carve && checked < 1.2 * slip, "{trim}, {checked}");
    assert!(skid > 5. * slip);
}

#[test]
fn the_triggers_turn_independently_of_the_boots_and_never_command_speed() {
    let mut c = test_controls(HashSet::new());
    let ride = skiing(SkiControls::TriggerTurns);
    let mut previous = 0.;
    for n in 1..=20 {
        let p = 0.05 + 0.95 * f64::from(n) / 20.;
        let right = PadSnapshot {
            rt: p,
            ..Default::default()
        };
        let lhs = PadSnapshot {
            lt: p,
            ..Default::default()
        };
        let a = c.frame_with_pad(right, 0.01, ride).0;
        let b = c.frame_with_pad(lhs, 0.01, ride).0;
        assert_eq!(a.mirrored(), b);
        assert!(a.steer() > previous && a.pressure() < 0.);
        assert_eq!((a.go, a.slow, a.stance, a.split, a.lead), (0, 0, 0, 0, 0));
        let reverse = c
            .frame_with_pad(
                right,
                0.01,
                InputOptions {
                    backwards: true,
                    ..ride
                },
            )
            .0;
        assert_eq!((reverse.steer, reverse.pressure), (a.steer, -a.pressure));
        previous = a.steer();
    }
    assert_eq!(previous, 1.);
    // Equivalent differences, extra support with both hands squeezing.
    let one = c
        .frame_with_pad(
            PadSnapshot {
                rt: 0.525,
                ..Default::default()
            },
            0.01,
            ride,
        )
        .0;
    let two = c
        .frame_with_pad(
            PadSnapshot {
                rt: 1.,
                lt: 0.525,
                ..Default::default()
            },
            0.01,
            ride,
        )
        .0;
    // Half travel can round either way when quantized to signed 16-bit axes.
    assert!(one.steer.abs_diff(two.steer) <= 1);
    assert!(two.pressure < one.pressure);
    for _ in 0..240 {
        let equal = c
            .frame_with_pad(
                PadSnapshot {
                    lt: 1.,
                    rt: 1.,
                    ..Default::default()
                },
                1. / 120.,
                ride,
            )
            .0;
        assert_eq!(equal, InputFrame::default());
    }
    let boots = PadSnapshot {
        rx: 0.4,
        lx: 0.8,
        ry: 0.8,
        ly: -0.8,
        ..Default::default()
    };
    let planted = c.frame_with_pad(boots, 0.01, ride).0;
    assert_eq!((planted.steer, planted.slow, planted.go), (0, 0, 0));
    assert_eq!(
        (planted.split(), planted.lead(), planted.slide()),
        (0., 0., 0.)
    );
    assert!(planted.body() > 0.75);
    // The two sticks have different jobs here. Crossing them is not a wedge.
    let stop = c
        .frame_with_pad(
            PadSnapshot {
                rx: 1.,
                lx: -1.,
                rt: 1.,
                ..Default::default()
            },
            0.01,
            ride,
        )
        .0;
    assert_eq!(
        (
            stop.steer(),
            stop.slow(),
            stop.go(),
            stop.pressure(),
            stop.slide()
        ),
        (1., 0., 0., 0., -1.)
    );
    let (stop, _, a) = c.frame_with_pad(
        PadSnapshot {
            rb: true,
            ..Default::default()
        },
        0.01,
        ride,
    );
    assert_eq!(stop.slow(), 1.);
    assert!(!a.camera_cycle);
    let (go, _, a) = c.frame_with_pad(
        PadSnapshot {
            south: true,
            dpad_up: true,
            ..Default::default()
        },
        0.01,
        ride,
    );
    assert!(a.camera_cycle && go.go() == 1.);
}

#[test]
fn trigger_turns_keeps_the_right_pop_out_of_the_flip_and_rearms_on_release() {
    for hz in [30, 60, 120, 240] {
        let mut c = test_controls(HashSet::new());
        let dt = 1. / f64::from(hz);
        let ride = skiing(SkiControls::TriggerTurns);
        let air = InputOptions {
            aloft: true,
            ..ride
        };
        let down = PadSnapshot {
            ry: -1.,
            ..Default::default()
        };
        let up = PadSnapshot {
            ry: 1.,
            ..Default::default()
        };
        for _ in 0..hz * 2 / 5 {
            let crouch = c.frame_with_pad(down, dt, ride).0;
            assert_eq!((crouch.body(), crouch.go()), (-1., 0.));
            assert!(crouch.buttons.has(Buttons::TUCK));
        }
        assert_eq!(c.frame_with_pad(up, dt, ride).0.body(), 1.);
        for _ in 0..hz / 3 {
            let held = c.frame_with_pad(up, dt, air).0;
            assert_eq!((held.stance, held.body, held.side), (0, 0, 0));
        }
        c.frame_with_pad(PadSnapshot::default(), dt, air);
        let flip = c.frame_with_pad(down, dt, air).0;
        assert_eq!((flip.stance(), flip.body()), (-1., 0.));
        assert_eq!(c.frame_with_pad(down, dt, ride).0.body, 0);
        c.frame_with_pad(PadSnapshot::default(), dt, ride);
        assert_eq!(c.frame_with_pad(down, dt, ride).0.body(), -1.);
    }
}

#[test]
fn a_slide_needs_a_fresh_left_thumb_after_a_grab_or_a_look() {
    let ride = skiing(SkiControls::TriggerTurns);
    let air = InputOptions {
        aloft: true,
        ..ride
    };
    for side in [-1., 1.] {
        let mut c = test_controls(HashSet::new());
        let pad = PadSnapshot {
            lx: side,
            ..Default::default()
        };
        let centre = PadSnapshot::default();
        for leaving in [air, ride] {
            c.frame_with_pad(centre, 0.01, ride);
            let (held, look, _) = c.frame_with_pad(
                PadSnapshot {
                    lb: !leaving.aloft,
                    rx: if leaving.aloft { 0. } else { side },
                    ..pad
                },
                0.01,
                leaving,
            );
            assert_eq!(held.slide(), 0.);
            if leaving.aloft {
                assert_eq!(held.side(), side);
            } else {
                assert!(look.x * side > 0.);
            }
            assert_eq!(c.frame_with_pad(pad, 0.01, ride).0.slide(), 0.);
            // A thumb returning from a grab must not trim a new carve either.
            let carve = PadSnapshot { rt: 0.70, ..centre };
            let held = PadSnapshot {
                lx: side * 0.35,
                ..carve
            };
            assert_eq!(
                c.frame_with_pad(held, 0.01, ride).0,
                c.frame_with_pad(carve, 0.01, ride).0
            );
            c.frame_with_pad(centre, 0.01, ride);
            let pivot = c.frame_with_pad(pad, 0.01, ride).0;
            assert_eq!((pivot.slide(), pivot.side(), pivot.slow()), (side, 0., 0.));
            assert_eq!(pivot.mirrored().slide(), -side);
            assert_eq!(c.frame_with_pad(pad, 0.01, air).0.side(), 0.);
            c.frame_with_pad(centre, 0.01, ride);
        }
    }
}

#[test]
fn independent_spin_reaches_the_lip_without_a_dead_frame() {
    for hz in [30, 60, 120, 240] {
        for layout in [SkiControls::TwoFeet, SkiControls::TriggerTurns] {
            for side in [-1., 1.] {
                let mut c = test_controls(HashSet::new());
                let ride = skiing(layout);
                let air = InputOptions {
                    aloft: true,
                    ..ride
                };
                let dt = 1. / hz as f64;
                let arm = PadSnapshot {
                    lx: side,
                    ly: -0.115,
                    ..Default::default()
                };
                let arm = trick_pad(layout, arm);
                let ground = c.frame_with_pad(arm, dt, ride).0;
                assert!(!ground.buttons.has(Buttons::AIR_SPIN));
                assert_eq!(
                    ground.steer,
                    if layout == SkiControls::TwoFeet {
                        side as i16 * 16384
                    } else {
                        0
                    }
                );
                for _ in 0..hz / 2 {
                    let spin = c.frame_with_pad(arm, dt, air).0;
                    assert_eq!(spin.steer(), side);
                    assert!(spin.buttons.has(Buttons::AIR_SPIN));
                    assert_eq!(
                        (spin.pressure, spin.lead, spin.split, spin.go, spin.slow),
                        (0, 0, 0, 0, 0)
                    );
                }
                let released = c.frame_with_pad(PadSnapshot::default(), dt, air).0;
                assert_eq!(released.steer, 0);
                assert!(!released.buttons.has(Buttons::AIR_SPIN));
                // Transferring the turn to both skis is ordinary steering.
                let paired = PadSnapshot {
                    lx: side,
                    rx: side,
                    rt: 1.,
                    ..Default::default()
                };
                c.frame_with_pad(paired, dt, ride);
                let first = c.frame_with_pad(paired, dt, air).0;
                assert!(!first.buttons.has(Buttons::AIR_SPIN));
                let by_trigger = PadSnapshot {
                    rt: 1.,
                    ..Default::default()
                };
                c.frame_with_pad(by_trigger, dt, ride);
                let first = c.frame_with_pad(by_trigger, dt, air).0;
                if layout == SkiControls::TriggerTurns {
                    assert_eq!(first, InputFrame::default());
                } else {
                    assert_eq!(first.go(), 1.);
                    assert_eq!((first.steer, first.pressure, first.slow), (0, 0, 0));
                }
            }
        }
    }
}

#[test]
fn trigger_steering_stops_at_the_map_and_replay_boundary() {
    let mut c = test_controls(HashSet::new());
    let ride = skiing(SkiControls::TriggerTurns);
    let p = PadSnapshot {
        lt: 1.,
        rx: 1.,
        lb: true,
        ..Default::default()
    };
    let (turn, look, _) = c.frame_with_pad(p, 0.01, ride);
    assert_eq!(
        (turn.steer(), turn.slow(), turn.split(), look.x),
        (-1., 0., 0., 1.)
    );
    let (map, _, a) = c.frame_with_pad(
        PadSnapshot {
            touchpad: true,
            ..p
        },
        0.01,
        ride,
    );
    assert!(a.mountain_map);
    assert_eq!((map.steer(), map.slow(), map.pressure()), (0., 1., 0.));
    let playback = InputOptions {
        riding: false,
        ..ride
    };
    let zoom = c
        .frame_with_pad(
            PadSnapshot {
                rt: 1.,
                ..Default::default()
            },
            0.01,
            playback,
        )
        .0;
    assert_eq!((zoom.go(), zoom.steer(), zoom.pressure()), (1., 0., 0.));
    let held = HashSet::from([KeyA, KeyW, Space]);
    let keyboard = |o| test_controls(held.clone()).frame_with_pad(PadSnapshot::default(), 0.016, o);
    assert_eq!(keyboard(ride), keyboard(skiing(SkiControls::Classic)));
}

#[test]
fn turning_with_both_thumbs_and_changing_feet_do_not_brake_or_push_by_accident() {
    for hz in [30, 60, 90, 120, 240] {
        let mut c = test_controls(HashSet::new());
        let opt = skiing(SkiControls::TwoFeet);
        let mut tick = |lx, rx, lt, rt, rb, air| {
            let p = PadSnapshot {
                lx,
                rx,
                lt,
                rt,
                rb,
                ..Default::default()
            };
            c.frame_with_pad(p, 1. / hz as f64, InputOptions { aloft: air, ..opt })
                .0
        };
        assert_eq!(tick(1., -1., 0., 0., false, false).slow(), 1.);
        tick(1., 1., 0., 0., false, false);
        for _ in 0..hz * 8 / 100 {
            let a = tick(1., -1., 0., 0., false, false);
            assert_eq!((a.go, a.slow), (0, 0));
        }
        assert_eq!(tick(-1., -1., 0., 1., true, false).slow(), 1.);
        tick(1., -1., 0., 0., false, true);
        for _ in 0..hz / 3 {
            assert_eq!(tick(1., -1., 0., 0., false, false).slow, 0);
        }
        tick(0., 0., 0., 0., false, false);
        assert_eq!(tick(1., -1., 0., 0., false, false).slow(), 1.);
    }
}

#[test]
fn two_feet_keeps_the_map_camera_brake_and_keyboard_distinct() {
    let mut c = test_controls(HashSet::new());
    let opt = skiing(SkiControls::TwoFeet);
    let mut poll = |p, o| {
        let current = c.select_pad(&[(1, p)]);
        c.frame_with_pad(current, 0.016, o)
    };
    let p = PadSnapshot {
        rb: true,
        ..Default::default()
    };
    let (f, _, a) = poll(p, opt);
    assert!(!a.camera_cycle && f.slow() == 1.);
    let (f, _, a) = poll(
        PadSnapshot {
            dpad_up: true,
            ..Default::default()
        },
        opt,
    );
    assert!(a.camera_cycle && f.slow() == 0.);
    let press = PadSnapshot {
        lx: 0.85,
        rx: -0.85,
        ry: -1.,
        rt: 0.75,
        touchpad: true,
        ..Default::default()
    };
    let (f, look, a) = poll(press, opt);
    assert!(a.mountain_map && f.steer() > 0.7 && f.go() > 0.7);
    assert!(
        look.x < -0.6,
        "opening the map must detect a held right stick: {look:?}"
    );
    let map = InputOptions {
        riding: false,
        ..opt
    };
    let (f, l, a) = poll(
        PadSnapshot {
            touchpad: false,
            rb: true,
            ..press
        },
        map,
    );
    assert!(f.steer() > 0.7 && l.x < 0. && f.go() > 0.7 && a.camera_cycle);
    assert_eq!((f.pressure, f.split, f.lead), (0, 0, 0));
    let keys = HashSet::from([KeyS, KeyD, Space, KeyC]);
    let frame =
        |opts| test_controls(keys.clone()).frame_with_pad(PadSnapshot::default(), 0.02, opts);
    assert_eq!(frame(opt), frame(skiing(SkiControls::Classic)));
}

#[test]
fn a_new_pad_or_focus_cannot_inherit_an_armed_grab() {
    let mut c = test_controls(HashSet::new());
    let ride = skiing(SkiControls::TwoFeet);
    let aloft = InputOptions {
        aloft: true,
        ..ride
    };
    let held = PadSnapshot {
        lt: 1.,
        rt: 1.,
        ..Default::default()
    };
    let reach = PadSnapshot {
        rx: 1.,
        ..Default::default()
    };
    for _ in 0..20 {
        let p = c.select_pad(&[(1, held)]);
        c.frame_with_pad(p, 0.02, ride);
    }
    assert_eq!(c.frame_with_pad(held, 0.02, ride).0.go(), 1.);
    let p = c.select_pad(&[(2, reach)]);
    assert_eq!(c.frame_with_pad(p, 0.02, aloft).0.side, 0);
    c.frame_with_pad(PadSnapshot::default(), 0.02, aloft);
    assert_eq!(c.frame_with_pad(reach, 0.02, aloft).0.side(), 1.);
    c.clear_on_focus_loss();
    assert_eq!(c.frame_with_pad(reach, 0.02, aloft).0.side, 0);
    c.frame_with_pad(PadSnapshot::default(), 0.02, aloft);
    assert_eq!(c.frame_with_pad(reach, 0.02, aloft).0.side(), 1.);
}

#[test]
fn pop_deliberate_grabs_spin_and_overrotation_on_the_drop() {
    for layout in [SkiControls::TwoFeet, SkiControls::TriggerTurns] {
        ride_drop(layout);
    }
}

fn ride_drop(layout: SkiControls) {
    let hill = TestHill::new(&SnowTuning::default());
    let start = Spawn {
        x: Lane::Drop.centre(),
        z: 190.,
        speed: 16.,
        heading: DVec3::Z,
    };
    for hz in [30, 60, 120, 240] {
        for (hold, grab, trigger) in [
            (0, None, 0),
            (0, Some(Grab::Mute), 0),
            (0, Some(Grab::Tail), 0),
            (0, Some(Grab::TruckDriver), 0),
            (0, Some(Grab::Safety), 0),
            (590, None, 0),
            (700, None, 0),
            (590, None, -1),
            (590, None, 1),
        ] {
            if trigger != 0 && layout != SkiControls::TriggerTurns {
                continue;
            }
            let mut c = test_controls(HashSet::new());
            let mut sim = Sim::new(&hill, start, Setup::default());
            let mut landed = None;
            let mut jumped = false;
            let mut tick = 0;
            for frame in 1..=hz * 4 {
                let s = sim.snapshot();
                let aloft = s.mode == SkierMode::Airborne
                    || s.mode == SkierMode::Skiing && s.skis.iter().all(|k| k.load < 1.);
                let y = match tick {
                    1180..1600 => -0.99,
                    1600..1710 => 0.98,
                    _ => 0.,
                };
                let x = if (1880..1880 + hold).contains(&tick) {
                    0.96
                } else {
                    0.
                };
                let opt = InputOptions {
                    aloft,
                    ..skiing(layout)
                };
                let (rx, ry) = if (1880..2170).contains(&tick) {
                    match grab {
                        None => (x, y),
                        Some(Grab::Mute) => (-1., 0.),
                        Some(Grab::Tail) => (1., 0.),
                        Some(Grab::TruckDriver) => (0., 1.),
                        Some(Grab::Safety) => (0., -1.),
                    }
                } else {
                    (x, y)
                };
                let spinning = if trigger == 0 { x } else { 0. };
                let p = trick_pad(
                    layout,
                    PadSnapshot {
                        lt: if trigger < 0 { x } else { 0. },
                        rt: if trigger > 0 { x } else { 0. },
                        lx: spinning,
                        rx: if trigger == 0 { rx } else { 0. },
                        ly: y,
                        ry: if layout == SkiControls::TriggerTurns && y != 0. {
                            0.
                        } else {
                            ry
                        },
                        ..Default::default()
                    },
                );
                let until = (frame * 1000 + hz / 2) / hz;
                let input = c.frame_with_pad(p, f64::from(until - tick) * 0.001, opt).0;
                while tick < until {
                    sim.step(&hill, &input);
                    tick += 1;
                    let s = sim.snapshot();
                    if let Some(held) = s.trick.grab {
                        assert_eq!(Some(held), grab);
                    }
                    for e in &s.events {
                        match *e {
                            SimEvent::Trick {
                                landed: grade,
                                trick,
                            } => landed = Some((grade, trick.spins, trick.flips, trick.grab)),
                            SimEvent::Takeoff => jumped = true,
                            _ => {}
                        }
                    }
                }
                sim.spray.drain_new();
                sim.marks.drain();
            }
            assert!(jumped);
            eprintln!(
                "drop {layout:?} {hz} Hz, {hold} ms, {grab:?}, trigger {trigger}, {landed:?} {:?}",
                sim.snapshot().mode
            );
            match hold {
                0 => assert_eq!(landed, grab.map(|g| (Landed::Clean, 0, 0, Some(g)))),
                590 => assert_eq!(
                    landed,
                    Some((Landed::Clean, if trigger < 0 { -1 } else { 1 }, 0, None))
                ),
                _ => assert!(sim.fall().is_some()),
            }
        }
    }
}

#[test]
fn a_deliberate_diagonal_can_carry_both_axes_over_a_lip() {
    for layout in [
        SkiControls::Classic,
        SkiControls::TwoFeet,
        SkiControls::TriggerTurns,
    ] {
        for hz in [30, 60, 120, 240] {
            let dt = 1. / f64::from(hz);
            let ground = skiing(layout);
            let air = InputOptions {
                aloft: true,
                ..ground
            };
            for side in [-1., 1.] {
                for pitch in [-1., 1.] {
                    // A full throw slightly to either side of 45 degrees.
                    for (x, y) in [(0.59, 0.80), (0.70, 0.70), (0.80, 0.59)] {
                        let mut c = test_controls(HashSet::new());
                        let p = PadSnapshot {
                            lx: x * side,
                            ly: y * pitch,
                            ..Default::default()
                        };
                        let p = trick_pad(layout, p);
                        let launch = c.frame_with_pad(p, dt, ground).0;
                        assert!(!launch.buttons.has(Buttons::AIR_SPIN));
                        let a = c.frame_with_pad(p, dt, air).0;
                        let [spin, flip] = [a.steer() * side, a.stance() * pitch];
                        let small = spin.min(flip);
                        assert!(
                            small > 0.60 && small > 0.80 * spin.max(flip),
                            "{layout:?} {hz} Hz: {spin}, {flip}"
                        );
                        let release = c.frame_with_pad(PadSnapshot::default(), dt, air).0;
                        assert_eq!((release.steer, release.stance), (0, 0));
                    }
                }
            }
        }
    }
}

#[test]
fn carrying_a_two_ski_pop_or_a_carve_does_not_throw_a_combo() {
    for layout in [SkiControls::TwoFeet, SkiControls::TriggerTurns] {
        for (x, y) in [(0.8, 0.7), (-0.7, -0.75), (0.2, 0.98), (-0.96, -0.14)] {
            let mut c = test_controls(HashSet::new());
            let p = PadSnapshot {
                lx: x,
                ly: y,
                rx: x,
                ry: y,
                ..Default::default()
            };
            let ground = skiing(layout);
            c.frame_with_pad(p, 0.016, ground);
            for right in [true, false] {
                let p = if right {
                    p
                } else {
                    PadSnapshot {
                        rx: 0.,
                        ry: 0.,
                        ..p
                    }
                };
                let a = c
                    .frame_with_pad(
                        p,
                        0.016,
                        InputOptions {
                            aloft: true,
                            ..ground
                        },
                    )
                    .0;
                assert!(a.steer().abs() < 0.6 && a.stance().abs() < 0.6);
                assert!(!a.buttons.has(Buttons::AIR_SPIN));
            }
        }
    }
}
