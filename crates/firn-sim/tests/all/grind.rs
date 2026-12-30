//! Skis on rails, through `Sim`, with nothing but the keys a player has. How
//! well robots do on a whole garden of rails is tested in `firn-world`.

use firn_sim::glam::DVec3;
use firn_sim::grind::{Exit, Leg, LipPlan, Mode, Plan, Rail, Style};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::G;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::snow::{ContactProfile, SnowPreset, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, SurfacePoint, Terrain};
use firn_sim::test_hill::Plane;

/// A slope with rails and their heaps of snow on it.
struct Garden {
    slope: Plane,
    rails: Vec<Rail>,
}

impl Garden {
    fn new(degrees: f64, plans: &[(f64, f64, Plan)]) -> Self {
        let slope = Plane::preset(degrees, SnowPreset::FirmGroomed);
        let ground = |x: f64, z: f64| slope.surface(x, z).height;
        let rails = (plans.iter())
            .map(|(x, z, plan)| Rail::build(plan, &ground, *x, *z, DVec3::Z))
            .collect();
        Self { slope, rails }
    }
}

impl Terrain for Garden {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut p = self.slope.surface(x, z);
        for rail in &self.rails {
            let heap = rail.lip().snow(x, z);
            p.height += heap.height;
            p.dhdx += heap.dhdx;
            p.dhdz += heap.dhdz;
        }
        p
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.slope.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.slope.appearance(x, z)
    }
    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}
    fn rails(&self) -> &[Rail] {
        &self.rails
    }
    fn bounds(&self) -> Bounds {
        self.slope.bounds()
    }
}

fn plan(style: Style, width: f64, long: f64) -> Plan {
    Plan {
        name: "test".into(),
        style,
        width,
        height: 0.4,
        legs: vec![Leg {
            long,
            ..Leg::default()
        }],
        round: 0.9,
        lip: LipPlan::default(),
    }
}

/// The same rail behind a heap that ends level with it. Its first touch comes while the
/// skis still stand on the snow.
fn level(plan: Plan) -> Plan {
    let lip = LipPlan {
        gap: 0.0,
        kick: 0.0,
        over: 0.0,
        ..plan.lip
    };
    Plan { lip, ..plan }
}

/// One rail 14 m down a 6 degree slope.
fn one(plan: Plan) -> Garden {
    Garden::new(6.0, &[(0.0, 14.0, plan)])
}

fn start(x: f64, speed: f64) -> Spawn {
    Spawn {
        x,
        z: 0.0,
        heading: DVec3::Z,
        speed,
    }
}

/// Down until it is time, and then up: a pop.
fn flick(now: bool) -> f64 {
    if now { 1.0 } else { -1.0 }
}

fn keys(steer: f64, extend: f64) -> InputFrame {
    InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default()).with_body(extend, 0.0)
}

struct Ride {
    snaps: Vec<Snapshot>,
    exit: Option<Exit>,
}

/// Skis down until a second after the rail. `press` gets the metres along the
/// rail and the seconds on it.
fn ride(hill: &Garden, spawn: Spawn, press: impl Fn(f64, f64) -> InputFrame) -> Ride {
    let mut sim = Sim::new(hill, spawn, Setup::default());
    let (mut snaps, mut exit, mut on, mut after) = (Vec::new(), None, 0.0, 0.0);
    while after < 1.0 && snaps.len() < 9000 {
        let g = &sim.skier.grind;
        let input = if g.mode == Mode::On {
            on += TICK;
            press(g.s, on)
        } else {
            InputFrame::default()
        };
        sim.step(hill, &input);
        let snap = sim.snapshot().clone();
        for event in &snap.events {
            if let SimEvent::RailOff { exit: way, .. } = event {
                exit = Some(*way);
            }
        }
        if exit.is_some() {
            after += TICK;
        }
        snaps.push(snap);
    }
    Ride { snaps, exit }
}

impl Ride {
    fn on(&self) -> impl Iterator<Item = &Snapshot> {
        self.snaps.iter().filter(|s| s.grind.on)
    }
    fn stood(&self) -> bool {
        self.snaps.iter().all(|s| s.mode != SkierMode::Crashed)
    }
    /// Farthest the skis turned to the right and to the left, degrees.
    fn across(&self) -> [f64; 2] {
        self.on().fold([0.0, 0.0], |[a, b], s| {
            let yaw = s.grind.yaw.to_degrees();
            [a.min(yaw), b.max(yaw)]
        })
    }
}

/// On snow a tap turns the skis round. A rail that comes into reach meanwhile stopped
/// them half way, and they ran on across the path.
#[test]
fn a_rail_ahead_does_not_stop_a_turn_into_switch() {
    let hill = Garden::new(6.0, &[(0.0, 40.0, plan(Style::Box, 0.6, 9.0))]);
    let mut approach = Sim::new(&hill, start(0.0, 18.0), Setup::default());
    let mut met = 0;
    for tap in (0..1200).step_by(100) {
        for _ in approach.snapshot().tick..tap {
            approach.step(&hill, &InputFrame::default());
        }
        assert_eq!(approach.snapshot().tick, tap);
        let mut sim = approach.clone();
        for ms in 0..1000 {
            let keys = if ms < 60 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let was = sim.skier.grind.mode;
            sim.step(&hill, &InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, keys));
            let seen = was == Mode::Free && sim.skier.grind.mode == Mode::Aim;
            met += u32::from(seen && (50..500).contains(&ms));
        }
        let s = sim.snapshot();
        let skis = (s.boots[0].forward() + s.boots[1].forward()).normalize();
        let along = skis.dot(s.velocity.normalize());
        assert!(sim.fall().is_none());
        assert!(
            along.abs() > 0.95,
            "tap at {tap} ms: {along:.2} along the path"
        );
    }
    assert!(met > 2, "only {met} turns met the rail");
}

#[test]
fn skis_slide_the_whole_length_of_a_box() {
    let ride = ride(&one(plan(Style::Box, 0.6, 9.0)), start(0.0, 9.0), |_, _| {
        keys(0.0, 0.0)
    });
    assert_eq!(ride.exit, Some(Exit::End));
    assert!(ride.stood());
    let first = ride.on().next().unwrap().com.z;
    let last = ride.on().last().unwrap().com.z;
    assert!(last - first > 6.0, "{first} to {last}");
    assert_eq!(ride.across().map(|a| (a / 10.0).round()), [0.0, 0.0]);
}

#[test]
fn a_rail_never_pushes_along() {
    // The rail lies flat, so all that a slide does to the speed is friction.
    for (style, width) in [(Style::Box, 0.6), (Style::Tube, 0.1), (Style::Square, 0.1)] {
        let mut flat = plan(style, width, 12.0);
        flat.legs[0].up = 6.0;
        let hill = one(flat);
        for (x, speed) in [(0.0, 8.0), (0.35, 10.0), (-0.35, 12.0)] {
            let ride = ride(&hill, start(x, speed), |_, _| keys(0.0, 0.0));
            assert!(ride.stood() && ride.on().count() > 200);
            // Energy of the way they went, from the moment both skis are down.
            let energy = |s: &Snapshot| 0.5 * s.velocity.length_squared() + G * s.com.y;
            let down: Vec<_> = ride.on().skip(150).map(energy).collect();
            let [from, to] = [down[0], down[down.len() - 1]];
            let mean = ride.on().map(|s| s.velocity.length()).sum::<f64>();
            let mean = mean / ride.on().count() as f64;
            let gained = (to - from) / mean;
            // At least half of what the slipperiest rail alone must cost.
            // Crouching or rising moves a little energy too.
            let cost = 0.5 * 0.035 * G * down.len() as f64 * TICK;
            assert!(
                gained < -cost,
                "{style:?} {x} {speed}: {gained:.2} {cost:.2} m/s"
            );
        }
    }
}

#[test]
fn the_pull_toward_a_rail_does_not_change_the_speed_ahead() {
    // Passing 60 cm beside the middle: with a rail there and without one.
    let hill = one(plan(Style::Box, 0.6, 9.0));
    let bare = Garden {
        slope: hill.slope.clone(),
        rails: Vec::new(),
    };
    let speed = |hill: &Garden, legacy: bool| {
        let mut sim = Sim::new(hill, start(0.6, 9.0), Setup::default());
        if legacy {
            sim.skier.tune.rail_guide = 0.;
        }
        for _ in 0..700 {
            sim.step(hill, &InputFrame::default());
        }
        (sim.snapshot().velocity.length(), sim.snapshot().com.x)
    };
    for legacy in [true, false] {
        let ((with, x), (without, free)) = (speed(&hill, legacy), speed(&bare, legacy));
        if legacy {
            assert!(x < 0.5, "not pulled over: {x}");
        } else {
            assert!((x - free).abs() < 1e-6, "pulled too early: {x}");
        }
        assert!(with <= without + 0.02, "{with} against {without} m/s");
    }
}

#[test]
fn a_tap_builds_rotation_before_settling_sideways() {
    let hill = one(plan(Style::Box, 0.8, 18.0));
    for side in [-1., 1.] {
        let mut sim = Sim::new(&hill, start(0., 9.), Setup::default());
        for _ in 0..3000 {
            if sim.skier.grind.mode == Mode::On {
                break;
            }
            sim.step(&hill, &InputFrame::default());
        }
        for _ in 0..450 {
            sim.step(&hill, &InputFrame::default());
        }
        assert_eq!(sim.skier.grind.mode, Mode::On);
        let from = sim.snapshot().grind.yaw;
        let mut arc = Vec::new();
        for tick in 1..=550 {
            sim.step(&hill, &keys(if tick <= 100 { side } else { 0. }, 0.));
            arc.push((sim.snapshot().grind.yaw - from).to_degrees().abs());
        }
        let [early, middle, end] = [99, 199, 549].map(|k| arc[k]);
        println!("tap {side}: {early:.1}, {middle:.1}, {end:.1} deg at 100/200/550 ms");
        assert!((9.0..19.0).contains(&early));
        assert!((35.0..62.0).contains(&middle));
        assert!((84.0..96.0).contains(&end));
        assert_eq!(sim.skier.grind.mode, Mode::On);
        assert!(sim.fall().is_none());
    }
}

#[test]
fn a_fresh_nudge_picks_a_diagonal_on_a_box_and_a_full_tap_still_turns_across() {
    let hill = one(plan(Style::Box, 1.15, 18.));
    for side in [-1., 1.] {
        for (live, far, want) in [
            (false, 0.45, 90.),
            (true, 0.45, 45.),
            (true, 0.60, 67.5),
            (true, 1.00, 90.),
        ] {
            let mut sim = Sim::new(&hill, start(0., 9.), Setup::default());
            sim.skier.tune.rail_release = live;
            let mut on = 0;
            for _ in 0..3000 {
                let steer = if sim.skier.grind.mode == Mode::On {
                    on += 1;
                    match on {
                        200..300 => side * far,
                        // Let the thumb drift back slowly without losing
                        // the angle or starting a spin.
                        300..550 if live && far < 1. => side * 0.4,
                        800..900 => -side,
                        _ => 0.,
                    }
                } else {
                    0.
                };
                sim.step(&hill, &keys(steer, 0.));
                let yaw = -side * sim.snapshot().grind.yaw.to_degrees();
                if on == 750 {
                    assert!((yaw - want).abs() < 4., "{live} {steer} {far}: {yaw}");
                }
                if on == 1350 {
                    assert!(yaw.abs() < 4., "reverse from {want}: {yaw}");
                    break;
                }
            }
            assert_eq!(on, 1350);
        }
    }
}

#[test]
fn a_tap_lays_the_skis_across_and_another_brings_them_back() {
    let hill = one(plan(Style::Box, 0.6, 14.0));
    let tap = |t: f64, at: f64| (at..at + 0.1).contains(&t);
    // Left is a negative stick, and turns the skis to the left.
    for side in [-1.0, 1.0] {
        let ride = ride(&hill, start(0.0, 9.0), |_, t| {
            let steer = if tap(t, 0.1) {
                side
            } else if tap(t, 0.7) {
                -side
            } else {
                0.0
            };
            keys(steer, 0.0)
        });
        assert!(ride.stood());
        let [right, left] = ride.across();
        let (went, other) = if side < 0.0 {
            (left, -right)
        } else {
            (-right, left)
        };
        assert!(went > 70.0 && other < 15.0, "{side}: {right} {left}");
        let last = ride.on().last().unwrap().grind.yaw.to_degrees();
        assert!(last.abs() < 20.0, "{side}: still {last} across at the end");
    }
}

#[test]
fn on_a_narrow_rail_the_skis_go_across_by_themselves_and_swap_in_the_air() {
    let hill = one(plan(Style::Tube, 0.1, 16.0));
    let held = ride(&hill, start(0.02, 9.0), |_, _| keys(0.0, 0.0));
    let [right, left] = held.across();
    assert!(held.stood() && right.abs().max(left) > 75.0);
    let side = if left > 75.0 { 1.0 } else { -1.0 };
    let swap = ride(&hill, start(0.02, 9.0), |_, t| {
        keys(if (0.3..0.4).contains(&t) { side } else { 0.0 }, 0.0)
    });
    let [right, left] = swap.across();
    assert!(
        swap.stood() && right < -70.0 && left > 70.0,
        "{right} {left}"
    );
    // Skis that point along a thin rail are never on it.
    let straight = |s: &&Snapshot| s.grind.on && s.grind.yaw.abs() < 0.4 && s.grind.stance == 1.0;
    let middle = &swap.snaps[..swap.snaps.len() - 1400];
    assert_eq!(middle.iter().filter(straight).count(), 0);
}

/// Farthest the skis get over the slope after the rail, m.
fn high(hill: &Garden, ride: &Ride) -> f64 {
    let end = ride.snaps.iter().rposition(|s| s.grind.on).unwrap();
    let over = |s: &Snapshot| {
        let p = s.skis[0].pose.p;
        p.y - hill.slope.surface(p.x, p.z).height
    };
    ride.snaps[end..].iter().map(over).fold(0.0, f64::max)
}

#[test]
fn a_pop_leaves_upward_and_to_the_side_of_the_left_stick() {
    let hill = one(plan(Style::Box, 0.6, 14.0));
    let glide = ride(&hill, start(0.0, 9.0), |_, _| keys(0.0, 0.0));
    let pop = ride(&hill, start(0.0, 9.0), |s, _| keys(0.0, flick(s > 11.5)));
    assert!(glide.stood() && pop.stood());
    let [low, top] = [&glide, &pop].map(|r| high(&hill, r));
    assert!(top > low + 0.15, "{top} {low}");
    // As good at the very end, where hands are always a little early or late.
    for before in [0.02, 0.1, 0.2] {
        let late = ride(&hill, start(0.0, 9.0), |s, _| {
            keys(0.0, flick(s > 14.0 - 9.0 * before))
        });
        let top = high(&hill, &late);
        assert!(late.stood() && top > low + 0.35, "{before}: {top} {low}");
        let [a, b] = [&late, &glide].map(|r| {
            let v = r.snaps.last().unwrap().velocity;
            v.x.hypot(v.z)
        });
        assert!(a < b + 0.1, "{before}: {a} m/s with a pop, {b} without");
    }

    // The stick is over from so long after the flick until so long after it, s. Two thumbs
    // are never at once. The side counts as long as there is time to get out there: not in
    // the last quarter of a second.
    for (at, from, to, exit, aside) in [
        (0.6, -0.4, -0.06, Exit::End, false),
        (0.6, -0.4, 0.3, Exit::Pop, true),
        (0.6, -0.08, 0.1, Exit::Pop, true),
        (0.6, 0.08, 0.2, Exit::Pop, true),
        (1.15, -0.4, 0.3, Exit::Pop, true),
        (1.4, -0.4, 0.3, Exit::Pop, false),
    ] {
        for side in [-1.0, 1.0] {
            let run = ride(&hill, start(0.0, 9.0), |_, t| {
                let over = (at + from..at + to).contains(&t);
                keys(if over { side } else { 0.0 }, flick(t > at))
            });
            // Left is +x here, and the stick is negative to the left.
            let x = -side * run.snaps.last().unwrap().com.x;
            let right = run.exit == Some(exit) && (x > 0.6) == aside && x > -0.3;
            let case = format!("{side} from {from} to {to} s at {at} s");
            assert!(run.stood() && right, "{case}: {:?}, {x:.2} m", run.exit);
        }
    }
    // Skis that came onto a thin rail straight from the snow lie across it as well, and the
    // legs find something to push off from.
    let thin = plan(Style::Square, 0.28, 14.0);
    for hill in [one(thin.clone()), one(level(thin))] {
        let run = ride(&hill, start(0.0, 9.0), |s, _| keys(0.0, flick(s > 6.0)));
        let over = |s: &Snapshot| {
            let feet = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
            let rail = &hill.rails[0];
            let along = rail.nearest(feet, None);
            let f = rail.at(along);
            (feet - f.p).dot(f.up) * f64::from((6.0..10.0).contains(&along))
        };
        let top = run.snaps.iter().map(over).fold(0.0, f64::max);
        assert!(run.stood() && top > 0.12, "{top} m over it");
    }
    // The right stick alone leaves no rail.
    let held = ride(&hill, start(0.0, 9.0), |_, _| {
        keys(0.0, 0.0).with_body(0.0, 1.0)
    });
    assert_eq!(held.exit, Some(Exit::End));
}

#[test]
fn a_pop_asked_for_just_over_the_rail_still_comes() {
    // The first landing after the lip, crouched on the way to it and flicked up 60 ms
    // before it.
    let hill = one(plan(Style::Box, 0.6, 14.0));
    let run = |press: Option<usize>| {
        let mut sim = Sim::new(&hill, start(0.0, 10.0), Setup::default());
        let mut fast = f64::MIN;
        let mut down = None;
        for i in 0..2600 {
            let extend = match press {
                Some(p) if (p - 200..p).contains(&i) => -1.0,
                Some(p) if (p..p + 40).contains(&i) => 1.0,
                _ => 0.0,
            };
            sim.step(&hill, &keys(0.0, extend));
            // The skis may brush the rail before the weight comes onto it.
            if down.is_some() || sim.skier.grind.load[0] > 500.0 {
                down.get_or_insert(i);
                if down.is_some_and(|d| i > d + 100) {
                    fast = fast.max(sim.snapshot().velocity.y);
                }
            }
        }
        (down.unwrap(), fast)
    };
    let (down, glide) = run(None);
    let (_, pop) = run(Some(down - 60));
    assert!(pop > glide + 1.0, "{pop} against {glide} m/s");
}

#[test]
fn a_rail_nobody_goes_for_changes_nothing() {
    let slope = Garden::new(12.0, &[]);
    let rail_z = 14.0;
    let far = Garden::new(12.0, &[(40.0, rail_z, plan(Style::Tube, 0.1, 10.0))]);
    let run = |hill: &Garden| {
        let mut sim = Sim::new(hill, start(0.0, 8.0), Setup::default());
        for i in 0..4000 {
            let steer = if i % 1600 < 800 { 0.7 } else { -0.7 };
            sim.step(hill, &keys(steer, 0.0));
        }
        sim.snapshot().clone()
    };
    let open = run(&slope);
    assert!(open.com.z > rail_z, "never skied past the rail");
    assert_eq!(open, run(&far));
}

#[test]
fn the_same_keys_give_the_same_slide() {
    let hill = one(plan(Style::Tube, 0.1, 14.0));
    let go = || {
        ride(&hill, start(0.2, 10.0), |s, _| {
            keys(0.0, f64::from(s > 8.0))
        })
    };
    let first = go();
    assert!(first.on().next().is_some(), "never got on the rail");
    assert!(first.exit.is_some(), "never left the rail");
    assert_eq!(first.snaps, go().snaps);
}

#[test]
fn a_touch_from_the_side_stops_the_skier_and_a_hard_hit_hurts() {
    // Straight at the flank of a stone wall that lies across the way.
    let slope = Plane::preset(6.0, SnowPreset::FirmGroomed);
    let ground = |x: f64, z: f64| slope.surface(x, z).height;
    let mut wall = plan(Style::Wall, 0.4, 10.0);
    wall.height = 0.6;
    let across = Rail::build(&wall, &ground, -5.0, 14.0, DVec3::X);
    let hill = Garden {
        slope: slope.clone(),
        rails: vec![across],
    };
    let falls = |speed: f64| {
        // Half a second away, so that they still have that speed.
        let from = Spawn {
            z: 14.0 - 0.6 - 0.5 * speed,
            ..start(0.0, speed)
        };
        let mut sim = Sim::new(&hill, from, Setup::default());
        for _ in 0..2500 {
            sim.step(&hill, &InputFrame::default());
            if sim.snapshot().mode == SkierMode::Crashed {
                return true;
            }
            let feet = sim.snapshot().skis[0].pose.p.z;
            assert!(feet < 14.0, "{speed} m/s: legs through a wall");
        }
        false
    };
    assert!(falls(9.0));
    for speed in [1.0, 2.5, 4.0] {
        assert!(!falls(speed), "fell from a touch at {speed} m/s");
    }
}

/// How far the skis turned on the rail, degrees, + to the left.
fn turned(ride: &Ride) -> f64 {
    let ways: Vec<_> = ride.on().map(|s| s.skis[0].pose.forward()).collect();
    let by = |w: &[DVec3]| w[0].cross(w[1]).y.atan2(w[0].dot(w[1]));
    ways.windows(2).map(by).sum::<f64>().to_degrees()
}

#[test]
fn a_held_stick_turns_all_the_way_round_and_runs_out_into_a_stance() {
    // Left is a negative stick. The stick is over from 0.05 s on the rail for so long,
    // and the skis end so far round. They come onto the tube across it.
    let (boxed, tube) = ((Style::Box, 0.8), (Style::Tube, 0.1));
    for ((style, width), held, least, most) in [
        (boxed, 0.1, 80.0, 100.0),
        (boxed, 1.4, 710.0, 730.0),
        (tube, 0.1, 170.0, 190.0),
        (tube, 0.6, 345.0, 375.0),
    ] {
        let hill = one(plan(style, width, 26.0));
        let go = |side: f64| {
            ride(&hill, start(0.0, 9.0), |s, t| {
                let over = (0.05..0.05 + held).contains(&(t - 0.4)) && s < 24.0;
                keys(if over { side } else { 0.0 }, 0.0)
            })
        };
        let runs = [-1.0, 1.0].map(go);
        for (run, side) in runs.iter().zip([-1.0, 1.0]) {
            let to_last = |s: &&Snapshot| s.grind.end.z - s.com.z > 2.5;
            let settled = Ride {
                snaps: run.snaps.iter().filter(to_last).cloned().collect(),
                exit: run.exit,
            };
            let first = if style == Style::Tube { 400 } else { 0 };
            let snaps = settled.on().skip(first).cloned().collect();
            let angle = -side * turned(&Ride { snaps, exit: None });
            assert!(
                run.stood() && run.exit == Some(Exit::End) && (least..most).contains(&angle),
                "{style:?} {held} s to {side}: {angle:.0} degrees, {:?}",
                run.exit
            );
        }
    }
}

#[test]
fn steering_to_line_up_defaults_to_straight_on_boxes_and_across_on_rails() {
    for (style, width) in [
        (Style::Box, 1.15),
        (Style::Table, 0.9),
        (Style::Tube, 0.1),
        (Style::Square, 0.15),
    ] {
        let hill = one(plan(style, width, 14.0));
        for side in [-1.0, 1.0] {
            let mut sim = Sim::new(&hill, start(0.0, 9.0), Setup::default());
            let mut on = 0;
            for _ in 0..2500 {
                let g = &sim.skier.grind;
                let approach = g.mode == Mode::Aim && -g.s / 9.0 < 0.24;
                let hold = g.mode == Mode::On && on < 80;
                sim.step(
                    &hill,
                    &keys(if approach || hold { side * 0.85 } else { 0.0 }, 0.0),
                );
                let snap = sim.snapshot();
                if snap.grind.on {
                    on += 1;
                    if on == 400 {
                        let target = if matches!(style, Style::Box | Style::Table) {
                            0.0
                        } else {
                            -side * 90.0
                        };
                        let yaw = snap.grind.yaw.to_degrees();
                        assert!(
                            (yaw - target).abs() < 8.0,
                            "{style:?}, {side}: {yaw:.1} degrees"
                        );
                        break;
                    }
                }
            }
            assert_eq!(on, 400, "{style:?} to {side}");
        }
    }
}

#[test]
fn steering_onto_a_rail_turns_nobody_round() {
    let boxed = plan(Style::Box, 0.8, 14.0);
    let hills = [one(boxed.clone()), one(level(boxed))];
    // Over from so long before the skis are down until so long after it, s.
    // The last ones come over only after that, too soon to be about the rail.
    let sticks = [
        (0.4, 0.5, 0.1),
        (1.0, 0.3, 0.4),
        (0.55, 0.3, 9.0),
        (1.0, -0.03, 0.42),
        (1.0, -0.1, 0.45),
    ];
    for (hill, (stick, before, after)) in hills.iter().flat_map(|h| sticks.map(|s| (h, s))) {
        for side in [-1.0, 1.0] {
            let mut sim = Sim::new(hill, start(0.0, 9.0), Setup::default());
            let (mut on, mut snaps) = (0.0, Vec::new());
            for _ in 0..2600 {
                let g = &sim.skier.grind;
                let soon = -g.s / 9.0 < before && g.mode == Mode::Aim;
                on += if g.mode == Mode::On { TICK } else { 0.0 };
                let over = soon || on > f64::max(-before, 0.0) && on < after;
                sim.step(hill, &keys(if over { side * stick } else { 0.0 }, 0.0));
                snaps.push(sim.snapshot().clone());
            }
            let ride = Ride { snaps, exit: None };
            let [right, left] = ride.across();
            assert!(
                ride.stood() && ride.on().count() > 500 && left - right < 105.0,
                "{stick} from {before} to {after} s: {right:.0} to {left:.0}"
            );
        }
    }
}

#[test]
fn a_pop_out_of_a_turn_on_a_thin_rail_goes_to_its_side_at_once() {
    // The stick goes over so long before the flick, s, and turns the skis: they are on their
    // way past straight, light and with nothing to push off from.
    let hill = one(plan(Style::Tube, 0.1, 22.0));
    for before in [0.02, 0.08, 0.14, 0.2, 0.26, 0.35] {
        for side in [-1.0, 1.0] {
            let mut sim = Sim::new(&hill, start(0.02 * side, 9.0), Setup::default());
            let (mut on, mut off, mut after) = (0.0, None, 0.0);
            crate::ski_until(9_000, "a pop off the tube and a second away", || {
                let there = sim.skier.grind.mode == Mode::On;
                on += if there { TICK } else { 0.0 };
                after += if off.is_some() { TICK } else { 0.0 };
                let over = (0.8 - before..0.95).contains(&on) && off.is_none();
                let body = if there { flick(on > 0.8) } else { 0.0 };
                sim.step(&hill, &keys(if over { side } else { 0.0 }, body));
                for event in &sim.snapshot().events {
                    if let SimEvent::RailOff { exit, .. } = event {
                        off = Some((*exit, on - 0.8));
                    }
                }
                assert_ne!(sim.snapshot().mode, SkierMode::Crashed);
                after >= 1.0
            });
            // Left is +x here, and the stick is negative to the left.
            let (exit, late) = off.unwrap();
            let x = -side * sim.snapshot().com.x;
            assert!(
                exit == Exit::Pop && late < 0.33 && x > 0.6,
                "{side}, {before} s before: {exit:?} {late:.2} s after the flick, {x:.2} m"
            );
        }
    }
}

#[test]
fn a_spin_popped_late_on_the_lip_still_gets_onto_a_log() {
    // As in soft snow, where the skis sink in: the tips are over the end of the log by then
    // and the boots a hand below it.
    let mut log = plan(Style::Log, 0.4, 14.0);
    log.lip.over = -0.08;
    let hill = one(log);
    for late in [0.8, 1.0, 1.2, 1.4] {
        for side in [-1.0, 1.0] {
            let mut sim = Sim::new(&hill, start(0.02, 9.0), Setup::default());
            let (mut slid, mut lost) = (0.0, false);
            for _ in 0..3500 {
                let g = &sim.skier.grind;
                let comes = g.mode == Mode::Aim;
                let steer = if comes && g.s > -late { side } else { 0.0 };
                let body = if comes { flick(g.s > -late) } else { 0.0 };
                slid += if g.mode == Mode::On {
                    g.speed * TICK
                } else {
                    0.0
                };
                sim.step(&hill, &keys(steer, body));
                let snap = sim.snapshot();
                lost |= snap.mode == SkierMode::Crashed;
                lost |= (snap.events.iter())
                    .any(|e| matches!(e, SimEvent::RailOff { exit, .. } if *exit != Exit::End));
            }
            let case = format!("{side}, {late} m before the log");
            assert!(!lost && slid > 4.0, "{case}: {slid:.1} m on it, {lost}");
        }
    }
}

#[test]
fn a_spin_goes_through_the_lip_and_off_the_end() {
    let hill = one(plan(Style::Box, 0.8, 12.));
    for sign in [-1., 1.] {
        let mut sim = Sim::new(&hill, start(0., 9.), Setup::default());
        let mut first = None;
        let mut turned = 0.0;
        let mut was = DVec3::Z;
        let mut last = None;
        let mut carried = 0.0_f64;
        let mut landed = false;
        for _ in 0..4500 {
            let g = &sim.skier.grind;
            let active = (g.mode == Mode::Aim && g.weight > 0.) || g.mode == Mode::On;
            let jump = flick(g.s > -2. && g.mode != Mode::Free);
            sim.step(&hill, &keys(if active { sign } else { 0. }, jump));
            let snap = sim.snapshot();
            let f = snap.skis[0].pose.forward();
            turned -= sign * was.cross(f).y.atan2(was.dot(f));
            was = f;
            // The shoulders come round with the skis, or the landing tears them apart.
            let q = snap.pelvis.q.conjugate() * snap.upper.q;
            let wrung = 2. * q.y.abs().atan2(q.w.abs());
            assert!(wrung < 80_f64.to_radians(), "wrung {wrung:.2} rad");
            if snap.grind.on {
                first.get_or_insert(turned);
                last = Some(f);
            }
            if sim.skier.grind.mode == Mode::Away && snap.trick.on {
                let start = last.unwrap();
                carried = carried.max(-sign * start.cross(f).y.atan2(start.dot(f)));
            }
            if carried > 0. && snap.skis.iter().any(|k| k.load > 40.) {
                landed = true;
            }
            assert_ne!(snap.mode, SkierMode::Crashed);
        }
        assert!(first.unwrap() > 1.5, "{first:?}");
        assert!(carried > 0.45);
        assert!(landed);
    }
}

#[test]
fn loading_the_legs_longer_gives_more_air_off_a_box() {
    let hill = one(plan(Style::Box, 0.6, 14.0));
    let peak = |from: f64| {
        let run = ride(&hill, start(0., 9.), |s, _| {
            keys(0., if s < from { 0. } else { flick(s > 12.) })
        });
        assert!(run.stood());
        high(&hill, &run)
    };
    let (tap, full) = (peak(11.6), peak(7.));
    assert!(full > tap + 0.08, "{tap} vs {full}");
}

/// What a flight off a rail was: turned to the right and over in the air, degrees, the
/// half turns to the right it got the credit for, and how long it was, s.
struct Flight {
    turned: f64,
    over: f64,
    named: i8,
    long: f64,
}

#[test]
fn a_spin_off_a_rail_is_let_go_and_taken_up_again_in_the_air() {
    // Off a long flat box over a steep slope there are 1.3 s for it. Right from `from`
    // metres on, let go 0.12 s after the end, and 0.18 s later the sticks again.
    let mut flat = plan(Style::Box, 0.8, 16.0);
    flat.legs[0].up = 14.0;
    let [hill, steep] = [18.0, 28.0].map(|slope| Garden::new(slope, &[(0.0, 14.0, flat.clone())]));
    let fly_over = |hill: &Garden, from: f64, steer: f64, stance: f64| {
        let mut sim = Sim::new(hill, start(0.0, 9.0), Setup::default());
        let mut out = Flight {
            turned: 0.0,
            over: 0.0,
            named: 0,
            long: 0.0,
        };
        let (mut down, mut was) = (0.0, DVec3::Z);
        crate::ski_until(9_000, "a landing off the box", || {
            let g = &sim.skier.grind;
            let off = out.long;
            let spin = g.mode == Mode::On && g.s > from || off > 0.0 && off < 0.12;
            let (steer, stance) = match off {
                _ if spin => (1.0, 0.0),
                0.3..0.8 if down == 0.0 => (steer, stance),
                _ => (0.0, 0.0),
            };
            let input = InputFrame::from_axes(steer, stance, 0.0, 0.0, Buttons::default());
            sim.step(hill, &input);
            let snap = sim.snapshot();
            for event in &snap.events {
                if let SimEvent::Trick { trick, .. } = event {
                    out.named = trick.spins;
                }
            }
            let ski = snap.skis[0].pose.forward();
            let snow = snap.skis.iter().any(|k| k.load > 20.0);
            if down > 0.0 || off > 0.0 && snow {
                down += TICK;
            } else if sim.skier.grind.mode == Mode::Away {
                out.long += TICK;
                out.turned -= was.cross(ski).y.atan2(was.dot(ski)).to_degrees();
                out.over = out.over.max(snap.trick.turned[1].abs().to_degrees());
            }
            was = ski;
            // It is a big drop, and a flip that comes round too late ends on the head.
            snap.mode == SkierMode::Crashed || down >= 1.2
        });
        out
    };
    let fly = |from, steer| fly_over(&hill, from, steer, 0.0);
    let alone = fly(10.0, 0.0);
    let [on, back] = [1.0, -1.0].map(|steer| fly(10.0, steer).turned);
    assert!(alone.long > 0.9, "{} s in the air", alone.long);
    let turned = alone.turned;
    assert!(
        on > turned + 30.0 && back < turned - 30.0,
        "{back:.0} {turned:.0} {on:.0}"
    );
    // A flip needs more than a second for itself, so it takes a steeper slope.
    let over = fly_over(&steep, 10.0, 0.0, -1.0).over;
    assert!(over > 120.0, "{over} degrees over");
    // However far round the skis are when they leave it, the name is for what they turn in
    // the air: about two thirds of a half turn make one.
    for from in [9.0, 11.0] {
        let run = fly(from, 1.0);
        let half = ((run.turned + 60.0) / 180.0).floor();
        assert_eq!(f64::from(run.named), half, "{:.0} degrees", run.turned);
    }
}

/// How a turn off a rail came down on the snow.
#[derive(Clone, Copy, Debug)]
struct Landing {
    /// Degrees turned since the first touch of the rail, to the side of the stick, and how
    /// far of that they went back again.
    turned: f64,
    back: f64,
    /// Skis off the way ahead, degrees, whichever end is ahead.
    skew: f64,
    /// Tails ahead at the touch, and a second later.
    backward: [bool; 2],
    exit: Exit,
    stood: bool,
}

/// Holds the stick to `side` from 0.1 s on the rail until `before` seconds before its end,
/// less than nothing after it. `body` gets the same seconds for the right stick.
fn turn(hill: &Garden, speed: f64, side: f64, before: f64, body: fn(f64) -> f64) -> Landing {
    push(
        hill,
        speed,
        side,
        |on, left| on > 0.1 && left > before,
        body,
    )
}

/// The same with the stick over whenever `over` says so, from the seconds on the rail and the
/// seconds to its end.
fn push(
    hill: &Garden,
    speed: f64,
    side: f64,
    over: impl Fn(f64, f64) -> bool,
    body: fn(f64) -> f64,
) -> Landing {
    let long = hill.rails[0].length();
    // On a thin rail the skis lie across to the side where the skier comes from.
    let mut sim = Sim::new(hill, start(0.02 * side, speed), Setup::default());
    let (mut on, mut off, mut turned, mut most) = (0.0, 0.0, 0.0, 0.0_f64);
    let (mut exit, mut landed, mut after) = (Exit::End, None, 0.0);
    let mut was = DVec3::Z;
    for _ in 0..9_000 {
        let g = &sim.skier.grind;
        let left = match g.mode {
            Mode::On => (long - g.s) / g.speed.max(1.0),
            _ if on > 0.0 => -off,
            _ => f64::INFINITY,
        };
        on += if g.mode == Mode::On { TICK } else { 0.0 };
        off += if g.mode == Mode::Away { TICK } else { 0.0 };
        let over = over(on, left) && landed.is_none();
        let extend = if on > 0.1 { body(left) } else { 0.0 };
        sim.step(hill, &keys(if over { side } else { 0.0 }, extend));
        let snap = sim.snapshot();
        for event in &snap.events {
            if let SimEvent::RailOff { exit: way, .. } = event {
                exit = *way;
            }
        }
        let ski = snap.skis[0].pose.forward() + snap.skis[1].pose.forward();
        let v = snap.velocity;
        let skew = ski.cross(v).y.atan2(ski.dot(v)).to_degrees().abs();
        if landed.is_some() {
            after += TICK;
        } else if on > 0.0 {
            turned -= side * was.cross(ski).y.atan2(was.dot(ski)).to_degrees();
            most = most.max(turned);
            if off > 0.0 && snap.skis.iter().any(|k| k.load > 40.0) {
                landed = Some(skew);
            }
        }
        was = ski;
        assert!(snap.time < 9.0, "never came down");
        if snap.mode == SkierMode::Crashed || after >= 1.0 {
            let skew = landed.unwrap_or(90.0);
            return Landing {
                turned,
                back: most - turned,
                skew: skew.min(180.0 - skew),
                backward: [skew > 90.0, ski.dot(v) < 0.0],
                exit,
                stood: snap.mode != SkierMode::Crashed,
            };
        }
    }
    panic!("never came down after turning on the rail");
}

/// Wide and thin, short and long, so that a turn is at another point at the end of each.
fn tops() -> impl Iterator<Item = Garden> {
    let kinds = [(Style::Box, 0.8), (Style::Square, 0.28), (Style::Tube, 0.1)];
    let long = [12.0, 13.6, 15.2, 16.8, 18.0];
    (kinds.into_iter()).flat_map(move |(style, width)| long.map(|l| one(plan(style, width, l))))
}

#[test]
fn a_turn_held_to_the_snow_comes_down_in_line_and_alike_to_both_sides() {
    for hill in tops() {
        let runs = [-1.0, 1.0].map(|side| turn(&hill, 9.0, side, -9.0, |_| 0.0));
        let rail = &hill.rails[0].plan;
        let case = format!("{:?} of {:.1} m: {runs:?}", rail.style, rail.length());
        let whole = |r: &Landing| r.stood && r.exit == Exit::End && r.back < 5.0;
        assert!(runs.iter().all(|r| whole(r) && r.skew < 33.0), "{case}");
        assert!(
            runs.iter().all(|r| r.backward[0] == r.backward[1]),
            "{case}"
        );
        assert!((runs[0].turned - runs[1].turned).abs() < 20.0, "{case}");
    }
}

#[test]
fn a_turn_let_go_shortly_before_the_end_comes_down_in_line() {
    for hill in tops() {
        for (side, before) in [(-1.0, 0.5), (1.0, 0.32), (-1.0, 0.2)] {
            let run = turn(&hill, 9.0, side, before, |_| 0.0);
            let rail = &hill.rails[0].plan;
            let case = format!(
                "{:?} of {:.1} m, {side}, {before} s: {run:?}",
                rail.style,
                rail.length()
            );
            assert!(
                run.stood && run.exit == Exit::End && run.skew < 25.0,
                "{case}"
            );
            assert_eq!(run.backward[0], run.backward[1], "{case}");
        }
    }
    // A pop that the end cuts short gives more time than the first moment in the air shows.
    // The skis run on and do not swing back.
    let hill = one(plan(Style::Tube, 0.1, 19.5));
    let pop = |left: f64| match left {
        0.06.. => -1.0,
        -0.04..0.06 => 1.0,
        _ => 0.0,
    };
    for side in [-1.0, 1.0] {
        let run = turn(&hill, 9.0, side, -0.02, pop);
        assert!(
            run.stood && run.back < 20.0 && run.skew < 25.0,
            "{side}: {run:?}"
        );
    }
}

#[test]
fn a_stick_held_through_a_pop_off_a_rail_comes_down_in_line() {
    // Across with a tap, and at the end a pop with the stick over, which brings them back.
    // On a slope this steep the flight is long enough for the stick to count as one for the air.
    let pop = |left: f64| match left {
        0.1..0.5 => -1.0,
        -0.02..0.1 => 1.0,
        _ => 0.0,
    };
    for (style, width) in [(Style::Box, 0.8), (Style::Square, 0.28), (Style::Tube, 0.1)] {
        let hill = Garden::new(20.0, &[(0.0, 14.0, plan(style, width, 13.6))]);
        for side in [-1.0, 1.0] {
            let over =
                |on: f64, left: f64| (0.1..0.2).contains(&on) || (-0.35..0.15).contains(&left);
            let run = push(&hill, 9.0, side, over, pop);
            let across = run.turned + run.back;
            assert!(
                run.stood && run.exit == Exit::Pop && across > 60.0 && run.skew < 15.0,
                "{style:?}, {side}: {run:?}"
            );
        }
    }
}

#[test]
fn a_crouch_over_a_rail_is_for_the_next_pop_and_no_grab() {
    let hill = one(plan(Style::Box, 0.6, 16.0));
    // The thumb rests in the middle for a moment after the pop.
    let run = ride(&hill, start(0.0, 9.0), |s, _| {
        let body = match s {
            5.0..6.0 | 12.0.. => 1.0,
            6.0..6.8 => 0.0,
            _ => -1.0,
        };
        keys(0.0, body)
    });
    let over = || run.snaps.iter().filter(|s| s.grind.stance == 1.0);
    assert!(run.stood() && over().filter(|s| !s.grind.on).count() > 200);
    assert!(over().all(|s| s.trick.grab.is_none()));
}

/// Every exit starts with the same half second on the rail and the same
/// braking until the skier is slow enough to load a pop.
fn slow_on_rail(hill: &Garden) -> Sim {
    let mut sim = Sim::new(hill, start(0.0, 5.0), Setup::default());
    let mut on = 0.0;
    crate::ski_until(15_000, "the skier to slow on the rail", || {
        let g = &sim.skier.grind;
        on += if g.mode == Mode::On { TICK } else { 0.0 };
        let braking = g.mode == Mode::On && on > 0.5;
        if braking && g.speed < 1.5 {
            return true;
        }
        let brake = if braking { 1.0 } else { 0.0 };
        sim.step(
            hill,
            &InputFrame::from_axes(0.0, 0.0, 0.0, brake, Buttons::default()),
        );
        let snap = sim.snapshot();
        assert_ne!(snap.mode, SkierMode::Crashed, "fell before slowing down");
        assert!(
            !snap
                .events
                .iter()
                .any(|e| matches!(e, SimEvent::RailOff { .. })),
            "left the rail before slowing down"
        );
        false
    });
    sim
}

/// At a stop the skier steps down to `side`, unless they pop a moment earlier.
fn stop(hill: &Garden, mut sim: Sim, side: f64, pops: bool) -> (Option<Exit>, f64) {
    let (mut stopped, mut exit, mut after) = (0.0, None, 0.0);
    crate::ski_until(15_000, "the skier to step down from the rail", || {
        let g = &sim.skier.grind;
        after += if exit.is_some() { TICK } else { 0.0 };
        let there = g.mode == Mode::On;
        stopped += if there && g.speed < 0.6 { TICK } else { 0.0 };
        assert!(stopped < 0.8, "{side} {pops}: still on it");
        let now = there && g.speed < if pops { 0.75 } else { 0.62 };
        let loads = pops && there && g.speed < 1.5;
        let brake = if there { 1.0 } else { 0.0 };
        let steer = if now { side } else { 0.0 };
        let input = InputFrame::from_axes(steer, 0.0, 0.0, brake, Buttons::default());
        sim.step(
            hill,
            &input.with_body(if loads { flick(now) } else { 0.0 }, 0.0),
        );
        let snap = sim.snapshot();
        assert_ne!(snap.mode, SkierMode::Crashed, "{side} {pops}: fell");
        for event in &snap.events {
            if let SimEvent::RailOff { exit: way, .. } = event {
                exit = Some(*way);
            }
        }
        after >= 1.5
    });
    (exit, sim.snapshot().com.x)
}

#[test]
fn a_skier_who_stops_on_a_rail_steps_down_and_can_pop_off_it() {
    let mut rising = plan(Style::Tube, 0.1, 6.0);
    rising.legs.push(Leg {
        long: 12.0,
        up: 14.0,
        ..Leg::default()
    });
    let boxes = [0.4, 0.8].map(|width| plan(Style::Box, width, 22.0));
    for hill in boxes.into_iter().chain([rising]).map(one) {
        let slow = slow_on_rail(&hill);
        // Left is +x here, and where they go without the stick.
        for (side, pops) in [
            (0.0, false),
            (-1.0, false),
            (1.0, false),
            (-1.0, true),
            (1.0, true),
        ] {
            let (exit, x) = stop(&hill, slow.clone(), side, pops);
            let way = if pops { Exit::Pop } else { Exit::Side };
            let far = if side > 0.0 { -x } else { x };
            let rail = &hill.rails[0].plan;
            assert!(
                exit == Some(way) && far > 0.7,
                "{:?} of {} m, {side}, {pops}: {exit:?}, {x:.2} m",
                rail.style,
                rail.width
            );
        }
    }
}

#[test]
fn a_full_correction_can_override_the_pull_in_the_last_metres() {
    for side in [-1., 1.] {
        let hill = one(level(plan(Style::Box, 0.8, 12.)));
        let mut sim = Sim::new(&hill, start(0., 11.), Setup::default());
        let mut corrected = false;
        for _ in 0..1600 {
            let z = sim.snapshot().com.z;
            if z > 13.1 {
                break;
            }
            let input = if z > 10.8 {
                corrected = true;
                keys(-side, 0.)
            } else {
                keys(0., 0.)
            };
            sim.step(&hill, &input);
        }
        let s = sim.snapshot();
        println!(
            "correcting {side} at {:.2},{:.2}, stick {:.3} vx {:.3}",
            s.com.x, s.com.z, s.control.stick, s.velocity.x
        );
        assert!(corrected);
        assert!(
            -s.control.stick * side > 0.98,
            "rail stole the steering input"
        );
    }
}

#[test]
fn a_switch_approach_yields_in_the_direction_of_travel() {
    // Pivot before reaching the box. The skis face uphill, but left and
    // right stick input and the lateral pull are relative to travel.
    for turn in [-1., 1.] {
        let hill = Garden::new(6., &[(0., 28., level(plan(Style::Box, 0.8, 12.)))]);
        let mut sim = Sim::new(&hill, start(0., 11.), Setup::default());
        let mut aimed = 0;
        for step in 0..3500 {
            let z = sim.snapshot().com.z;
            if z > 27.1 {
                break;
            }
            let input = if (250..1750).contains(&step) {
                let pivot = if step < 350 { turn * 0.2 } else { 0. };
                InputFrame::from_axes(pivot, 0., 0., 0., Buttons::SWITCH)
            } else if z > 24.8 {
                keys(-turn, 0.)
            } else {
                InputFrame::default()
            };
            sim.step(&hill, &input);
            if z > 24.8 && sim.skier.grind.mode == Mode::Aim {
                aimed += 1;
            }
        }
        let s = sim.snapshot();
        assert!(s.com.z > 27.1 && sim.skier.tricks.in_switch());
        assert!(aimed > 120);
        // The recorded edge is in the boot frame, reversed in switch.
        assert!(
            s.control.stick * turn > 0.98,
            "switch steer {}",
            s.control.stick
        );
    }
}

#[test]
fn an_offset_box_leaves_the_run_up_and_the_steering_to_the_skier() {
    let hill = one(level(plan(Style::Box, 0.8, 9.)));
    let bare = Garden {
        slope: hill.slope.clone(),
        rails: vec![],
    };
    for side in [-1., 1.] {
        let mut sim = Sim::new(&hill, start(0.55 * side, 11.), Setup::default());
        let mut free = Sim::new(&bare, start(0.55 * side, 11.), Setup::default());
        for _ in 0..500 {
            sim.step(&hill, &InputFrame::default());
            free.step(&bare, &InputFrame::default());
        }
        let delta = sim.snapshot().com.distance(free.snapshot().com);
        assert!(delta < 1e-6, "moved {delta} m with more than 8 m to go");
        let mut close = false;
        for _ in 0..850 {
            sim.step(&hill, &InputFrame::default());
            let s = sim.snapshot();
            if s.com.z > 13. {
                break;
            }
            assert!(
                s.control.stick.abs() < 0.001,
                "added stick {}",
                s.control.stick
            );
            close |= sim.skier.grind.mode == Mode::Aim;
        }
        assert!(close);
        assert!(sim.snapshot().com.x * side > 0.28, "centred before the lip");
    }
}

#[test]
fn the_bench_catches_a_shin_before_it_reaches_the_table() {
    let ground = Plane::preset(6., SnowPreset::FirmGroomed);
    let mut table = plan(Style::Table, 0.8, 10.);
    table.height = 0.72;
    let rail = Rail::build(
        &table,
        &|x, z| ground.surface(x, z).height,
        -5.,
        14.,
        DVec3::X,
    );
    let hill = Garden {
        slope: ground,
        rails: vec![rail],
    };
    for side in [-1., 1.] {
        let from = Spawn {
            x: 0.,
            z: 14. + side * 4.,
            heading: -side * DVec3::Z,
            speed: 10.,
        };
        let mut sim = Sim::new(&hill, from, Setup::default());
        for _ in 0..700 {
            sim.step(&hill, &InputFrame::default());
            let dist = sim
                .snapshot()
                .boots
                .iter()
                .map(|boot| (boot.p.z - 14.) * side)
                .fold(f64::INFINITY, f64::min);
            assert!(dist > 0.80, "crossed the seat from {side} at {dist:.3} m");
            if sim.fall().is_some() {
                break;
            }
        }
        assert!(sim.fall().is_some(), "missed the bench from {side}");
    }
}

#[test]
fn skiing_parallel_just_outside_a_bench_does_not_trip_a_shin() {
    let mut table = plan(Style::Table, 0.8, 14.);
    table.height = 0.72;
    let hill = Garden::new(6., &[(0., -3., table)]);
    let rail = &hill.rails[0];
    let edge = rail.seat_offset() + Rail::SEAT_WIDTH * 0.5;
    for sign in [-1., 1.] {
        let mut sim = Sim::new(&hill, start(sign * (edge + 0.28), 10.), Setup::default());
        let mut closest = f64::INFINITY;
        for _ in 0..1200 {
            sim.step(&hill, &InputFrame::default());
            assert!(sim.fall().is_none());
            for boot in &sim.snapshot().boots {
                closest = closest.min(boot.p.x * sign - edge);
            }
        }
        assert!((0.08..0.18).contains(&closest), "gap {closest}");
        assert!(sim.snapshot().com.z > 11.);
    }
}

#[test]
fn an_off_balance_crossing_can_slide_off_a_log_still_upright() {
    let mut log = plan(Style::Log, 0.44, 12.);
    log.height = 0.34;
    log.lip.run = 7.5;
    log.lip.kick = 2.6;
    let mut hill = Garden::new(11., &[(0., 14., log)]);
    hill.slope = Plane::preset(11., SnowPreset::Ice);
    for sign in [-1., 1.] {
        let spawn = Spawn {
            z: 8.5,
            ..start(0.5 * sign, 9.85)
        };
        for live in [false, true] {
            let mut sim = Sim::new(&hill, spawn, Setup::default());
            sim.skier.tune.rail_release = live;
            let mut on = 0;
            let mut fell = false;
            for tick in 0..2200 {
                // Cut back just before contact, then let go.
                let steer = match tick {
                    0..380 => 0.95,
                    440..605 => -0.85,
                    _ => 0.,
                };
                sim.step(&hill, &keys(sign * steer, 0.));
                on += usize::from(sim.skier.grind.mode == Mode::On);
                fell |= sim.snapshot().mode == SkierMode::Crashed;
            }
            assert!((250..450).contains(&on), "{sign} {live}: {on}");
            assert_eq!(fell, !live, "{sign} {live}: {on}");
        }
    }
}

#[test]
fn a_ski_grazing_a_tube_on_the_way_past_does_not_start_a_grind() {
    let mut tube = plan(Style::Tube, 0.24, 13.);
    tube.lip.run = 7.5;
    tube.lip.kick = 2.6;
    let mut hill = Garden::new(17., &[(0., 14., tube)]);
    hill.slope = Plane::preset(17., SnowPreset::Ice);
    for sign in [-1., 1.] {
        let angle = 6_f64.to_radians() * sign;
        // The first line grazes the bar. On the closer one the inside
        // boot can still land across it and ride to the end.
        for (live, x, duration) in [
            (false, -2.4, 40..80),
            (true, -2.4, 0..1),
            (true, -0.6, 350..420),
        ] {
            let spawn = Spawn {
                heading: DVec3::new(angle.sin(), 0., angle.cos()),
                ..start(x * sign, 19.)
            };
            let mut sim = Sim::new(&hill, spawn, Setup::default());
            sim.skier.tune.rail_release = live;
            let mut on = 0;
            for _ in 0..1900 {
                sim.step(&hill, &InputFrame::default());
                on += usize::from(sim.skier.grind.mode == Mode::On);
            }
            assert!(duration.contains(&on), "{sign} {live} {x}: {on} ms");
            assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
        }
    }
}

#[test]
fn crossing_the_middle_of_the_lip_on_a_shallow_diagonal_stays_balanced() {
    // Head straight for a point on the lip. With too little time to shed
    // sideways speed, the feet line up but the body goes over the far edge.
    for (style, width, height) in [(Style::Box, 1.15, 0.22), (Style::Tube, 0.24, 0.4)] {
        let mut rail = plan(style, width, 11.);
        rail.height = height;
        rail.lip.run = 7.5;
        rail.lip.gap = 0.5;
        rail.lip.kick = 2.;
        rail.lip.over = 0.05;
        let hill = one(rail);
        for angle in [-10.0f64, 10.] {
            let (x, z) = angle.to_radians().sin_cos();
            let spawn = Spawn {
                heading: DVec3::new(x, 0., z),
                ..start(-14. * x / z, 14.)
            };
            let journey = ride(&hill, spawn, |_, _| InputFrame::default());
            assert_eq!(journey.exit, Some(Exit::End), "{style:?} {angle}");
            assert!(journey.snaps.iter().all(|s| s.mode != SkierMode::Crashed));
        }
    }
}

/// The lip is wider than the box. A slow pop from its shoulder can
/// bring both bases over the middle of the deck well past the nose.
/// Returns whether the rail supported a slide and whether it reached the end.
fn slow_box_entry(x: f64, switch: bool, pop: bool, steer: f64) -> (bool, bool) {
    let mut p = plan(Style::Box, 1.15, 11.);
    p.height = 0.22;
    p.lip.run = 7.5;
    p.lip.kick = 2.;
    let nose = if switch { 24.8 } else { 14. };
    let hill = Garden::new(6., &[(0., nose, p)]);
    let mut sim = Sim::new(&hill, start(x, 8.), Setup::default());
    let mut supported = false;
    let mut finished = false;
    let mut turned = false;
    for tick in 0..6500 {
        let along = sim.snapshot().com.z - nose;
        if along > 16. {
            break;
        }
        let body = if pop && (-7.0..0.5).contains(&along) {
            flick(along >= -1.5)
        } else {
            0.
        };
        let turn = if (-4.5..-0.25).contains(&along) {
            steer
        } else {
            0.
        };
        let mut input = keys(turn, body);
        if switch && tick == 150 {
            input.buttons = Buttons::SWITCH;
        }
        sim.step(&hill, &input);
        let snap = sim.snapshot();
        assert!(
            sim.fall().is_none(),
            "fell at {along} from {x}, switch={switch}"
        );
        turned |= along < -2. && sim.skier.tricks.in_switch();
        if snap.grind.on && sim.skier.grind.mode == Mode::On {
            supported = true;
        }
        finished |= snap.events.iter().any(|e| {
            matches!(
                e,
                SimEvent::RailOff {
                    exit: Exit::End,
                    ..
                }
            )
        });
    }
    assert_eq!(turned, switch);
    assert!(sim.snapshot().com.z > nose + 15.);
    (supported, finished)
}

#[test]
fn slow_pops_from_either_shoulder_land_on_the_box() {
    let rides = [(-1.5, false), (1.5, false), (-1.5, true), (1.5, true)]
        .map(|(x, switch)| slow_box_entry(x, switch, true, 0.));
    assert_eq!(rides, [(true, true); 4]);
}

#[test]
fn turning_away_from_the_box_on_the_lip_still_clears_it() {
    for side in [-1., 1.] {
        let x = side * 1.5;
        // Positive steer turns right, toward -X.
        assert_eq!(slow_box_entry(x, false, true, side), (true, true));
        assert_eq!(slow_box_entry(x, false, true, -side), (false, false));
        assert_eq!(slow_box_entry(x, false, false, 0.), (false, false));
    }
    // With a smaller correction in switch, one ski can brush the edge.
    // The skier should carry on beside the box without falling.
    assert_eq!(slow_box_entry(-1.5, true, true, 0.45), (false, false));
}
