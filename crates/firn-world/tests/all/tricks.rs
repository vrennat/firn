//! Spins and flips: only for who asks for them, and theirs to land.
//! `cargo run --release -p firn-world --example tricks` prints a table for all jumps.

use super::home;
use firn_sim::math::{PI, wrap_angle};
use firn_sim::skier::{Grab, Landed, Trick, TrickTuning};
use firn_sim::snapshot::SimEvent;
use firn_sim::terrain::Terrain;
use firn_world::leaps::{Leap, leaps};
use firn_world::stunt::{Stunt, Told, attempt};
use firn_world::{World, share};
use std::sync::LazyLock;

/// Jumps of the mountain by their line and the metre they stand at. How long a skier who
/// pops is in the air follows from the speed.
type Spot = (usize, usize);
/// The first of Big Air: 2.2 s at 24 m/s, 3.1 s at 30.
const BIG: Spot = (13, 113);
/// The last of Big Air, mostly taken at the `pace` for a certain time in the air.
const LARGE: Spot = (13, 639);
/// In Freight Yard: 1.5 s at 20 m/s.
const MEDIUM: Spot = (7, 618);
/// The first in Freight Yard: 0.8 s at 14 m/s.
const SMALL: Spot = (7, 86);
/// The steep one in Freight Yard: 2.2 s at 20 m/s.
const STEEP: Spot = (7, 455);

/// The jump nearest to a spot. Jumps move a little whenever somebody works on the mountain.
fn jump((line, at): Spot) -> &'static Leap {
    static JUMPS: LazyLock<Vec<Leap>> = LazyLock::new(|| leaps(home()));
    let off = |j: &Leap| {
        let metre = j.name.rsplit(' ').next().and_then(|m| m.parse().ok());
        at.abs_diff(metre.expect("a jump is named by its metre"))
    };
    let jumps = JUMPS.iter().filter(|j| j.line == line);
    let nearest = jumps.min_by_key(|j| off(j)).expect("a jump on the line");
    assert!(off(nearest) < 40, "{} is far from {at}", nearest.name);
    nearest
}

/// How fast to come in for about so many seconds in the air with a pop, m/s.
fn pace(spot: Spot, air: f64) -> f64 {
    let speeds: Vec<f64> = (14..40).map(f64::from).collect();
    let told = share(&speeds, |&speed| over(spot, &stunt(speed, 0.0, 0.0)).air);
    let enough = told.iter().position(|&told| told >= air);
    speeds[enough.expect("a jump as long as that")]
}

fn stunt(speed: f64, spin: f64, flip: f64) -> Stunt {
    Stunt {
        spin,
        flip,
        speed,
        pop: true,
        push: 0.05,
        ..Stunt::default()
    }
}

fn over(spot: Spot, stunt: &Stunt) -> Told {
    attempt(home(), jump(spot), stunt, |_| {})
}

fn over_min_chest_dot(spot: Spot, stunt: &Stunt) -> (Told, f64) {
    let mut least = 1.0_f64;
    let told = attempt(home(), jump(spot), stunt, |s| {
        least = least.min(s.pelvis.up().dot(s.upper.up()));
    });
    (told, least)
}

/// A flip carries the axis they tip over sideways about along with it. Whoever spins
/// meanwhile used to tip over by that alone, and fell here whenever they let go.
#[test]
fn a_spin_in_a_flip_does_not_tip_itself_over() {
    // Later than that the skis come down across the hill, and that is a fall of its own.
    let told = share(&[1.0, 1.1, 1.2, 1.4], |&until| {
        let trick = Stunt {
            until,
            ..stunt(30., -1., 1.)
        };
        (until, over(BIG, &trick))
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
    let tries = [2.2, 2.35, 2.5, 2.65, 2.8, 2.95, 3.1];
    let told = share(&tries, |&until| {
        let trick = Stunt {
            until,
            ..stunt(28., -1., 1.)
        };
        let mut least = 1.0_f64;
        let told = attempt(home(), jump(BIG), &trick, |s| {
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
    // Opening at 2.0 s leaves the skier between rotations. Opened out they turn
    // slower, so it takes most of another second tucked to land the double. That
    // needs a good three seconds of air.
    let trick = Stunt {
        until: 2.0,
        ..stunt(32., 0., -1.)
    };
    let mut last = None;
    let mut leapt = 0_f64;
    let told = attempt(home(), jump(BIG), &trick, |s| {
        let now = [s.pelvis.q, s.upper.q, s.skis[0].pose.q, s.skis[1].pose.q];
        if let Some(before) = last {
            for (a, b) in now.into_iter().zip(before) {
                leapt = leapt.max(a.angle_between(b));
            }
        }
        last = Some(now);
    });
    assert!(told.fell && told.air > 3., "{told:?}");
    assert!(
        leapt < 0.30,
        "rotated {:.1}° in one tick",
        leapt.to_degrees()
    );

    let double = over(
        BIG,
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
    let trick = Stunt {
        until: 2.5,
        grab: Some((Grab::Safety, 2.5 * 0.9)),
        ..stunt(26., 0., 1.)
    };
    let mut twist = 0_f64;
    let told = attempt(home(), jump(BIG), &trick, |s| {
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
    let trick = Stunt {
        until: 0.5,
        ..stunt(24., 0., 1.)
    };
    let mut least = 1_f64;
    let told = attempt(home(), jump(BIG), &trick, |s| {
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
        ..stunt(20., 0., -1.)
    };
    let (told, least) = over_min_chest_dot(STEEP, &trick);
    assert!(!told.fell && told.over.is_some(), "{told:?}");
    assert!(
        least > 0.34,
        "chest folded {:.0} degrees",
        least.acos().to_degrees()
    );
}

#[test]
fn landing_feedback_measures_speed_into_the_snow_even_when_rotating() {
    let trick = Stunt {
        until: 1.58,
        ..stunt(26., -1., 1.)
    };
    let mut landed = false;
    attempt(home(), jump(BIG), &trick, |s| {
        for event in &s.events {
            if let SimEvent::Landing { speed } = *event {
                let at = s.boots[0].p.lerp(s.boots[1].p, 0.5);
                let into = -s.velocity.dot(home().touch(at).1);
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
    for (spot, speed, spin, flip, holds) in [
        (SMALL, 14., 1., 0., true),
        (BIG, 24., 1., 0., false),
        (BIG, 24., 1., 0., true),
    ] {
        let stunt = Stunt {
            pop: false,
            push: -0.3,
            until: 0.05,
            holds,
            ..stunt(speed, spin, flip)
        };
        tries.push((spot, stunt));
    }
    let told = share(&tries, |(spot, stunt)| over(*spot, stunt));
    for ((spot, stunt), told) in tries.iter().zip(told) {
        let name = &jump(*spot).name;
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
    for (spot, speed, flip, until, stands) in [
        (LARGE, 24.0, -1.0, 0.7, true),
        (LARGE, 24.0, -1.0, 9.0, false),
        (SMALL, 14.0, -1.0, 0.4, false),
    ] {
        let told = over(
            spot,
            &Stunt {
                until,
                ..stunt(speed, 0.0, flip)
            },
        );
        let name = &jump(spot).name;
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
            MEDIUM,
            &Stunt {
                until: 0.8,
                ..stunt(20.0, spin, 0.0)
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

/// Letting go slows a spin a good deal, and a tap of W or S is no flip. Nothing turns the
/// skier to the right angle by itself.
#[test]
fn letting_go_slows_a_spin_and_a_tap_only_trims() {
    let speed = pace(LARGE, 2.0);
    let fly = |stunt: Stunt| {
        let (mut seen, mut twist) = (Vec::new(), 0.0);
        let told = attempt(home(), jump(LARGE), &stunt, |s| {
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
            ..stunt(speed, 1.0, 0.0)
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
                    ..stunt(speed, 0.0, 0.0)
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
    let spin = |(spot, speed), [push, until]: [f64; 2], taps| {
        let push = Stunt {
            push,
            until,
            taps,
            ..stunt(speed, 1.0, 0.0)
        };
        let told = over(spot, &push);
        assert!(!told.fell, "{push:?} {told:?}");
        told.turned[0]
    };
    let plain = spin((LARGE, 26.0), [0.05, 0.7], [none; 2]);
    let braked = spin((LARGE, 26.0), [0.05, 0.7], [against(0.8, 0.5), none]);
    assert!(plain > PI + 1.0, "{plain:.2}");
    assert!(
        (braked - PI).abs() < 0.4,
        "{plain:.2} braked to {braked:.2}"
    );
    let brake = against(0.5, 0.5);
    let stands = spin((BIG, 26.0), [0.05, 0.4], [brake, none]);
    let again = spin((BIG, 26.0), [0.05, 0.4], [brake, with(1.05, 0.6)]);
    assert!(again > stands + 2.0, "{stands:.2}, again {again:.2}");
    for at in [0.05, 0.35, 0.6] {
        for long in [0.18, 0.24] {
            let turned = spin((LARGE, 26.0), [at, at + long], [none; 2]);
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
        tries.push(Stunt {
            until,
            ..stunt(26., 0., flip)
        });
    }
    let back = share(&tries, |stunt| {
        let (mut far, mut back) = (0.0_f64, 0.0_f64);
        attempt(home(), jump(BIG), stunt, |s| {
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
    for (stunt, back) in tries.iter().zip(back) {
        assert!(back < 0.05, "{stunt:?} went back by {back:.2} rad");
    }
}

/// The hint on the screen tells the moment and does nothing itself. Who follows it with
/// an ordinary thumb lands a flip or a 360 on a jump that is long enough. At full speed the
/// first of Big Air is too long for one backflip, and there it means two.
#[test]
fn letting_go_when_the_game_says_so_lands_a_trick() {
    let [back, front, spin] = [[0.0, -1.0], [0.0, 1.0], [1.0, 0.0]];
    let [short, long] = [1.4, 1.6].map(|air| pace(LARGE, air));
    let mut tries = Vec::new();
    for (spot, speed, tricks) in [
        (LARGE, short, vec![back]),
        (LARGE, long, vec![back, front, spin]),
        (STEEP, 18.0, vec![back, front, spin]),
        (BIG, 22.0, vec![back, front, spin]),
        (BIG, 32.0, vec![back]),
    ] {
        for (late, push) in [(0.15, -0.15), (0.3, 0.05)] {
            for &[spin, flip] in &tricks {
                let stunt = Stunt {
                    told: Some(late),
                    push,
                    ..stunt(speed, spin, flip)
                };
                tries.push((spot, stunt));
            }
        }
    }
    let told = share(&tries, |(spot, stunt)| over(*spot, stunt));
    for ((spot, stunt), told) in tries.iter().zip(told) {
        let how = format!("{}, {stunt:?}: {told:?}", jump(*spot).name);
        println!("{how}");
        assert!(told.air > 1.3 && !told.fell, "{how}");
        // A spin stands more often than it is round.
        if stunt.spin != 0.0 {
            assert!(wrap_angle(told.turned[0]).abs() < 0.5, "{how}");
        }
        // On a flight this short there is just time for one round.
        if (*spot, stunt.speed) == (LARGE, short) {
            assert!(wrap_angle(told.turned[1]).abs() < 0.35, "{how}");
        }
    }

    // It is quiet once there is no time left to open up.
    let held = Stunt {
        until: 9.0,
        ..stunt(long, 0.0, 1.0)
    };
    let [mut last, mut down] = [0.0; 2];
    attempt(home(), jump(LARGE), &held, |s| {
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
    use firn_world::stunt::Robot;

    let kicker = jump((12, 380));
    for side in [-1.0, 1.0] {
        let half = Stunt {
            until: 0.35,
            ..stunt(18., side, 0.)
        };
        let mut robot = Robot::new(kicker, half);
        let mut sim = Sim::new(home(), robot.spawn(), Setup::default());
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
            sim.step(home(), &input);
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
        let left = glam::DVec3::Y.cross(kicker.ahead);
        assert!(-side * s.velocity.dot(left) > 2.);
    }
}

/// The rounded change from 25 to 38 degrees keeps the lip in sight
/// for longer than the push. The same again over the tracks.
#[test]
fn a_long_rollover_gives_one_push_per_pop_even_on_retry() {
    use firn_sim::input::InputFrame;
    use firn_sim::sim::{Setup, Sim, Spawn};
    use firn_sim::test_hill::{Lane, TestHill};

    let hill = TestHill::default();
    let spawn = Spawn {
        x: Lane::Groomed.centre(),
        z: 284.,
        heading: glam::DVec3::Z,
        speed: 24.,
    };
    let run = |start| {
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        [false, true].map(|retry| {
            if retry {
                sim.restart(&hill, spawn);
            }
            let mut peak = 0_f64;
            for ms in 0..3000 {
                let steer = if (start..2090).contains(&ms) { 1. } else { 0. };
                let pop = match ms {
                    1120..1520 => -1.,
                    1550..1720 => 1.,
                    _ => 0.,
                };
                let input =
                    InputFrame::from_axes(steer, 0., 0., 0., Default::default()).with_body(pop, 0.);
                sim.step(&hill, &input);
                peak = peak.max(sim.snapshot().trick.rate[0].abs().to_degrees());
            }
            assert!(sim.fall().is_none());
            peak
        })
    };
    for peak in run(1100) {
        assert!((350.0..460.0).contains(&peak), "{peak} deg/s");
    }
    // A shorter preload on the same pitch keeps the whole throw.
    for peak in run(1270) {
        assert!((380.0..460.0).contains(&peak), "{peak} deg/s");
    }
}

/// A held left turn reaches the uphill face of this boot while the
/// body is still descending. The push goes on until the 720 has all of its throw.
#[test]
fn a_held_push_follows_the_rising_face_of_the_boot() {
    use firn_sim::input::InputFrame;
    use firn_sim::math::{atan2, clamp};
    use firn_sim::sim::{Setup, Sim};
    use firn_sim::weather::presets;
    use firn_world::{HOME, leaps::leaps, mountain};

    let weather = &presets()[0];
    let mut hill = World::build(mountain(HOME).unwrap()).unwrap();
    hill.apply_conditions(weather, &Default::default());
    let boot = leaps(&hill)
        .into_iter()
        .find(|j| j.line == 7 && j.name == "Boot at 455")
        .unwrap();
    let mut start = boot.from;
    start.speed = 25.;
    let setup = Setup::in_weather(Default::default(), weather);
    let mut sim = Sim::new(&hill, start, setup);
    let mut landing = None;
    for _ in 0..4600 {
        // Aim along the run-in as in leaps::leap.
        let s = sim.snapshot();
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let past = (feet - boot.lip).dot(boot.ahead);
        let v = s.velocity;
        let speed = v.with_y(0.).length();
        let before = -past / speed.max(1.);
        let steer = if before > 0.46 {
            let aim = boot.lip + boot.ahead * (past + clamp(0.75 * speed, 5., 14.)) - s.com;
            clamp(
                -3. * wrap_angle(atan2(aim.x, aim.z) - atan2(v.x, v.z)),
                -1.,
                1.,
            )
        } else if before > -1.85 {
            -1.
        } else {
            0.
        };
        let body = match before {
            0.44..0.84 => -1.,
            0.2..0.4 => 1.,
            _ => 0.,
        };
        let input =
            InputFrame::from_axes(steer, 0., 0., 0., Default::default()).with_body(body, 0.);
        sim.step(&hill, &input);
        for event in &sim.snapshot().events {
            if let SimEvent::Trick { trick, landed } = event {
                landing = Some((trick.spins, *landed));
            }
        }
    }
    assert_eq!(landing, Some((-4, Landed::Clean)));
    assert!(sim.fall().is_none());
}

/// A friend's recording may come from another build. Numbers this one does not know are
/// passed over and missing ones are today's, so a field that changes its shape needs a
/// new name.
#[test]
fn the_gains_of_another_build_still_read() {
    let other = "(gone:true,due:(0.2,0.9,6.3),arms:(0.5,3.2))";
    let read = ron::from_str::<TrickTuning>(other).expect("the gains of a run log");
    let now = TrickTuning {
        arms: [0.5, 3.2],
        ..Default::default()
    };
    assert_eq!(read, now);
}
