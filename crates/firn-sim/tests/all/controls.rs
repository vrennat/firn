//! Measure what the player gets from the controls, including the path and
//! actual ski loads. An actuator target can change while its output is pinned.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::G;
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::SkierMode;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::{Lane, Plane, TestHill};

fn glide(hill: &Plane, ski: SkiPreset) -> Sim {
    let mut sim = Sim::new(
        hill,
        Spawn {
            heading: DVec3::Z,
            speed: 10.,
            ..Spawn::default()
        },
        Setup {
            ski,
            ..Setup::default()
        },
    );
    for _ in 0..750 {
        sim.step(hill, &InputFrame::default());
    }
    sim
}

#[test]
fn pressure_moves_the_load_between_the_skis() {
    // Measure the two simulated boards. Inspecting the requested load
    // would miss a controller that cancels the transfer to stay upright.
    let hill = Plane::preset(18., SnowPreset::FirmGroomed);
    let start = glide(&hill, SkiPreset::Carver);
    let on_the_right = |pressure: f64| {
        let mut sim = start.clone();
        let mut load = [0.; 2];
        for tick in 0..900 {
            let pressure = pressure * (tick as f64 / 200.).min(1.);
            sim.step(&hill, &InputFrame::default().with_pressure(pressure));
            if tick >= 400 {
                let [l, r] = &sim.snapshot().skis;
                load[0] += l.load;
                load[1] += r.load;
            }
        }
        assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
        load[1] / (load[0] + load[1])
    };
    let (left, right) = (on_the_right(-0.7), on_the_right(0.7));
    eprintln!("share on the right ski {left:.3} to {right:.3}");
    assert!(right - left > 0.04);
}

#[test]
fn the_shovels_cannot_pass_through_each_other_on_compression() {
    let hill = TestHill::default();
    for (ski, splaying) in SkiPreset::ALL
        .into_iter()
        .flat_map(|ski| [(ski, true), (ski, false)])
    {
        let mut sim = Sim::with_tuning(
            &hill,
            Spawn {
                x: Lane::Drop.centre(),
                z: 199.,
                heading: DVec3::Z,
                speed: 16.,
            },
            Setup {
                ski,
                ..Setup::default()
            },
            crate::gains(splaying),
        );
        let mut least = f64::INFINITY;
        let mut flew = false;
        for _ in 0..3000 {
            sim.step(&hill, &InputFrame::default());
            flew |= sim.snapshot().mode == SkierMode::Airborne;
            let [a, b] = [0, 1].map(|i| {
                let board = &sim.skier.skis[i];
                let z = board.shape.wide_tip;
                let x = [-1., 1.][i] * board.shape.half_width(z);
                sim.skier.feet[i]
                    .pose
                    .point(DVec3::new(x, board.deflection(z).0, z))
            });
            least = least.min(a.x - b.x);
        }
        assert!(flew && sim.snapshot().mode == SkierMode::Skiing);
        // Only skis that splay are pressed together here.
        // The same toe-in turns a half-length shovel through a smaller arc.
        let expected = if !splaying {
            0.0..f64::INFINITY
        } else if ski == SkiPreset::UltraCompact {
            0.05..0.12
        } else {
            0.0..0.05
        };
        assert!(expected.contains(&least), "{ski:?} gap {least} m");
    }
}

#[test]
fn the_shovels_stay_apart_as_a_wedge_opens_and_closes() {
    let hill = TestHill::default();
    for ski in SkiPreset::ALL {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                x: Lane::Groomed.centre(),
                z: 478.,
                heading: DVec3::Z,
                speed: 12.,
            },
            Setup {
                ski,
                ..Default::default()
            },
        );
        let mut closest = [f64::INFINITY; 2];
        for frame in 0..4200 {
            let braking = (500..3500).contains(&frame);
            let input = InputFrame::from_axes(0., 0., 0., f64::from(braking), Buttons::default());
            sim.step(&hill, &input);
            let s = &sim.skier;
            let shape = &s.skis[0].shape;
            // Inside edges on the curved end, in the plane across the run.
            for back in [0.01, 0.04, 0.08, 0.13] {
                let z = shape.tip() - back;
                let [a, b] = [0, 1].map(|i| {
                    let x = if i == 0 { -1. } else { 1. } * shape.half_width(z);
                    s.feet[i].pose.point(DVec3::new(x, shape.base(z), z))
                });
                let gap = &mut closest[usize::from(frame >= 3500)];
                *gap = gap.min(a.x - b.x);
            }
        }
        assert!(sim.fall().is_none());
        eprintln!("{ski:?} inside edge gaps during braking and release {closest:?}");
        assert!(
            closest.into_iter().all(|d| d > 0. && d < 0.15),
            "{ski:?} {closest:?}"
        );
    }
}

/// Deep snow presses the skis of a wedge together. Forced to the full angle there, their
/// tips crossed by 40 cm and more, and threw the skier where the snow was not even.
#[test]
fn a_full_brake_in_deep_powder_does_not_cross_the_tips() {
    use SkiPreset::{AllMountain, Compact, Float, Powder};
    for slope in [15., 22.] {
        let hill = Plane::preset(slope, SnowPreset::ColdPowder);
        for ski in [AllMountain, Compact, Float, Powder] {
            let spawn = Spawn {
                heading: DVec3::Z,
                speed: 20.,
                ..Spawn::default()
            };
            let mut sim = Sim::new(
                &hill,
                spawn,
                Setup {
                    ski,
                    ..Setup::default()
                },
            );
            let brake = InputFrame::from_axes(0., 0., 0., 1., Buttons::default());
            let mut least = f64::INFINITY;
            let mut wedged = false;
            for _ in 0..5000 {
                sim.step(&hill, &brake);
                wedged |= sim.skier.control.wedge() > 0.5;
                let shape = &sim.skier.skis[0].shape;
                let z = shape.wide_tip;
                let [a, b] = [0, 1].map(|i| {
                    let x = [-1., 1.][i] * shape.half_width(z);
                    sim.skier.feet[i]
                        .pose
                        .point(DVec3::new(x, shape.base(z), z))
                });
                least = least.min(a.x - b.x);
            }
            println!("{ski:?} on {slope} degrees: {least:.3} m between the tips");
            assert!(sim.fall().is_none());
            assert!(
                wedged,
                "{ski:?} on {slope} degrees: never braked in a wedge"
            );
            assert!(least > 0., "{ski:?} on {slope} degrees: tips {least:.2} m");
        }
    }
}

#[test]
fn triggers_change_pressure_then_hold_a_different_height() {
    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let gliding = glide(&hill, SkiPreset::AllMountain);
    // The left trigger comes on over 0.3 s, so that a tap does not throw the skis.
    let measure = |extend, flex, first: usize| {
        let mut sim = gliding.clone();
        let input =
            InputFrame::from_axes(0., 0., 0., flex, Buttons::default()).with_body(extend, 0.);
        let mut load = 0.;
        for tick in 0..1200 {
            sim.step(&hill, &input);
            let s = &sim.skier;
            if tick < first {
                let n = s.control.sense.normal;
                let force = s.skis[0].report.force + s.skis[1].report.force;
                load += force.dot(n) / (first as f64 * s.mass() * G * n.y);
            }
        }
        let s = &sim.skier;
        let leg = 0.5 * (s.legs[0].length + s.legs[1].length);
        assert!(sim.fall().is_none() && s.velocity().x.abs() < 0.02);
        (load, leg)
    };
    let (base, rest) = measure(0., 0., 100);
    let (push, long) = measure(1., 0., 100);
    let (light, short) = measure(0., 1., 300);
    let (half, mid) = measure(0.5, 0., 100);
    println!(
        "at first {light:.2}, {base:.2}, {half:.2}, {push:.2} x load, legs {short:.3}, {rest:.3}, {mid:.3}, {long:.3} m"
    );
    assert!(push > base + 0.1 && light < base - 0.1);
    assert!(long > rest + 0.06 && short < rest - 0.08);
    assert!(half > base && half < push && mid > rest + 0.02 && mid < long - 0.02);
}

fn moving(hill: &Plane, ski: SkiPreset, speed: f64) -> Sim {
    let mut sim = Sim::new(
        hill,
        Spawn {
            heading: DVec3::Z,
            speed,
            ..Spawn::default()
        },
        Setup {
            ski,
            ..Setup::default()
        },
    );
    for _ in 0..550 {
        sim.step(hill, &InputFrame::default());
    }
    sim
}

#[test]
fn a_pivot_sets_the_angle_and_loading_the_edge_scrubs_speed() {
    for (snow, slope, ski, speed) in [
        (SnowPreset::FirmGroomed, 15., SkiPreset::AllMountain, 15.),
        (SnowPreset::ColdPowder, 20., SkiPreset::Powder, 14.),
    ] {
        let hill = Plane::preset(slope, snow);
        let start = moving(&hill, ski, speed);
        for side in [-1., 1.] {
            let sample = |pressure: f64| {
                let mut sim = start.clone();
                let input = InputFrame::from_axes(0., 0., 0., pressure, Buttons::SLIDE)
                    .with_body(0., side * 0.65);
                for _ in 0..1200 {
                    sim.step(&hill, &input);
                    assert!(sim.skier.control.wedge() < 0.01);
                }
                let angle = side * sim.skier.control.sense.skid.to_degrees();
                let speed = sim.skier.velocity().length();
                for _ in 0..1200 {
                    sim.step(&hill, &InputFrame::default());
                }
                assert!(sim.fall().is_none());
                let released = sim.skier.control.sense.skid.to_degrees();
                eprintln!(
                    "{snow:?} {side} {pressure}: {angle:.1} deg at {speed:.2} m/s, release {released:.1}"
                );
                assert!(released.abs() < 5.);
                (angle, speed)
            };
            let attempts = [0., 0.5, 1.].map(sample);
            for pair in attempts.windows(2) {
                assert!(pair[0].1 > pair[1].1 + 0.75);
            }
            for (angle, _) in attempts {
                if snow == SnowPreset::FirmGroomed {
                    assert!((48.0..60.).contains(&angle));
                    assert!((angle - attempts[0].0).abs() < 3.);
                } else {
                    // A buried ski can slash a little but cannot skid sideways as freely.
                    assert!((5.0..25.).contains(&angle));
                }
            }
        }
    }
}

#[test]
fn a_hockey_stop_works_on_either_side_of_a_loaded_carve() {
    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let mut entry = moving(&hill, SkiPreset::AllMountain, 15.);
    let carve = InputFrame::from_axes(1., 0., 0., 0., Buttons::default()).with_pressure(-0.55);
    for _ in 0..1100 {
        entry.step(&hill, &carve);
    }
    assert!(entry.skier.velocity().length() > 10.);
    for side in [-1., 1.] {
        let mut sim = entry.clone();
        let input = InputFrame::from_axes(side, 0., 0., 1., Buttons::SLIDE).with_body(0., side);
        let mut crossed = false;
        for _ in 0..5000 {
            sim.step(&hill, &input);
            crossed |= sim.skier.control.sense.skid.to_degrees() * side > 45.;
            if sim.skier.velocity().length() < 0.7 {
                break;
            }
        }
        assert!(crossed && sim.fall().is_none());
        assert!(sim.skier.velocity().length() < 0.7);
    }
}

#[test]
fn easing_off_the_left_trigger_reengages_the_edge_with_the_stick_held() {
    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let mut sim = glide(&hill, SkiPreset::AllMountain);
    for (flex, ticks) in [(1., 700), (0., 900)] {
        let input = InputFrame::from_axes(0.65, 0., 0., flex, Buttons::default());
        for _ in 0..ticks {
            sim.step(&hill, &input);
        }
        assert!(sim.fall().is_none());
        let f = sim.skier.control.sense;
        if flex > 0. {
            assert!(f.skid.to_degrees() > 25.);
        } else {
            assert!(f.skid.to_degrees().abs() < 5.);
            assert!(f.edge.iter().all(|angle| angle.to_degrees() > 20.));
        }
    }
}

/// Playtest: "make L2 a bit less sensitive". A finger pulls it all the way in 0.05 s, and
/// a tap of a quarter second used to swing the skis 75 degrees.
#[test]
fn a_tap_on_the_brake_only_scrubs_a_little() {
    let hill = Plane::preset(20., SnowPreset::FirmGroomed);
    let gliding = glide(&hill, SkiPreset::AllMountain);
    let turn = InputFrame::from_axes(1., 0., 0., 0., Buttons::default());
    let brake = InputFrame::from_axes(1., 0., 0., 1., Buttons::default());
    let lost = |held: usize| {
        let mut sim = gliding.clone();
        let (from, mut swung) = (sim.skier.velocity().length(), 0.0_f64);
        for tick in 0..2000 {
            sim.step(&hill, if tick < held { &brake } else { &turn });
            swung = swung.max(sim.skier.control.sense.skid.abs().to_degrees());
        }
        assert!(sim.fall().is_none());
        (from - sim.skier.velocity().length(), swung)
    };
    let ((tap, a), (press, b), (hold, c)) = (lost(150), lost(500), lost(2000));
    println!("{tap:.1}, {press:.1}, {hold:.1} m/s lost, swung {a:.0}, {b:.0}, {c:.0} deg");
    assert!(
        a < 45. && a < 0.7 * c,
        "a tap swings the skis {a:.0} degrees"
    );
    assert!(tap + 1. < press && press + 2. < hold);
}

#[test]
fn pressure_tightens_the_line_and_flex_releases_it() {
    for (snow, slope, ski, side) in [
        (SnowPreset::FirmGroomed, 15., SkiPreset::AllMountain, 1.),
        (SnowPreset::ColdPowder, 25., SkiPreset::Powder, -1.),
    ] {
        let hill = Plane::preset(slope, snow);
        let gliding = glide(&hill, ski);
        let turn = |fore, extend, flex| {
            let mut sim = gliding.clone();
            let input = InputFrame::from_axes(0.45 * side, fore, 0., flex, Buttons::default())
                .with_body(extend, 0.);
            for _ in 0..1750 {
                sim.step(&hill, &input);
            }
            assert!(sim.fall().is_none());
            let v = sim.skier.velocity();
            (side * (-v.x).atan2(v.z).to_degrees(), v.length())
        };
        let (neutral, fast) = turn(0., 0., 0.);
        let (front, _) = turn(1., 0., 0.);
        let (back, _) = turn(-1., 0., 0.);
        let (extend, _) = turn(0., 1., 0.);
        let (_, half) = turn(0., 0., 0.5);
        let (_, flex) = turn(0., 0., 1.);
        println!(
            "{snow:?}: aft {back:.1}, neutral {neutral:.1}, fore {front:.1}, extend {extend:.1} deg, flex {fast:.1} to {half:.1} to {flex:.1} m/s"
        );
        assert!(front > neutral + 3. && back < neutral - 3.);
        assert!(extend > neutral + 2.);
        // A partial turn with LT should scrub speed without stopping.
        assert!(half < fast - 0.4 && flex < half - 0.5 && flex > 0.45 * fast);
    }
}

#[test]
fn braking_assistance_follows_the_grip_left_in_the_snow() {
    use firn_sim::sim::TICK;
    use firn_sim::skier::{Guide, Sense, SteadyTuning};

    let mut guide = Guide::default();
    let tune = SteadyTuning::default();
    let mut f = Sense {
        travel: DVec3::Z * 15.,
        normal: DVec3::Y,
        heading: DVec3::Z,
        support: 1.,
        snow: -DVec3::Z * 4.,
        acceleration: -DVec3::Z * 4.,
        ..Sense::default()
    };
    let mut brake = |f: &Sense| -guide.step(&tune, f, 1., [1., 0.], [0.; 2], TICK).z;
    for _ in 0..500 {
        brake(&f);
    }
    assert!((1.9..=2.).contains(&brake(&f)));
    // Strong drag remains on the body as the ski crosses onto ice.
    f.snow = -DVec3::Z;
    assert!((0.0..=0.5).contains(&brake(&f)));
    f.snow = DVec3::ZERO;
    assert_eq!(brake(&f), 0.);
    f.soft = 1.;
    assert!(brake(&f) > 0.);
    f.support = 0.;
    assert_eq!(brake(&f), 0.);
}

#[test]
fn a_skid_stays_level_when_loading_the_edges_at_speed() {
    let stop = |snow, speed, side, press| {
        let hill = Plane::preset(20., snow);
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::Z,
                speed,
                ..Spawn::default()
            },
            Setup::default(),
        );
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
        }
        let start = sim.snapshot().com;
        let flex = InputFrame::from_axes(side, 0., 0., 1., Buttons::default());
        let set = InputFrame::from_axes(side, 0., 0., 0., Buttons::default()).with_body(1., 0.);
        let mut swung = false;
        let mut pitch = 0_f64;
        for _ in 0..9000 {
            swung |= sim.skier.control.sense.skid * side > 0.9;
            sim.step(&hill, if press && swung { &set } else { &flex });
            assert!(
                sim.fall().is_none(),
                "{snow:?} {speed} m/s, {side}, press {press}"
            );
            let n = sim.skier.control.sense.normal;
            for ski in &sim.skier.feet {
                pitch = pitch.max(ski.pose.forward().dot(n).abs().asin().to_degrees());
            }
            if sim.skier.velocity().length() < 1. {
                let distance = (sim.snapshot().com - start).length();
                println!(
                    "{snow:?} {speed} m/s, {side}, press {press}: {distance:.1} m, peak pitch {pitch:.1} deg"
                );
                assert!(swung && pitch < 12.);
                return distance;
            }
        }
        panic!("still sliding on {snow:?}");
    };
    use SnowPreset::{FirmGroomed, Ice};
    assert!(stop(FirmGroomed, 20., 1., false) < 35.);
    assert!(stop(Ice, 20., 1., false) > 45.);
    for (side, press) in [(-1., true), (1., false)] {
        assert!(stop(FirmGroomed, 28., side, press) < 65.);
    }
}

#[test]
fn holding_a_stop_settles_across_the_slope_until_steering_away() {
    use SnowPreset::{ColdPowder, FirmGroomed};
    for (snow, slope, speed, side, press) in [
        (FirmGroomed, 20., 16., -1., false),
        (FirmGroomed, 12., 16., 1., true),
        (ColdPowder, 30., 25., 1., true),
    ] {
        let hill = Plane::preset(slope, snow);
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::Z,
                speed,
                ..Spawn::default()
            },
            Setup::default(),
        );
        let glide = InputFrame::default();
        let flex = InputFrame::from_axes(side, 0., 0., 1., Buttons::default());
        let set = InputFrame::from_axes(side, 0., 0., 0., Buttons::default()).with_body(1., 0.);
        let go = InputFrame::from_axes(-side, 0., 0., 0., Buttons::default());
        for tick in 0..9500 {
            let input = match tick {
                0..500 => &glide,
                500..1000 => &flex,
                1000..7000 if press => &set,
                1000..7000 => &flex,
                _ => &go,
            };
            sim.step(&hill, input);
            assert!(sim.fall().is_none(), "{snow:?} at {tick}");
            if (5000..7000).contains(&tick) {
                assert!(
                    sim.skier.control.sense.heading.x * side < -0.94,
                    "{snow:?} at {tick}"
                );
                assert!(sim.skier.velocity().length() < 1.2, "{snow:?} at {tick}");
            }
        }
        assert!(sim.skier.velocity().z > 1.5, "{snow:?}");
    }
}

/// Skis lie flat in the air, so the edge says nothing about the stick there. The
/// drawn skier turns and grabs by `stick`, `draw` and `side`.
#[test]
fn both_sticks_are_told_in_the_air() {
    let hill = TestHill::default();
    let start = Spawn {
        x: Lane::Drop.centre(),
        z: 100.,
        speed: 12.,
        heading: DVec3::Z,
    };
    let mut sim = Sim::new(&hill, start, Setup::default());
    // Less than a trick asks for.
    let held = InputFrame::from_axes(0.55, 0., 0., 0., Buttons::default()).with_body(-1., 0.5);
    let mut flown = 0;
    for _ in 0..12_000 {
        let air = sim.snapshot().mode == SkierMode::Airborne;
        flown = if air { flown + 1 } else { 0 };
        sim.step(&hill, &if air { held } else { InputFrame::default() });
        if flown == 300 {
            let c = sim.snapshot().control;
            println!(
                "stick {:.2}, draw {:.2}, edge {:.2}",
                c.stick, c.draw, c.edge_target
            );
            assert!(c.stick > 0.4 && c.draw > 0.99, "{c:?}");
            assert!((c.side - 0.5).abs() < 0.01, "{c:?}");
            return;
        }
        let c = sim.snapshot().control;
        assert!(air || c.draw == 0., "nobody holds the right stick");
    }
    panic!("never flew for 0.3 s");
}

/// Playtest, 2026-12-24: "can right stick maybe do a bit more than just pop? maybe should
/// shift weight?" To a side it turns by itself, digs a held turn in deeper, and opens it
/// when thrown the other way.
#[test]
fn weight_thrown_to_a_side_bends_the_path() {
    for snow in [SnowPreset::SoftGroomed, SnowPreset::ColdPowder] {
        let turned = |left: f64, right: f64| {
            let hill = Plane::preset(20., snow);
            let start = Spawn {
                heading: DVec3::Z,
                speed: 14.,
                ..Spawn::default()
            };
            let mut sim = Sim::new(&hill, start, Setup::default());
            let set = InputFrame::from_axes(left, 0., 0., 0., Buttons::default());
            for i in 0..2500 {
                let right = if i < 500 { 0. } else { right };
                sim.step(&hill, &set.with_body(0., right));
            }
            assert!(sim.fall().is_none(), "{snow:?}, {left}, {right}");
            let v = sim.skier.velocity();
            (-v.x).atan2(v.z).to_degrees()
        };
        let [alone, half, with, against] =
            [(0., 1.), (0.5, 0.), (0.5, 1.), (0.5, -1.)].map(|(l, r)| turned(l, r));
        println!("{snow:?}: {alone:.0}, {half:.0}, {with:.0}, {against:.0} degrees");
        assert!(alone > 10. && with > half + 8. && against < half - 8.);
        assert!(turned(1., 1.) > turned(1., 0.) + 5.);
        // A thumb that pulls down is never quite straight.
        assert!(turned(0., 0.1).abs() < 1.);
    }
}

#[test]
fn half_a_stick_tips_the_chest_before_the_turn_builds() {
    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let gliding = glide(&hill, SkiPreset::AllMountain);
    for side in [-1., 1.] {
        let mut sim = gliding.clone();
        let input = InputFrame::default().with_body(0., side * 0.5);
        let start = sim.skier.upper.pose.up();
        for tick in 1..=900 {
            sim.step(&hill, &input);
            if tick == 200 {
                let tilt = -side * (sim.skier.upper.pose.up() - start).x;
                assert!(tilt > 0.065, "chest at 200 ms {tilt}");
            }
        }
        let v = sim.skier.velocity();
        let heading = (-side * v.x).atan2(v.z).to_degrees();
        assert!(heading > 10., "heading at 900 ms {heading}");
        assert!(sim.fall().is_none());
    }
}

/// Measure the change of path, not how quickly a control target changes.
/// Both runs start on exactly the same loaded edges.
#[test]
fn reversing_an_edge_is_quicker_without_changing_the_stop() {
    let steer = |sign, slow| InputFrame::from_axes(sign, 0., 1., slow, Buttons::default());
    for snow in [SnowPreset::FirmGroomed, SnowPreset::SettledPowder] {
        let hill = Plane::preset(20., snow);
        let mut start = Sim::new(
            &hill,
            Spawn {
                speed: 20.,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup::default(),
        );
        let tune = start.skier.tune.clone();
        let [turn, edge] = tune.measured_rates;
        start.skier.tune.turn_rate = turn;
        start.skier.tune.cross_edge = edge;
        start.skier.tune.carve_tuck = 0.;
        for _ in 0..1000 {
            start.step(&hill, &steer(-1., 0.));
        }
        let heading = |s: &Sim| {
            let v = s.skier.velocity();
            (-v.x).atan2(v.z).to_degrees()
        };
        let initial = heading(&start);
        let reverse = |fast, brake| {
            let mut sim = start.clone();
            if fast {
                sim.skier.tune = tune.clone();
            }
            let mut five = None;
            let input = steer(1., brake);
            for ms in 1..=1200 {
                sim.step(&hill, &input);
                if heading(&sim) > initial + 5. {
                    five.get_or_insert(ms);
                }
            }
            assert!(sim.fall().is_none());
            (five, sim.snapshot().com, sim.skier.velocity())
        };
        let (quick, _, _) = reverse(true, 0.);
        let (steady, _, _) = reverse(false, 0.);
        assert!(
            quick.unwrap() + 50 < steady.unwrap(),
            "{snow:?}: {quick:?} vs {steady:?}"
        );
        assert_eq!(reverse(true, 1.), reverse(false, 1.), "{snow:?}");
    }
}

#[test]
fn keeping_a_tuck_in_a_carve_requires_go() {
    let hill = Plane::preset(25., SnowPreset::FirmGroomed);
    let start = Sim::new(
        &hill,
        Spawn {
            speed: 28.,
            heading: DVec3::Z,
            ..Default::default()
        },
        Setup::default(),
    );
    let link = |go, hold: bool| {
        let mut sim = start.clone();
        if !hold {
            sim.skier.tune.carve_tuck = 0.;
        }
        for side in [0., 0.6, -0.6, 0.6, -0.6] {
            let input = InputFrame::from_axes(side, 0., go, 0., Buttons::default());
            for _ in 0..1200 {
                sim.step(&hill, &input);
            }
        }
        assert!(sim.fall().is_none());
        sim.skier.velocity().length()
    };
    assert_eq!(link(0., true), link(0., false));
    assert!(link(1., true) > link(1., false) + 0.25);
}

#[test]
fn a_clean_carve_stays_tucked_until_it_skids_or_lets_go() {
    for (slope, snow) in [
        (20., SnowPreset::FirmGroomed),
        (25., SnowPreset::SettledPowder),
    ] {
        let hill = Plane::preset(slope, snow);
        let start = Sim::new(
            &hill,
            Spawn {
                speed: 24.,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup::default(),
        );
        for side in [-1., 1.] {
            // How tucked they are after two seconds at full stick.
            let tuck = |go, slow| {
                let mut sim = start.clone();
                let input =
                    |steer, slow| InputFrame::from_axes(steer, 0., go, slow, Buttons::default());
                for _ in 0..800 {
                    sim.step(&hill, &input(0., 0.));
                }
                for _ in 0..2000 {
                    sim.step(&hill, &input(side, slow));
                }
                assert!(sim.fall().is_none());
                sim.snapshot().control.tuck
            };
            let carving = tuck(1., 0.);
            assert!(
                (0.6..0.9).contains(&carving),
                "{snow:?}, side {side}: tuck {carving:.2}"
            );
            assert!(tuck(1., 0.45) < 0.1, "a braked turn opens up");
            assert!(tuck(0., 0.) < 0.1, "letting go stands up");
        }
    }
}

#[test]
fn a_fast_side_stop_keeps_the_legs_together_in_steep_powder() {
    let hill = Plane::preset(50., SnowPreset::SettledPowder);
    for side in [-1., 1.] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::Z,
                speed: 37.,
                ..Spawn::default()
            },
            Setup::default(),
        );
        let mut widest = 0_f64;
        for ms in 0..2400 {
            let (steer, brake) = match ms {
                0..400 => (0., 0.),
                400..850 => (side, 0.),
                850..1020 | 1450..1730 => (-side, 0.),
                1020..1450 | 1730..2080 => (-side, 1.),
                _ => (0., 1.),
            };
            sim.step(
                &hill,
                &InputFrame::from_axes(steer, 0., 0., brake, Buttons::default()),
            );
            let gap = sim.skier.ankle(0).distance(sim.skier.ankle(1));
            widest = widest.max(gap);
        }
        assert!(sim.fall().is_none());
        assert!(widest < 0.9, "side {side}, boots {widest:.2} m apart");
    }
}

#[test]
fn the_skis_leave_a_fast_powder_wedge_together() {
    let hill = Plane::preset(45., SnowPreset::ColdPowder);
    for side in [-1., 1.] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::new(0.16 * side, 0., 1.),
                speed: 36.,
                ..Spawn::default()
            },
            Setup {
                ski: SkiPreset::Float,
                ..Setup::default()
            },
        );
        let mut spread = 0_f64;
        let mut dive = 0_f64;
        for ms in 0..1880 {
            let braking = (360..910).contains(&ms);
            let input = if braking {
                InputFrame::from_axes(-0.25 * side, 0., 0., 1., Buttons::default())
            } else {
                InputFrame::default()
            };
            sim.step(&hill, &input);
            let s = &sim.skier;
            if braking {
                spread = spread.max(s.ankle(0).distance(s.ankle(1)));
            } else if ms >= 910 {
                // The normal component distinguishes one tip diving
                // from the skis simply pointing in towards one another.
                let [a, b] = &s.feet;
                let difference = a.pose.forward() - b.pose.forward();
                dive = dive.max(difference.dot(s.control.sense.normal).abs());
            }
        }
        assert!(sim.fall().is_none());
        assert!(spread > 0.65, "side {side}, wedge only {spread:.2} m");
        assert!(dive < 0.30, "side {side}, split in pitch {dive:.3}");
    }
}
