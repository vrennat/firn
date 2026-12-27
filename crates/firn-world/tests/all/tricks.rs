//! Spins and flips: only for who asks for them, and theirs to land.
//! `cargo run --release -p firn-world --example tricks` prints a table for all jumps.

use super::park_world as world;
use firn_sim::math::{PI, wrap_angle};
use firn_sim::skier::{Grab, Landed, Trick, TrickTuning};
use firn_sim::snapshot::SimEvent;
use firn_sim::terrain::Terrain;
use firn_world::World;
use firn_world::park::Track;
use firn_world::park::line::Sort;
use firn_world::park::stunt::{Stunt, Told, attempt};
use firn_world::park::trial::share;

fn jumps(world: &World) -> Vec<(&Track, usize)> {
    let tracks = world.park().expect("lanes").tracks();
    (tracks.iter())
        .flat_map(|t| (0..t.features().len()).map(move |i| (t, i)))
        .filter(|(t, i)| matches!(t.features()[*i].sort, Sort::Jump(_)))
        .collect()
}

fn named(name: &str) -> (&'static Track, usize) {
    of(world(), name)
}

fn of<'a>(world: &'a World, name: &str) -> (&'a Track, usize) {
    let named = |(t, i): &(&Track, usize)| t.features()[*i].name == name;
    jumps(world).into_iter().find(named).expect("a jump")
}

fn stunt(spin: f64, flip: f64) -> Stunt {
    Stunt {
        spin,
        flip,
        pace: 1.0,
        pop: true,
        push: 0.05,
        ..Stunt::default()
    }
}

fn over(name: &str, stunt: &Stunt) -> Told {
    let (track, i) = named(name);
    attempt(world(), track, i, stunt, |_| {})
}

fn over_min_chest_dot(name: &str, stunt: &Stunt) -> (Told, f64) {
    let (track, index) = named(name);
    let mut least = 1.0_f64;
    let told = attempt(world(), track, index, stunt, |s| {
        least = least.min(s.pelvis.up().dot(s.upper.up()));
    });
    (told, least)
}

/// A flip carries the axis they tip over sideways about along with it. Whoever spins
/// meanwhile used to tip over by that alone, and fell here whenever they let go.
#[test]
fn a_spin_in_a_flip_does_not_tip_itself_over() {
    // Later than that the skis come down across the hill, and that is a fall of its own.
    let told = share(&[1.3, 1.4, 1.6, 1.8], |&until| {
        let trick = Stunt {
            until,
            pace: 1.2,
            ..stunt(-1., 1.)
        };
        (until, over("Big air", &trick))
    });
    for (until, told) in told {
        assert!(!told.fell, "let go at {until} s: {told:?}");
        let (trick, _) = told.over.expect("a trick");
        // Let go of early, it comes half a turn less far round.
        assert_eq!(trick.flips, 1, "let go at {until} s");
        assert!([-3, -2].contains(&trick.spins), "let go at {until} s");
    }
}

#[test]
fn a_caught_landing_falls_before_the_chest_folds_back_through_the_hips() {
    let (track, index) = named("Big air");
    let tries = [2.2, 2.35, 2.5, 2.65, 2.8, 2.95, 3.1];
    let told = share(&tries, |&until| {
        let trick = Stunt {
            until,
            pace: 1.15,
            ..stunt(-1., 1.)
        };
        let mut least = 1.0_f64;
        let told = attempt(world(), track, index, &trick, |s| {
            least = least.min(s.pelvis.up().dot(s.upper.up()));
        });
        (told, least)
    });
    let mut fell = 0;
    for (until, (told, least)) in tries.iter().zip(told) {
        let folded = least.acos().to_degrees();
        println!("until {until}: chest folded {folded:.0} degrees, {told:?}");
        assert!(told.air > 2., "until {until}: {told:?}");
        assert!(
            least > 0.55,
            "until {until}: chest folded {folded:.0} degrees"
        );
        fell += usize::from(told.fell);
    }
    assert!(fell >= 2, "only {fell} were caught");
}

#[test]
fn over_rotating_with_both_bindings_attached_does_not_snap_into_the_fall() {
    let (track, index) = named("Big air");
    // Opening at 2.08 s leaves the skier between rotations. Opened out they turn
    // slower, so it takes most of another second tucked to land the double. That
    // needs a good three seconds of air.
    let trick = Stunt {
        until: 2.08,
        pace: 1.3,
        ..stunt(0., -1.)
    };
    let mut last = None;
    let mut jump = 0_f64;
    let told = attempt(world(), track, index, &trick, |s| {
        let now = [s.pelvis.q, s.upper.q, s.skis[0].pose.q, s.skis[1].pose.q];
        if let Some(before) = last {
            for (a, b) in now.into_iter().zip(before) {
                jump = jump.max(a.angle_between(b));
            }
        }
        last = Some(now);
    });
    assert!(told.fell && told.air > 3., "{told:?}");
    assert!(jump < 0.30, "rotated {:.1}° in one tick", jump.to_degrees());

    let double = over(
        "Big air",
        &Stunt {
            until: 2.8,
            ..trick
        },
    );
    assert!(!double.fell, "{double:?}");
    let (trick, result) = double.over.expect("a double backflip");
    assert_eq!(trick.flips, -2);
    assert_ne!(result, Landed::Bail);
}

#[test]
fn a_late_grab_cannot_wind_the_shoulders_half_a_turn_past_the_hips() {
    let (track, index) = named("Big air");
    let trick = Stunt {
        until: 2.37,
        pace: 1.05,
        grab: Some((Grab::Safety, 2.37 * 0.9)),
        ..stunt(0., 1.)
    };
    let mut twist = 0_f64;
    let told = attempt(world(), track, index, &trick, |s| {
        let q = s.pelvis.q.conjugate() * s.upper.q;
        twist = twist.max(2. * q.y.abs().atan2(q.w.abs()));
    });
    assert!(told.fell && told.air > 2., "{told:?}");
    assert!(
        twist.to_degrees() < 75.,
        "twisted {:.1}°",
        twist.to_degrees()
    );
}

#[test]
fn a_missed_frontflip_falls_before_the_boot_cuffs_fold_through_both_shins() {
    let (track, index) = named("Extra large table");
    let trick = Stunt {
        until: 0.53,
        pace: 1.2,
        ..stunt(0., 1.)
    };
    let mut least = 1_f64;
    let told = attempt(world(), track, index, &trick, |s| {
        let support = [0, 1].map(|i| {
            let leg = s.pelvis.point(firn_sim::skier::HIP[i]) - s.boots[i].p;
            leg.normalize().dot(s.boots[i].up())
        });
        least = least.min(support[0].max(support[1]));
    });
    assert!(told.fell && told.air > 2., "{told:?}");
    assert!(
        least > 0.4,
        "both legs past {:.1}°",
        least.acos().to_degrees()
    );
}

#[test]
fn landing_a_backflip_absorbs_the_impact_without_folding_in_half() {
    let trick = Stunt {
        told: Some(0.2),
        ..stunt(0., -1.)
    };
    let (told, least) = over_min_chest_dot("Big wind lip", &trick);
    assert!(!told.fell && told.over.is_some(), "{told:?}");
    assert!(
        least > 0.34,
        "chest folded {:.0} degrees",
        least.acos().to_degrees()
    );
}

#[test]
fn landing_feedback_measures_speed_into_the_snow_even_when_rotating() {
    let (track, index) = named("Big air");
    let trick = Stunt {
        until: 1.58,
        pace: 1.1,
        ..stunt(-1., 1.)
    };
    let mut landed = false;
    attempt(world(), track, index, &trick, |s| {
        for event in &s.events {
            if let SimEvent::Landing { speed } = *event {
                let at = s.boots[0].p.lerp(s.boots[1].p, 0.5);
                let into = -s.velocity.dot(world().touch(at).1);
                assert!(
                    into > 4. && (speed - into).abs() < 0.5,
                    "reported {speed} m/s for {into} m/s"
                );
                landed = true;
            }
        }
    });
    assert!(landed);
}

/// Players hold the stick over most of the time, and into turns over every little roll.
/// Only in a big flight, `big` in the tuning, a stick held back means a trick. Over to a
/// side it means one if it stays there after the lip and a whole round fits in.
#[test]
fn without_a_pop_only_a_stick_that_stays_over_is_a_trick() {
    let mut tries = Vec::new();
    for (name, spin, flip, holds) in [
        ("Small table", 1., 0., true),
        ("Big air", 1., 0., false),
        ("Big air", 1., 0., true),
    ] {
        let (track, i) = named(name);
        let stunt = Stunt {
            pop: false,
            push: -0.3,
            until: 0.05,
            holds,
            ..stunt(spin, flip)
        };
        tries.push((track, i, stunt));
    }
    let told = share(&tries, |(t, i, stunt)| {
        attempt(world(), t, *i, stunt, |_| {})
    });
    for ((t, i, stunt), told) in tries.iter().zip(told) {
        let name = &t.features()[*i].name;
        let turns = stunt.flip < 0.0 || stunt.spin != 0.0 && stunt.holds;
        let enough = if stunt.flip < 0.0 {
            [0.9, 1.1]
        } else {
            [1.0, 1.3]
        };
        if !turns || told.air < enough[0] {
            assert!(told.over.is_none(), "{name}: {stunt:?} {told:?}");
            assert!(told.turned == [0.0; 2], "{name}: {stunt:?} {told:?}");
        } else if told.air > enough[1] {
            assert!(told.turned != [0.0; 2], "{name}: {stunt:?} {told:?}");
        }
    }
}

/// Let go at the right moment it stands. Half a second off, or held to the snow, a
/// flip is a fall, and on a small jump there is no right moment.
#[test]
fn letting_go_in_time_lands_a_flip_and_nothing_else_does() {
    for (name, flip, until, stands) in [
        ("Large table", -1.0, 0.8, true),
        ("Large table", -1.0, 9.0, false),
        ("Small table", -1.0, 0.4, false),
    ] {
        let told = over(
            name,
            &Stunt {
                until,
                ..stunt(0.0, flip)
            },
        );
        assert_eq!(told.fell, !stands, "{name} {flip} {until}: {told:?}");
        if stands {
            let (trick, landed) = told.over.expect("a trick");
            assert_eq!(trick.flips, flip as i8, "{name} {flip} {until}: {told:?}");
            assert_ne!(landed, Landed::Bail, "{name} {flip} {until}");
        }
    }
}

#[test]
fn a_pop_and_a_push_spin_round_and_land() {
    for spin in [1.0, -1.0] {
        let told = over(
            "Medium gap",
            &Stunt {
                until: 0.8,
                ..stunt(spin, 0.0)
            },
        );
        let spins = (2.0 * spin) as i8;
        assert_eq!(
            told.over.map(|o| o.0),
            Some(Trick {
                spins,
                flips: 0,
                grab: None
            })
        );
        assert!(!told.fell, "{told:?}");
    }
}

/// The player on 26 December, with keys: "the in air adjustments feel like they need a bit of
/// work". A spin kept three quarters of its speed when they let go, a tap of W or S was a
/// flip and a fall, and help that turns a skier to the right angle they had turned down
/// before.
#[test]
fn letting_go_slows_a_spin_and_a_tap_only_trims() {
    let (track, i) = named("Large table");
    let fly = |stunt: Stunt| {
        let (mut seen, mut twist) = (Vec::new(), 0.0);
        let told = attempt(world(), track, i, &stunt, |s| {
            if s.trick.on {
                seen.push((s.trick.tuck, s.trick.turned, s.trick.rate));
            }
            let [chest, skis] = [s.upper.q, s.boots[0].q].map(|q| q * glam::DVec3::Z);
            twist = chest
                .with_y(0.0)
                .angle_between(skis.with_y(0.0))
                .to_degrees();
        });
        assert!(!told.fell, "{stunt:?} {told:?}");
        // A second and a half later, whatever they did up there.
        assert!(twist < 12.0, "skis on twisted by {twist:.0}: {stunt:?}");
        (told, seen)
    };
    let spin = |until, taps| {
        fly(Stunt {
            until,
            taps,
            ..stunt(1.0, 0.0)
        })
        .1
    };
    let none = ([0.0; 2], [0.0; 2]);
    let seen = spin(0.8, [none; 2]);
    let let_go = seen.iter().rposition(|s| s.0 > 0.3).expect("a tuck");
    let rate = |after: usize| seen[let_go + after].2[0].to_degrees();
    let (held, open) = (rate(0), rate(280));
    assert!(held > 250.0 && open < 0.68 * held, "{held:.0} to {open:.0}");
    // From there on it is theirs. Nothing stops it, and nothing hurries it round.
    for (after, (.., rate)) in seen[let_go + 280..].iter().rev().skip(80).rev().enumerate() {
        let now = rate[0].to_degrees();
        assert!(
            (90.0..open + 30.0).contains(&now),
            "{now:.0} after {after} ms"
        );
    }
    for (_, turned, _) in &seen {
        assert!(turned[1].abs() < 0.45, "a plain spin tips {:.2}", turned[1]);
    }
    // A tap the other way leaves the spin alone. It used to stop it or to double it.
    for ahead in [1.0, -1.0] {
        let tapped = spin(0.8, [([0.0, ahead], [0.9, 0.1]), none]);
        for ms in [1000, 1150] {
            let [plain, now] = [&seen, &tapped].map(|s| s[ms].2[0]);
            assert!((now / plain - 1.0).abs() < 0.1, "{now:.2} for {plain:.2}");
        }
    }
    // Braked to a stand, a tap with the turn takes nothing of it back.
    let mut far = 0.0_f64;
    for (_, turned, _) in spin(
        0.5,
        [([-1.0, 0.0], [0.55, 0.4]), ([1.0, 0.0], [1.05, 0.08])],
    ) {
        assert!(
            turned[0] > far - 0.05,
            "back from {far:.2} to {}",
            turned[0]
        );
        far = far.max(turned[0]);
    }
    // Half a second before the snow, by how long the key is down. A flip would be a fall,
    // so W and S stay a trim for longer.
    for way in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
        let axis = usize::from(way[1] != 0.0);
        for (long, turns) in [(0.08, 8.0..24.0), ([0.12, 0.2][axis], 12.0..35.0)] {
            let tap = |way| {
                let (told, seen) = fly(Stunt {
                    taps: [(way, [0.9, long]), none],
                    ..stunt(0.0, 0.0)
                });
                assert_eq!(told.over, None, "{way:?}");
                seen.last().map_or([0.0; 2], |s| s.1)
            };
            let by = (tap(way)[axis] * way[axis]).to_degrees();
            assert!(turns.contains(&by), "{way:?} turns {by:.0} degrees");
        }
    }
}

/// Held against the turn the stick makes a 180 of what would be more, and held with it
/// again it goes on. And a push that is too long for a tap is a half turn, however short:
/// with less the skis come down across the hill.
#[test]
fn a_spin_is_braked_and_thrown_again_and_a_short_push_is_half_a_turn() {
    let none = ([0.0; 2], [0.0; 2]);
    let [with, against] = [1.0, -1.0].map(|way| move |at, long| ([way, 0.0], [at, long]));
    let spin = |name, pace, [push, until]: [f64; 2], taps| {
        let push = Stunt {
            push,
            until,
            pace,
            taps,
            ..stunt(1.0, 0.0)
        };
        let told = over(name, &push);
        assert!(!told.fell, "{push:?} {told:?}");
        told.turned[0]
    };
    let plain = spin("Large table", 1.0, [0.05, 0.7], [none; 2]);
    let braked = spin("Large table", 1.0, [0.05, 0.7], [against(0.8, 0.5), none]);
    assert!(plain > PI + 1.0, "{plain:.2}");
    assert!(
        (braked - PI).abs() < 0.4,
        "{plain:.2} braked to {braked:.2}"
    );
    let brake = against(0.5, 0.5);
    let stands = spin("Big air", 1.2, [0.05, 0.4], [brake, none]);
    let again = spin("Big air", 1.2, [0.05, 0.4], [brake, with(1.05, 0.6)]);
    assert!(again > stands + 2.0, "{stands:.2}, again {again:.2}");
    for at in [0.05, 0.35, 0.6] {
        for long in [0.18, 0.24] {
            let turned = spin("Large table", 1.0, [at, at + long], [none; 2]);
            assert!((turned - PI).abs() < 0.4, "at {at} for {long}: {turned:.2}");
        }
    }
}

/// Whatever the thumb does and however near the snow is, a flip goes on the way it
/// goes. Below a radian it is only a lean.
#[test]
fn no_flip_is_taken_back() {
    let mut tries = Vec::new();
    for (flip, until) in [(1., 0.2), (-1., 9.)] {
        let (track, i) = named("Big air");
        tries.push((
            track,
            i,
            Stunt {
                until,
                ..stunt(0., flip)
            },
        ));
    }
    let back = share(&tries, |(t, i, stunt)| {
        let (mut far, mut back) = (0.0_f64, 0.0_f64);
        attempt(world(), t, *i, stunt, |s| {
            if s.trick.on {
                let now = s.trick.turned[1] * stunt.flip;
                far = far.max(now);
                if far > 1.0 {
                    back = back.max(far - now);
                }
            } else {
                far = 0.0;
            }
        });
        back
    });
    for ((t, i, stunt), back) in tries.iter().zip(back) {
        let name = &t.features()[*i].name;
        assert!(back < 0.05, "{name}: {stunt:?} went back by {back:.2} rad");
    }
}

/// The hint on the screen tells the moment and does nothing itself. Who follows it with
/// an ordinary thumb lands a flip or a 360 on a jump that is long enough. Out of a tuck the
/// Cannonball is too long for one backflip, and there it means two.
#[test]
fn letting_go_when_the_game_says_so_lands_a_trick() {
    let mut skyline = World::build(firn_world::mountain("skyline").unwrap()).unwrap();
    skyline.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
    let park = world();
    let [back, front, spin] = [[0.0, -1.0], [0.0, 1.0], [1.0, 0.0]];
    let mut tries = Vec::new();
    let tuck = |(track, i): (&Track, usize)| {
        let jump = &track.features()[i];
        track.fast(jump.at) / jump.speed
    };
    let cannonball = of(&skyline, "The Cannonball");
    for (world, name, pace, tricks) in [
        (park, "Large table", 0.86, vec![back]),
        (park, "Large table", 1.0, vec![back, front, spin]),
        (park, "Extra large table", 1.0, vec![back, front, spin]),
        (park, "Big air", 1.0, vec![back, front, spin]),
        (&skyline, "The Cannonball", tuck(cannonball), vec![back]),
    ] {
        let (track, i) = of(world, name);
        for (late, push) in [(0.15, -0.15), (0.3, 0.05)] {
            for &[spin, flip] in &tricks {
                let stunt = Stunt {
                    told: Some(late),
                    push,
                    pace,
                    ..stunt(spin, flip)
                };
                tries.push((world, track, i, stunt));
            }
        }
    }
    let told = share(&tries, |(world, track, i, stunt)| {
        attempt(world, track, *i, stunt, |_| {})
    });
    for ((_, track, i, stunt), told) in tries.iter().zip(told) {
        let how = format!("{}, {stunt:?}: {told:?}", track.features()[*i].name);
        println!("{how}");
        assert!(told.air > 1.3 && !told.fell, "{how}");
        // A spin stands more often than it is round.
        if stunt.spin != 0.0 {
            assert!(wrap_angle(told.turned[0]).abs() < 0.5, "{how}");
        }
        // On a flight this short there is just time for one round.
        if stunt.pace < 1.0 {
            assert!(wrap_angle(told.turned[1]).abs() < 0.35, "{how}");
        }
    }

    // It is quiet once there is no time left to open up.
    let (track, i) = named("Large table");
    let held = Stunt {
        until: 9.0,
        ..stunt(0.0, 1.0)
    };
    let [mut last, mut down] = [0.0; 2];
    attempt(park, track, i, &held, |s| {
        if s.trick.on {
            down = s.time;
            last = if s.trick.due { s.time } else { last };
        }
    });
    assert!(last > 0.0 && down - last > 0.3, "{last:.2}, {down:.2}");
}

/// A half turn is a way into switch. The next steering input still means
/// left or right relative to travel, even while the tips point back up the hill.
#[test]
fn land_a_half_turn_and_ski_both_ways_in_switch() {
    use firn_sim::input::{Buttons, InputFrame};
    use firn_sim::sim::{Setup, Sim};
    use firn_sim::snapshot::{SimEvent, SkierMode};
    use firn_world::park::stunt::Robot;

    let (track, i) = named("Small spine");
    for side in [-1.0, 1.0] {
        let mut robot = Robot::new(
            track,
            i,
            Stunt {
                until: 0.35,
                ..stunt(side, 0.)
            },
        );
        let mut sim = Sim::new(world(), robot.spawn(track, i), Setup::default());
        let mut flew = false;
        let mut landed = None;
        let mut turns = None;
        for ms in 0..12_000 {
            let input = if let Some(at) = landed {
                let steer = if (500..1500).contains(&(ms - at)) {
                    0.5 * side
                } else {
                    0.
                };
                InputFrame::from_axes(steer, 0., 0., 0., Buttons::default())
            } else {
                robot.drive(sim.snapshot())
            };
            sim.step(world(), &input);
            let s = sim.snapshot();
            assert_ne!(s.mode, SkierMode::Crashed);
            flew |= s.mode == SkierMode::Airborne;
            if flew && s.mode == SkierMode::Skiing {
                landed.get_or_insert(ms);
            }
            for e in &s.events {
                if let SimEvent::Trick { trick, .. } = e {
                    turns = Some(trick.spins.abs());
                }
            }
            if landed == Some(ms - 3000) {
                break;
            }
        }
        let s = sim.snapshot();
        assert!(landed.is_some());
        assert_eq!(turns, Some(1));
        for foot in s.boots {
            assert!(foot.forward().dot(s.velocity.normalize()) < -0.9);
        }
        assert!(-side * s.velocity.x > 2.);
    }
}

/// A run log begins with the gains it was skied with. One from 26 December has to open
/// still, so a field that changes its shape needs a new name.
#[test]
fn the_gains_of_an_older_run_log_still_read() {
    let then = "(push:(0.6,0.35),both:0.8,popped:0.35,wound:0.7,big:1.0,steer_grace:0.1,\
        stays:0.17,late:(22.0,9.5,0.06),ahead:0.25,hop:0.5,throw:0.35,\
        plan:((0.2,1.0,4.8),(0.64,0.85,3.4),(0.2,1.17,3.7)),fastest:(7.0,7.5),\
        tight:(4.2,20.0),due:(0.2,0.9,6.3),from:0.2,push_off:(0.15,260.0,350.0),\
        torque:(16.0,18.0,10.0,10.0,0.04),tidy:((9.0,0.55,0.7),(8.0,0.4,0.55)),before:0.4,\
        level:(4.0,2.5),tuck:(0.35,0.8,4.0),tucked:(0.58,1.05,0.35),lead:0.45,\
        together:(12.0,90.0),arms:(0.9,3.2),caught:(0.5,60.0,10.0,30.0),saved:(0.4,0.6,0.9),\
        slide:(6.0,6.0,40.0,0.7),switch:true,sketchy:(0.45,0.45,2.5),settled:(0.2,1.0),\
        mute:0.35,nothing:2.1,grab:(stick:(0.6,0.35),room:0.4,least:0.2,quick:5.0,\
        shape:((0.62,0.7,0.3),(0.56,0.7,0.35),(0.6,0.45,0.05),(0.62,0.8,0.45)),arms:1.0,\
        caught:0.5,legs:0.5,opens:2.0))";
    let read = ron::from_str::<TrickTuning>(then).expect("the gains of a run log");
    assert_eq!(read.arms, [0.9, 3.2]);
}
