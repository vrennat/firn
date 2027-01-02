//! Riding a full-size pipe from wall to wall with two keys.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{G, PI};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::{SimEvent, Snapshot};
use firn_sim::snow::SnowPreset;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::{Plane, Shaped};
use firn_sim::transition::{Form, Plan, Shapes, Wall};
use firn_sim::walls::{Hit, Keys, Ride, Rider, ride, ride_with, spread};

/// 6.7 m walls, 20 m from lip to lip, 17 degrees, 190 m.
fn superpipe() -> Shaped {
    pipe(8.0)
}

/// The same with a deck of another width, m.
fn pipe(deck: f64) -> Shaped {
    shaped(pipe_plan(deck))
}

fn pipe_plan(deck: f64) -> Plan {
    Plan {
        name: "pipe".into(),
        at: (0.0, 0.0, 0.0),
        bearing: 180.0,
        pitch: 17.0,
        form: Form::Pipe {
            floor: 5.2,
            length: 190.0,
            wander: None,
            twin: None,
        },
        wall: Wall {
            height: 6.7,
            radius: 6.6,
            steep: 82.0,
            ease: 1.2,
            lip: 0.16,
        },
        deck,
        ends: (18.0, 14.0),
    }
}

fn shaped(plan: Plan) -> Shaped {
    Shaped {
        plane: Plane::preset(plan.pitch, SnowPreset::FirmGroomed),
        shapes: Shapes::new(&[plan]).unwrap(),
    }
}

/// On the floor at the top, going `angle` degrees off straight down.
fn start(speed: f64, angle: f64) -> Spawn {
    let a = angle * PI / 180.0;
    Spawn {
        x: -1.5,
        z: 24.0,
        heading: DVec3::new(a.sin(), 0.0, a.cos()),
        speed,
    }
}

/// Rides every one of these to the end, a few at a time.
fn rides(list: &[(f64, f64, Keys)], tune: &SkierTuning) -> Vec<Ride> {
    let (hill, next) = (superpipe(), AtomicUsize::new(0));
    let done = Mutex::new(vec![Ride::default(); list.len()]);
    std::thread::scope(|s| {
        for _ in 0..list.len().min(4) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(speed, angle, keys)) = list.get(i) else {
                        break;
                    };
                    let from = start(speed, angle);
                    let r = ride(
                        &hill,
                        from,
                        Setup::default(),
                        tune.clone(),
                        keys,
                        45.0,
                        |_, _| {},
                    );
                    done.lock().unwrap()[i] = r;
                }
            });
        }
    });
    done.into_inner().unwrap()
}

/// Cross the floor in either direction, then try to change line. The same
/// inputs must work at the mouth where the walls start falling away.
#[test]
fn the_pipe_never_turns_for_the_skier() {
    let hill = superpipe();
    for z in [50., 175.] {
        for side in [-1., 1.] {
            let mut spawn = start(16., 32. * side);
            spawn.z = z;
            spawn.x = side * 1.5;
            let sim = Sim::new(&hill, spawn, Setup::default());
            for stick in [0., -1., -0.3, 0.3, 1.] {
                let mut ride = sim.skier.ride;
                ride.step(&sim.skier, stick, &hill, TICK);
                let turn = ride.stick.expect("on the pipe floor");
                assert!(
                    turn * stick >= 0. && turn.abs() <= stick.abs(),
                    "z {z} side {side}: asked {stick}, got {turn}"
                );
                if side * stick > 0. {
                    assert_eq!(turn, stick, "can always steer back down the pipe");
                }
            }
        }
    }
}

/// A held arc across a low bank should still build angle near the middle.
/// Letting go and turning downhill remain entirely the rider's choice.
#[test]
fn the_skier_can_keep_cutting_across_a_low_bank() {
    let hill = shaped(Plan {
        pitch: 15.35,
        form: Form::Pipe {
            floor: 6.1,
            length: 210.,
            wander: None,
            twin: None,
        },
        wall: Wall {
            height: 4.8,
            radius: 7.,
            steep: 54.,
            ease: 1.8,
            lip: 1.8,
        },
        ends: (22., 25.),
        ..pipe_plan(7.)
    });
    for side in [-1., 1.] {
        let spawn = Spawn {
            x: 0.1 * side,
            z: 40.,
            ..start(16., 24. * side)
        };
        let sim = Sim::new(&hill, spawn, Setup::default());
        let response = |stick| {
            let mut ride = sim.skier.ride;
            ride.step(&sim.skier, stick, &hill, TICK);
            ride.stick.unwrap()
        };
        assert!(response(-side) * -side > 0.2);
        assert_eq!(response(0.), 0.);
        assert_eq!(response(side), side);
    }
}

#[test]
fn crossing_the_pipe_mouth_in_switch_keeps_the_tails_leading() {
    let hill = superpipe();
    let spawn = Spawn {
        x: 0.,
        z: -40.,
        ..start(19., 0.)
    };
    let mut sim = Sim::new(&hill, spawn, Setup::default());
    for tick in 0..3400 {
        let input = InputFrame {
            buttons: if tick == 125 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            },
            ..Default::default()
        };
        sim.step(&hill, &input);
        let s = sim.snapshot();
        if s.com.z >= 0. {
            let tips = s.boots[0].forward() + s.boots[1].forward();
            assert!(sim.skier.tricks.in_switch() && tips.dot(s.velocity) < 0.);
        }
    }
    assert!(sim.skier.ride.on() && sim.snapshot().com.z > 18.);
    // A small unweighting across the floor, with the tails leading.
    let normal = hill
        .surface(sim.snapshot().com.x, sim.snapshot().com.z)
        .normal();
    let k = &mut sim.skier;
    for b in [&mut k.upper, &mut k.pelvis].into_iter().chain(&mut k.feet) {
        b.velocity += normal * 2.;
    }
    let mut landed = false;
    for _ in 0..850 {
        sim.step(&hill, &InputFrame::default());
        landed |= sim
            .snapshot()
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::Landing { .. }));
    }
    assert!(landed && sim.fall().is_none() && sim.skier.tricks.in_switch());
    let mut ride = sim.skier.ride;
    ride.step(&sim.skier, 0.5, &hill, TICK);
    assert!(ride.stick.unwrap() < 0., "steer with the tails leading");
}

#[test]
fn dropping_in_from_either_deck_keeps_the_entry_line() {
    let hill = superpipe();
    for side in [-1., 1.] {
        let spawn = Spawn {
            x: side * 15.,
            z: 48.,
            ..start(19., side * -39.)
        };
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        for _ in 0..1800 {
            sim.step(&hill, &InputFrame::default());
            let s = sim.snapshot();
            assert_eq!(sim.skier.ride.drift(), DVec3::ZERO);
            if s.com.x * side <= 1. {
                let tips = s.boots[0].forward() + s.boots[1].forward();
                assert!(tips.normalize().dot(s.velocity.normalize()) > 0.7);
                break;
            }
        }
        assert!(sim.snapshot().com.x * side <= 1. && sim.fall().is_none());
    }
}

#[test]
fn only_a_supported_deck_entry_skips_the_wall_turn_and_still_counts_impact() {
    let hill = superpipe();
    let mut sim = Sim::new(
        &hill,
        Spawn {
            x: 12.,
            z: 48.,
            ..start(19., -39.)
        },
        Setup::default(),
    );
    let k = &mut sim.skier;
    let mut entry = k.ride;
    let mut wall = k.ride;
    k.skis[0].report.load = 400.;
    entry.step(k, 0., &hill, TICK);

    // The same inward motion just inside the lip, with and without a
    // loaded approach from the deck. The reversal must keep its wall air.
    k.skis[0].report.load = 0.;
    let lip = 2.6 + hill.shapes.list[0].curve.lip_u;
    let shift = DVec3::new(lip - 0.3 - 12., 0.1, 0.);
    for b in [&mut k.upper, &mut k.pelvis].into_iter().chain(&mut k.feet) {
        b.pose.p += shift;
    }
    entry.step(k, -1., &hill, TICK);
    wall.step(k, -1., &hill, TICK);
    assert!(!entry.on());
    assert!(wall.flight().is_some() && wall.stick.is_none());

    k.place(&hill, 0., 60., DVec3::Z, 12.);
    k.skis[0].report.load = 400.;
    for b in [&mut k.upper, &mut k.pelvis].into_iter().chain(&mut k.feet) {
        b.velocity -= DVec3::Y * 10.;
    }
    entry.step(k, 0., &hill, TICK);
    assert!(entry.missed > sim.falls.beside);
}

/// Key held left up one wall, right up the next, pressed a little early or late,
/// all the way or not, from slow and fast starts.
#[test]
fn two_keys_get_down_the_pipe() {
    let mut list = Vec::new();
    for speed in [8.0, 10.0, 12.0] {
        for angle in [45.0, 60.0] {
            for (turn, from) in [(1.0, 0.8), (0.85, 1.5)] {
                let keys = Keys {
                    turn,
                    from,
                    ..Keys::default()
                };
                list.push((speed, angle, keys));
            }
        }
    }
    let rides = rides(&list, &SkierTuning::default());
    for ((speed, angle, _), r) in list.iter().zip(&rides) {
        println!(
            "{speed} m/s {angle} deg: {} hits, fall {:?}",
            r.hits.len(),
            r.fall
        );
    }
    let good = rides
        .iter()
        .filter(|r| r.fall.is_none() && r.hits.len() >= 6);
    let falls = rides.iter().filter(|r| r.fall.is_some()).count();
    assert!(good.count() * 4 >= list.len() * 3, "too few whole rides");
    assert!(falls <= 1, "{falls} falls");

    // Once they have found their speed they fly well clear of the lip and come
    // down high on the same wall, softly and with the skis the way they go.
    let hits: Vec<Hit> = rides
        .iter()
        .flat_map(|r| r.hits.iter().skip(2).copied())
        .collect();
    let mean = |f: fn(&Hit) -> f64| spread(hits.iter().map(f)).0;
    let (over, air) = (mean(|h| h.over), mean(|h| h.air));
    let (under, into) = (mean(|h| h.landing), mean(|h| h.impact));
    let astray = mean(|h| h.astray.abs()).to_degrees();
    println!(
        "{} hits: {over:.2} m over, {air:.2} s, {under:.2} m under the lip, {into:.2} m/s in, {astray:.1} deg",
        hits.len()
    );
    assert!(over > 0.8 && over < 4.0, "{over:.2} m over the lip");
    assert!(air > 1.0, "{air:.2} s in the air");
    assert!(
        under > 0.2 && under < 2.0,
        "lands {under:.2} m under the lip"
    );
    assert!(into < 1.5, "hits the wall at {into:.2} m/s");
    assert!(astray < 6.0, "skis {astray:.1} degrees off the way they go");
}

/// Somebody who lets go of everything is carried from side to side and stands.
#[test]
fn hands_off_stands_too() {
    let keys = Keys {
        turn: 0.0,
        ..Keys::default()
    };
    let list: Vec<_> = [9.0, 12.0]
        .iter()
        .flat_map(|v| [40.0, 60.0].map(|a| (*v, a, keys)))
        .collect();
    for ((speed, angle, _), run) in list.iter().zip(rides(&list, &SkierTuning::default())) {
        assert!(
            run.fall.is_none() && run.done.is_some(),
            "{speed} m/s at {angle} degrees: reached {:.1} m, fall {:?}",
            run.reached,
            run.fall
        );
    }
}

/// Playtest, 2026-12-24, on a run from 8.6 to 16 s: at 11 m/s across the floor, full
/// stick for the coming wall long before it, then left and right in turn. That
/// went straight down the middle for 90 m. Now it gets up a wall.
#[test]
fn a_stick_pressed_too_early_still_reaches_the_wall() {
    // Seconds that each is held, as they were then.
    let pressed = [
        (1.0, 1.5),
        (0.0, 0.25),
        (-1.0, 1.0),
        (1.0, 0.3),
        (-1.0, 0.5),
        (1.0, 0.25),
        (-0.5, 0.4),
        (1.0, 0.25),
        (-0.7, 0.5),
        (1.0, 1.5),
    ];
    let highest = |turned: f64| {
        let hill = superpipe();
        let mut sim = Sim::with_tuning(
            &hill,
            start(12.6, turned * 58.0),
            Setup::default(),
            Default::default(),
        );
        let (mut top, mut left) = (0f64, 0.0);
        let mut keys = pressed.iter();
        let mut stick = 0.0;
        for _ in 0..6_400 {
            left -= TICK;
            if left <= 0.0 {
                (stick, left) = keys.next().copied().unwrap_or((0.0, 9.0));
            }
            let input = InputFrame::from_axes(turned * stick, 0.0, 0.0, 0.0, Buttons::default());
            sim.step(&hill, &input);
            assert!(
                sim.fall().is_none(),
                "falls at {:.1} s",
                sim.snapshot().time
            );
            let s = sim.snapshot();
            if let Some(spot) = hill.spot((s.boots[0].p + s.boots[1].p) * 0.5) {
                top = top.max(spot.height);
            }
        }
        top
    };
    for turned in [1.0, -1.0] {
        let top = highest(turned);
        assert!(top > 5.0, "only {top:.1} m up a wall");
    }
}

/// Legs that work with the bend give a slow skier height. 0.18 m a wall when this
/// was written.
#[test]
fn legs_pump() {
    let list = [(8.0, 60.0, Keys::default())];
    let mut lazy = SkierTuning::default();
    let rest = lazy.leg[1];
    lazy.ride.legs = [rest; 3];
    let height = |t: &SkierTuning| {
        let r = rides(&list, t).remove(0);
        let hits = r.hits.iter().skip(1).take(3).map(|h| h.over);
        spread(hits).0
    };
    let (with, without) = (height(&SkierTuning::default()), height(&lazy));
    assert!(
        with > without + 0.1,
        "{with:.2} m with the legs, {without:.2} without"
    );
}

/// Crouching on the floor and standing up through the bend gives height and never
/// costs it, also when it comes a little early or late or go is held all the time.
#[test]
fn pumping_never_costs_height() {
    let hill = superpipe();
    let heights = |body: &dyn Fn(f64, f64) -> f64, go: f64| {
        let tune = SkierTuning::default();
        let sim = Sim::with_tuning(&hill, start(9.0, 60.0), Setup::default(), tune);
        let mut rider = Rider::new(Keys::default());
        let press = |s: &Snapshot, t: &dyn Terrain| {
            let keys = rider.press(s, t);
            let spot = t.spot((s.boots[0].p + s.boots[1].p) * 0.5);
            let b = spot.map_or(0.0, |p| body(p.height, s.velocity.dot(p.up)));
            InputFrame::from_axes(keys.steer(), 0.0, go, 0.0, Buttons::default()).with_body(b, 0.0)
        };
        let r = ride_with(&hill, sim, press, 24.0, false, |_, _| {});
        assert!(r.fall.is_none(), "{:?}", r.fall);
        let over: Vec<f64> = r.hits.iter().skip(1).take(4).map(|h| h.over).collect();
        assert_eq!(over.len(), 4, "{} hits", r.hits.len());
        spread(over.into_iter()).0
    };
    let still = heights(&|_, _| 0.0, 0.0);
    // Low until so far up the wall on the way up, then tall.
    for from in [0.2, 0.8, 2.0] {
        let pumped = heights(
            &|height, climb| match () {
                _ if climb > 0.0 && height > from => 1.0,
                _ if height < 2.0 => -1.0,
                _ => 0.0,
            },
            0.0,
        );
        println!("{pumped:.2} m standing up from {from} m, {still:.2} m without");
        assert!(pumped > still - 0.1, "{pumped:.2} m, {still:.2} m without");
    }
    let held = heights(&|_, _| 0.0, 1.0);
    println!("{held:.2} m with go held");
    assert!(
        held > still - 0.1,
        "{held:.2} m with go held, {still:.2} without"
    );
}

/// Four metres over the lip, a push away from the wall drops the skier on the deck, and one
/// toward the other side on the flat floor. Both are a bail. Left alone they come
/// down along the wall and ride on.
#[test]
fn only_the_wall_catches_a_high_air() {
    let hill = superpipe();
    let outcome = |push: f64| {
        let tune = SkierTuning::default();
        let mut sim = Sim::with_tuning(&hill, start(16.0, 65.0), Setup::default(), tune);
        let mut rider = Rider::new(Keys::default());
        let mut from = None;
        for _ in 0..20_000 {
            let keys = rider.press(sim.snapshot(), &hill);
            sim.step(&hill, &keys);
            let s = sim.snapshot();
            let (time, rising) = (s.time, s.velocity.y > 0.5);
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let Some(spot) = hill.spot(feet) else { break };
            if from.is_none() && spot.over > 4.0 && !rising {
                from = Some((time, spot.over));
                let push = spot.out * push;
                let k = &mut sim.skier;
                let [a, b] = &mut k.feet;
                for body in [&mut k.upper, &mut k.pelvis, a, b] {
                    body.velocity += push;
                }
            }
            if sim.fall().is_some() || from.is_some_and(|f| time > f.0 + 3.0) {
                break;
            }
        }
        let (_, over) = from.expect("a high air");
        let end = sim.snapshot();
        println!(
            "{push} m/s at {over:.1} m over the lip: {:.1} m from the middle, fell {}",
            end.com.x,
            sim.fall().is_some()
        );
        sim.fall().is_some()
    };
    assert!(!outcome(0.0), "falls without a push");
    assert!(outcome(3.0), "stands after landing on the deck");
    assert!(outcome(-6.0), "stands after landing on the flat");
}

/// A spin that goes out over a narrow deck has no wall below any more. It goes on until
/// there is snow.
#[test]
fn a_spin_goes_on_past_the_deck() {
    let hill = pipe(3.0);
    // Seconds in the air past everything of the wall, and of those in the trick.
    let (past, turning) = {
        let tune = SkierTuning::default();
        let mut sim = Sim::with_tuning(&hill, start(16.0, 65.0), Setup::default(), tune);
        // A pop off the lip with the stick held over is a spin.
        let mut rider = Rider::new(Keys {
            pop: 1.0,
            ..Keys::default()
        });
        let (mut pushed, mut past, mut turning) = (false, 0.0, 0.0);
        for _ in 0..20_000 {
            let s = sim.snapshot();
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let mut keys = rider.press(s, &hill);
            if pushed {
                // Let go before the end of the deck, or a held stick begins another
                // spin at once and hides that the first one was lost.
                keys = InputFrame::default();
            }
            if let Some(spot) = hill.spot(feet).filter(|p| !pushed && p.over > 2.5) {
                pushed = true;
                let k = &mut sim.skier;
                let [a, b] = &mut k.feet;
                for body in [&mut k.upper, &mut k.pelvis, a, b] {
                    body.velocity += spot.out * 5.0;
                }
            }
            sim.step(&hill, &keys);
            let s = sim.snapshot();
            if sim.fall().is_some() || pushed && s.skis.iter().any(|k| k.load > 60.0) {
                break;
            }
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            if pushed && hill.spot(feet).is_none_or(|p| p.top <= 0.8) {
                past += TICK;
                turning += if s.trick.on { TICK } else { 0.0 };
            }
        }
        (past, turning)
    };
    assert!(past > 0.2, "only {past} s past the deck");
    assert!(turning > past - 0.02, "{turning} s of {past} s");
}

/// The hidden help turns the skier in the air and moves the landing toward or
/// away from the wall. It must not push them along the pipe or up.
#[test]
fn the_hand_does_not_push_along() {
    let (hill, tune) = (superpipe(), SkierTuning::default());
    let most = tune.ride.land[2] * G;
    let mut sim = Sim::with_tuning(&hill, start(11.0, 55.0), Setup::default(), tune);
    let mut rider = Rider::new(Keys::default());
    let mut flight: Option<(f64, f64, f64)> = None;
    let mut flights = 0;
    for _ in 0..14_000 {
        let keys = rider.press(sim.snapshot(), &hill);
        sim.step(&hill, &keys);
        let s = sim.snapshot();
        let pull = sim.skier.ride.drift();
        assert!(
            pull.length() <= most + 1e-9,
            "{:.2} m/s² is too much",
            pull.length()
        );
        assert!(pull.y.abs() < 1e-9, "lifts by {:.3} m/s²", pull.y);
        // Down the pipe is +z here, as seen from above.
        assert!(pull.z.abs() < 1e-6, "pushes along by {:.3} m/s²", pull.z);
        let flying = s.skis.iter().all(|k| k.load <= 0.0) && sim.skier.ride.flight().is_some();
        flight = match (flight, flying) {
            (None, true) => Some((s.time, s.velocity.z, s.velocity.z)),
            (Some((t, z, most)), true) => Some((t, z, most.max(s.velocity.z))),
            (Some((t, from, to)), false) => {
                if s.time - t > 0.8 {
                    flights += 1;
                    assert!(
                        to < from + 0.15,
                        "{from:.2} m/s along at the lip, {to:.2} later"
                    );
                }
                None
            }
            (None, false) => None,
        };
    }
    assert!(flights >= 3, "{flights} flights");
}

/// The body stands square to the wall and not to the horizon.
#[test]
fn stands_square_to_the_wall() {
    let hill = superpipe();
    let (mut worst, mut sum, mut n) = (0f64, 0.0, 0.0);
    let from = start(11.0, 55.0);
    ride(
        &hill,
        from,
        Setup::default(),
        SkierTuning::default(),
        Keys::default(),
        25.0,
        |sim, _| {
            let s = sim.snapshot();
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let Some(spot) = hill.spot(feet) else { return };
            let loaded = s.skis.iter().any(|k| k.load > 50.0);
            if loaded && spot.normal.y < 0.5 && spot.to_lip > 0.3 {
                let lean = (s.upper.p - feet)
                    .normalize()
                    .angle_between(spot.normal)
                    .to_degrees();
                (worst, sum, n) = (worst.max(lean), sum + lean, n + 1.0);
            }
        },
    );
    assert!(n > 1000.0, "hardly on the wall: {n} ms");
    assert!(
        sum / n < 20.0 && worst < 45.0,
        "{:.0} degrees off on average, {worst:.0} at worst",
        sum / n
    );
}

/// Nothing about the skier changes where there is no curved wall near.
#[test]
fn no_change_away_from_walls() {
    let plain = Plane::preset(17.0, SnowPreset::FirmGroomed);
    let mut shaped = superpipe();
    shaped.plane = plain.clone();
    let from = Spawn {
        x: 400.0,
        z: 10.0,
        heading: DVec3::Z,
        speed: 6.0,
    };
    let mut a = Sim::new(&plain, from, Setup::default());
    let mut b = Sim::new(&shaped, from, Setup::default());
    for i in 0..9000 {
        let t = f64::from(i) * TICK;
        let keys = InputFrame::from_axes((1.3 * t).sin(), 0.0, 0.0, 0.0, Buttons::default());
        a.step(&plain, &keys);
        b.step(&shaped, &keys);
    }
    assert!(
        a.snapshot()
            .com
            .distance(DVec3::new(from.x, a.snapshot().com.y, from.z))
            > 40.0
    );
    assert_eq!(a.snapshot(), b.snapshot());
}

/// Adding a pipe to one side of a mountain must leave carving on the
/// adjacent slope alone, even level with the middle of a long pipe.
#[test]
fn a_distant_pipe_does_not_change_an_ordinary_turn() {
    let hill = superpipe();
    let at = Spawn {
        x: 150.,
        z: 85.,
        speed: 20.,
        heading: DVec3::Z,
    };
    let mut plain = Sim::new(&hill.plane, at, Setup::default());
    let mut beside = Sim::new(&hill, at, Setup::default());
    for side in [0., 1., -1.] {
        let before = plain.skier.velocity().x;
        let input = InputFrame::from_axes(side, 0., 1., 0., Buttons::default());
        for _ in 0..700 {
            plain.step(&hill.plane, &input);
            beside.step(&hill, &input);
        }
        assert!(plain.fall().is_none());
        if side != 0.0 {
            let across = plain.skier.velocity().x - before;
            assert!(-side * across > 1.0, "stick {side}: no turn on the plain");
        }
        assert_eq!(beside.skier.velocity(), plain.skier.velocity());
    }
}
