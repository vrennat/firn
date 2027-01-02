//! The input turns actual skis. A button held across many ticks only turns once.
use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::{ContactProfile, SnowPreset, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, SurfacePoint, Terrain};
use firn_sim::test_hill::Plane;

fn on(hill: &Plane, speed: f64) -> Sim {
    Sim::new(
        hill,
        Spawn {
            speed,
            heading: DVec3::Z,
            ..Default::default()
        },
        Setup::default(),
    )
}

fn travel(sim: &Sim) -> f64 {
    let s = sim.snapshot();
    let forward = s.boots[0].forward() + s.boots[1].forward();
    forward.normalize().dot(s.velocity.normalize())
}

#[test]
fn a_caught_tail_does_not_split_a_fast_switch_stance_on_steep_snow() {
    let hill = Plane::preset(49., SnowPreset::ColdPowder);
    let tuck = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
    for speed in [32., 41.] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: -DVec3::Z,
                speed: -speed,
                ..Spawn::default()
            },
            Setup {
                ski: SkiPreset::Float,
                ..Setup::default()
            },
        );
        for _ in 0..175 {
            sim.step(&hill, &tuck);
        }
        let right = sim.skier.control.sense.right;
        sim.skier.feet[0].pose.q =
            firn_sim::glam::DQuat::from_axis_angle(right, 0.16) * sim.skier.feet[0].pose.q;
        for ms in 0..1600 {
            sim.step(&hill, &tuck);
            let [a, b] = &sim.skier.feet;
            let gap = a.com().distance(b.com());
            assert!(gap < 0.8, "{gap:.3} m at {ms} ms on the {speed} m/s line");
            assert!(sim.fall().is_none());
        }
        assert!(travel(&sim) < -0.9);
    }
}

fn press(sim: &mut Sim, hill: &Plane, side: f64) {
    let mut was = sim.snapshot().boots[0].forward();
    let mut sideways = false;
    for ms in 0..1800 {
        let button = if ms < 1500 {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        let stick = if ms < 100 { side } else { 0.0 };
        sim.step(hill, &InputFrame::from_axes(stick, 0., 0., 0., button));
        let s = sim.snapshot();
        assert!(sim.fall().is_none());
        assert_ne!(s.mode, SkierMode::Airborne, "took off at {ms} ms");
        assert!(s.events.iter().all(|e| !matches!(
            e,
            SimEvent::Takeoff | SimEvent::Landing { .. } | SimEvent::Trick { .. }
        )));
        let now = s.boots[0].forward();
        assert!(now.dot(was) > 0.998, "ski jumped at {ms} ms");
        sideways |= now.x.abs() > 0.8;
        was = now;
    }
    assert!(sideways);
}

#[test]
fn a_pivot_wipes_one_contact_span_then_trails_the_shovel_in_switch() {
    let hill = Plane::preset(16., SnowPreset::FirmGroomed);
    let mut sim = on(&hill, 18.);
    let mut swept = [0; 2];
    let mut lines = [[0; 2]; 2];
    for tick in 0..2400 {
        let tap = if tick == 500 {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        sim.step(&hill, &InputFrame::from_axes(0., 0., 0., 0., tap));
        let mut edge = [false; 2];
        for m in sim.marks.drain().into_iter().filter(|m| m.ski < 2) {
            let i = usize::from(m.ski);
            let boot = sim.snapshot().boots[i];
            if m.length > 0.08 {
                assert!(!edge[i], "overlapping sections of ski {i} on tick {tick}");
                assert!(m.length > 0.1 && m.length < 2.1);
                edge[i] = true;
                swept[i] += 1;
            } else if !(500..=2100).contains(&tick) {
                let end = m.position - boot.p;
                let backwards = tick > 2100;
                assert!(end.dot(m.along) < -0.3, "{tick} mark is ahead of the boot");
                assert_eq!(end.dot(boot.forward()) > 0., backwards);
                assert!(m.along.dot(sim.snapshot().velocity) > 0.);
                lines[usize::from(backwards)][i] += 1;
            }
        }
    }
    assert!(swept.iter().all(|&n| n > 10), "{swept:?}");
    assert!(lines.iter().flatten().all(|&n| n > 50), "{lines:?}");
}

#[test]
fn pivot_slides_both_boots_on_the_plane_without_a_pop() {
    let hill = Plane::preset(16., SnowPreset::FirmGroomed);
    let n = hill.surface(0., 0.).normal();
    for ski in SkiPreset::ALL {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                speed: 18.,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup {
                ski,
                ..Default::default()
            },
        );
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        for side in [-1., 1.] {
            let start = sim.snapshot().boots;
            for tick in 0..1600 {
                let tap = if tick == 0 {
                    Buttons::SWITCH
                } else {
                    Buttons::default()
                };
                let steer = if tick < 100 { 0.2 * side } else { 0. };
                sim.step(&hill, &InputFrame::from_axes(steer, 0., 0., 0., tap));
                for (a, b) in sim.snapshot().boots.iter().zip(&start) {
                    let rise = (a.p - b.p).dot(n);
                    assert!(rise < 0.05, "{ski:?} boot rose {rise} m at {tick} ms");
                }
            }
            assert!(travel(&sim) * side > 0.95);
        }
    }
}

#[test]
fn the_leading_tail_does_not_dive_and_rebound_in_deep_snow() {
    let hill = Plane::preset(25., SnowPreset::ColdPowder);
    for (ski, speed) in [(SkiPreset::Carver, 36.), (SkiPreset::AllMountain, 24.)] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                speed,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup {
                ski,
                ..Default::default()
            },
        );
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        // Keep checking after the turn. A buried tail can let go a second later.
        press(&mut sim, &hill, 0.2);
        assert!(travel(&sim) < -0.95);
        assert!(sim.skier.tricks.in_switch());
    }
}

#[test]
fn one_tap_rides_switch_and_the_next_comes_back() {
    for (snow, speed, side) in [
        (SnowPreset::FirmGroomed, 4., 1.),
        (SnowPreset::Ice, 24., -1.),
        (SnowPreset::ColdPowder, 12., 1.),
    ] {
        let hill = Plane::preset(16., snow);
        let mut sim = on(&hill, speed);
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        press(&mut sim, &hill, side);
        assert!(travel(&sim) < -0.95);
        assert!(sim.snapshot().velocity.z > 2.0);
        press(&mut sim, &hill, -side);
        assert!(travel(&sim) > 0.95);
    }
}

#[test]
fn switch_uses_the_tails_to_brake_and_does_not_push_with_poles() {
    let hill = Plane::preset(9., SnowPreset::FirmGroomed);
    let mut sim = on(&hill, 9.);
    for _ in 0..500 {
        sim.step(&hill, &InputFrame::default());
    }
    press(&mut sim, &hill, 1.);
    let mut coast = sim.clone();
    let mut pole = sim.clone();
    for _ in 0..1400 {
        sim.step(
            &hill,
            &InputFrame::from_axes(0., 0., 0., 1., Buttons::default()),
        );
        coast.step(&hill, &InputFrame::default());
        pole.step(
            &hill,
            &InputFrame::from_axes(0., 0., 0., 0., Buttons::POLE_PUSH),
        );
        assert_eq!(pole.snapshot().control.stroke, 0.);
    }
    assert!(travel(&sim) < -0.95);
    assert!(sim.snapshot().velocity.length() + 1. < coast.snapshot().velocity.length());
}

/// A slope that rolls once every 30 m, half a metre up and down.
struct Rolls(Plane);

impl Terrain for Rolls {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut p = self.0.surface(x, z);
        let k = std::f64::consts::TAU / 30.0;
        p.height += 0.5 * (k * z).sin();
        p.dhdz += 0.5 * k * (k * z).cos();
        p
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.0.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.0.appearance(x, z)
    }
    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.0.bounds()
    }
}

/// The player pressed the key in a fast turn just as deep snow took the skis (run
/// sample-ecea7 at 43.5 s). They stopped across the path, and the body went on over
/// them and down. Whenever in a turn over rolls it comes, they must not fold like that.
#[test]
fn the_body_stays_over_skis_that_turn_round_in_deep_snow() {
    let hill = Rolls(Plane::preset(18., SnowPreset::ColdPowder));
    let stick = |x, keys| InputFrame::from_axes(x, 0., 0., 0., keys);
    let spawn = Spawn {
        speed: 22.,
        heading: DVec3::Z,
        ..Default::default()
    };
    let setup = Setup {
        ski: SkiPreset::Carver,
        ..Default::default()
    };
    let mut sim = Sim::new(&hill, spawn, setup);
    for ms in 0..2900 {
        let side = if ms < 2000 { 0. } else { 1. };
        sim.step(&hill, &stick(side, Buttons::default()));
    }
    for at in 0..12 {
        let mut turned = sim.clone();
        for ms in 0..1000 {
            let keys = if ms < 60 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            turned.step(&hill, &stick(-1., keys));
            let s = &turned.skier;
            let over = s.com() - (s.ankle(0) + s.ankle(1)) * 0.5;
            let height = over.dot(s.control.sense.normal);
            assert!(
                height > 0.45,
                "{height:.2} m above the feet {ms} ms after moment {at}"
            );
        }
        assert!(turned.fall().is_none());
        assert!(turned.skier.tricks.in_switch());
        for _ in 0..40 {
            sim.step(&hill, &stick(1., Buttons::default()));
        }
    }
}

#[test]
fn skating_after_a_pivot_drives_the_tails_and_keeps_the_brake_free() {
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    for side in [-1., 1.] {
        let mut sim = on(&hill, 6.);
        for _ in 0..450 {
            sim.step(&hill, &InputFrame::default());
        }
        press(&mut sim, &hill, side);
        assert!(sim.skier.tricks.in_switch() && travel(&sim) < -0.9);
        let start = sim.snapshot().velocity.length();
        let line = sim.snapshot().velocity.normalize();
        let mut coast = sim.clone();
        let mut seen = [false; 2];
        let mut poles = 0;
        let mut along = [0.; 4];
        let go = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
        for i in 0..4000 {
            sim.step(&hill, &go);
            coast.step(&hill, &InputFrame::default());
            let s = sim.snapshot();
            if s.control.stroke > 0. || s.events.contains(&SimEvent::PolePush) {
                poles += 1;
            }
            for (flag, step) in seen.iter_mut().zip(sim.skier.skate.steps) {
                *flag |= step.at.x > 0.09 && step.toe < -0.01 && step.at.y < -0.02;
            }
            assert!(
                sim.fall().is_none() && sim.skier.tricks.in_switch(),
                "lost switch at {i}"
            );
            if i % 1000 == 999 {
                along[i / 1000] = s.velocity.dot(line);
            }
        }
        println!(
            "switch {side} start {start:.2}, along {along:.2?}, coast {:.2}, feet {seen:?}",
            coast.snapshot().velocity.length()
        );
        assert_eq!(poles, 0);
        assert!(
            seen == [true, true]
                && along[3] > start + 1.
                && along[3] > coast.snapshot().velocity.length() + 2.
        );
        assert!(travel(&sim) < -0.95);
        let both = InputFrame::from_axes(0., 0., 1., 1., Buttons::default());
        for _ in 0..1200 {
            sim.step(&hill, &both);
        }
        assert!(sim.snapshot().velocity.length() < along[3] - 1.);
        assert!(sim.fall().is_none());
    }
}

#[test]
fn a_held_switch_stop_keeps_the_skis_across_the_slide() {
    for snow in [SnowPreset::Ice, SnowPreset::FirmGroomed] {
        let hill = Plane::preset(6., snow);
        for side in [-1., 1.] {
            let mut sim = Sim::new(
                &hill,
                Spawn {
                    speed: 18.,
                    heading: DVec3::Z,
                    ..Default::default()
                },
                Setup {
                    ski: SkiPreset::TwinTip,
                    ..Default::default()
                },
            );
            for _ in 0..400 {
                sim.step(&hill, &InputFrame::default());
            }
            press(&mut sim, &hill, side);
            let start = sim.snapshot().velocity.length();
            let brake = InputFrame::from_axes(side, 0., 0., 1., Buttons::default());
            for ms in 0..2300 {
                sim.step(&hill, &brake);
                assert!(sim.fall().is_none() && sim.skier.tricks.in_switch());
                let across = side * sim.skier.control.sense.skid.to_degrees();
                if ms > 750 && sim.snapshot().velocity.length() > 5. {
                    assert!(
                        across > 50.,
                        "{snow:?} {side} at {ms} ms released to {across:.1} degrees"
                    );
                }
            }
            assert!(sim.snapshot().velocity.length() < start - 3.);
        }
    }
}

#[test]
fn a_second_tap_keeps_the_skis_rotating_through_switch() {
    for side in [-1., 1.] {
        let hill = Plane::preset(12., SnowPreset::FirmGroomed);
        let mut sim = on(&hill, 17.);
        let mut was = sim.snapshot().boots[0].forward();
        let mut turned = 0.;
        let mut gap = 0;
        for t in 0..2400 {
            let tap = matches!(t, 400 | 665);
            let buttons = if tap {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            sim.step(
                &hill,
                &InputFrame::from_axes(if tap { side } else { 0. }, 0., 0., 0., buttons),
            );
            let snap = sim.snapshot();
            assert_eq!(snap.mode, SkierMode::Skiing, "at {t} ms");
            let now = snap.boots[0].forward();
            let delta = was
                .cross(now)
                .dot(hill.surface(0., 0.).normal())
                .atan2(was.dot(now));
            assert!(delta.abs() < 0.03, "sudden change {delta} at {t} ms");
            if t > 400 {
                turned += delta;
                if (2.7..3.6).contains(&turned.abs()) && delta.abs() < 0.002 {
                    gap += 1;
                }
            }
            was = now;
        }
        assert!(
            (5.8..6.7).contains(&turned.abs()),
            "turn {turned}, side {side}"
        );
        assert!(gap < 20, "stalled for {gap} ms");
        assert!(!sim.skier.tricks.in_switch());
        assert!(travel(&sim) > 0.95);
    }
}

#[test]
fn a_burst_during_one_pivot_only_queues_one_more_half_turn() {
    let hill = Plane::preset(12., SnowPreset::FirmGroomed);
    let mut sim = on(&hill, 17.);
    for t in 0..2500 {
        let tap = matches!(t, 400 | 452 | 496 | 536);
        let buttons = if tap {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        sim.step(&hill, &InputFrame::from_axes(0., 0., 0., 0., buttons));
        assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
        if t >= 1800 {
            assert!(travel(&sim).abs() > 0.95, "still turning at {t} ms");
            assert!(!sim.skier.tricks.in_switch());
        }
    }
    assert!(travel(&sim) > 0.95);
}
