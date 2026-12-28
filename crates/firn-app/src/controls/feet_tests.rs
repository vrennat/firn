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

#[test]
fn each_foot_has_its_own_edge_lead_and_load() {
    let mut c = test_controls(HashSet::new());
    let active = skiing(SkiControls::TwoFeet);
    let mut p = PadSnapshot {
        lx: 0.88,
        rx: 0.4,
        ly: 0.6,
        ry: -0.4,
        lt: 0.85,
        ..Default::default()
    };
    let a = c.frame_with_pad(p, 0.016, active).0;
    assert!(a.steer() > 0.5 && a.split() > 0.5 && a.pressure() < -0.8 && a.lead() > 0.8);
    assert_eq!((a.slow, a.go, a.body, a.side, a.stance), (0, 0, 0, 0, 0));
    let b = c
        .frame_with_pad(
            PadSnapshot {
                lx: -p.rx,
                rx: -p.lx,
                ly: p.ry,
                ry: p.ly,
                lt: p.rt,
                rt: p.lt,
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
    p.rx = 0.;
    let edges = skiing(SkiControls::TwinEdges);
    let a = c.frame_with_pad(p, 0.016, edges).0;
    assert_eq!((a.split, a.pressure, a.lead), (0, 0, 0));
    assert!(a.slow() > 0.8 && a.steer() > 0.4 && a.steer() < 0.5);
    p.rx = 0.4;
    let b = c.frame_with_pad(p, 0.016, edges).0;
    assert!(b.split > 0 && b.body < 0 && b.stance > 0 && b.side == 0);
    let plain = c.frame_with_pad(p, 0.016, skiing(SkiControls::Classic)).0;
    assert_eq!((plain.split, plain.pressure, plain.lead), (0, 0, 0));
    assert!(plain.steer() > 0.85 && plain.side() > 0.3 && plain.body() < 0.);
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
        tick(1., 1., 1., 0., false, false);
        for _ in 0..hz * 8 / 100 {
            let a = tick(1., -1., 1., 1., false, false);
            assert_eq!((a.go, a.slow), (0, 0));
        }
        assert_eq!(tick(-1., -1., 0., 1., true, false).slow(), 1.);
        for _ in 0..hz / 4 {
            tick(0., 0., 1., 1., false, false);
        }
        assert_eq!(tick(0., 0., 1., 1., false, false).go(), 1.);
        assert_eq!(tick(0., 0., 1., 1., true, false).go(), 0.);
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
fn a_new_pad_or_focus_cannot_inherit_a_tuck_or_armed_grab() {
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
    let p = c.select_pad(&[(2, held)]);
    assert_eq!(c.frame_with_pad(p, 0.02, ride).0.go, 0);
    assert_eq!(c.frame_with_pad(reach, 0.02, aloft).0.side(), 1.);
    c.clear_on_focus_loss();
    assert_eq!(c.frame_with_pad(reach, 0.02, aloft).0.side, 0);
    c.frame_with_pad(PadSnapshot::default(), 0.02, aloft);
    assert_eq!(c.frame_with_pad(reach, 0.02, aloft).0.side(), 1.);
}

#[test]
fn paired_pop_deliberate_grabs_spin_and_overrotation_on_the_drop() {
    let hill = TestHill::new(&SnowTuning::default());
    let start = Spawn {
        x: Lane::Drop.centre(),
        z: 190.,
        speed: 16.,
        heading: DVec3::Z,
    };
    for hz in [30, 60, 120] {
        for (hold, grab) in [
            (0, None),
            (0, Some(Grab::Mute)),
            (0, Some(Grab::Tail)),
            (0, Some(Grab::TruckDriver)),
            (0, Some(Grab::Safety)),
            (590, None),
            (700, None),
        ] {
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
                    ..skiing(SkiControls::TwoFeet)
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
                let p = PadSnapshot {
                    lx: x,
                    rx,
                    ly: y,
                    ry,
                    ..Default::default()
                };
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
                "drop {hz} Hz, {hold} ms, {grab:?}, {landed:?} {:?}",
                sim.snapshot().mode
            );
            match hold {
                0 => assert_eq!(landed, grab.map(|g| (Landed::Clean, 0, 0, Some(g)))),
                590 => assert_eq!(landed, Some((Landed::Clean, 1, 0, None))),
                _ => assert!(sim.fall().is_some()),
            }
        }
    }
}
