//! The simulation as a whole: restart, pin, recording and what it publishes.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Recording, Setup, Sim, Spawn};
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::ContactProfile;
use firn_sim::snow::SnowPreset;
use firn_sim::snow::SurfaceDesc;
use firn_sim::terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain};
use firn_sim::test_hill::Plane;

fn hill() -> Plane {
    Plane::preset(12.0, SnowPreset::FirmGroomed)
}

#[test]
fn crossing_an_older_pair_of_ski_tracks_reloads_opposite_boot_first_on_the_return() {
    let hill = Plane::new(
        18.,
        &SnowPreset::ColdPowder.over_base(0.4, SnowPreset::FirmGroomed),
        &Default::default(),
    );
    let mut first = Sim::new(
        &hill,
        Spawn {
            z: -6.,
            speed: 16.,
            ..start()
        },
        Setup::default(),
    );
    let straight = InputFrame::default();
    for _ in 0..2200 {
        first.step(&hill, &straight);
        assert!(
            !first
                .snapshot()
                .events
                .iter()
                .any(|e| matches!(e, SimEvent::TrackCatch { .. }))
        );
    }
    for side in [-1., 1.] {
        let mut spawn = Spawn {
            x: 0.,
            z: 0.,
            speed: 14.,
            heading: DVec3::new(0.5 * side, 0., 0.75_f64.sqrt()),
        };
        // Aim both boots across the line at 0.7 s.
        let mut aim = Sim::new(&hill, spawn, Setup::default());
        for _ in 0..700 {
            aim.step(&hill, &straight);
        }
        let [l, r] = &aim.snapshot().skis;
        spawn.x -= (l.pose.p.x + r.pose.p.x) * 0.5;
        for clear in [false, true] {
            let mut sim = Sim::new(&hill, spawn, Setup::default());
            sim.tiles = first.tiles.clone();
            let mut order = Vec::new();
            for tick in 1..=1200 {
                if clear && tick == 600 {
                    sim.clear_tracks();
                }
                sim.step(&hill, &straight);
                for &e in &sim.snapshot().events {
                    if let SimEvent::TrackCatch { ski, strength } = e {
                        assert!((620..850).contains(&tick));
                        assert!((0.2..=1.).contains(&strength));
                        assert!(sim.snapshot().skis[ski].load >= 65.);
                        order.push(ski);
                    }
                }
            }
            if clear {
                assert!(order.is_empty());
            } else {
                let leading = usize::from(side < 0.);
                assert_eq!(order, [leading, 1 - leading]);
            }
        }
    }
}

fn start() -> Spawn {
    Spawn {
        x: 0.0,
        z: 0.0,
        heading: DVec3::Z,
        speed: 8.0,
    }
}

fn hold(buttons: Buttons) -> InputFrame {
    InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, buttons)
}

#[test]
fn a_continuous_crust_fracture_has_one_onset_per_ski() {
    let hill = Plane::preset(20.0, SnowPreset::Crust);
    let input = InputFrame::from_axes(0.65, 0.0, 0.0, 0.0, Buttons::default());
    let mut sim = Sim::new(&hill, start(), Setup::default());
    for _ in 0..2 {
        let mut broken = [0; 2];
        let mut heard = [0; 2];
        let mut last = [None; 2];
        for tick in 0..1500 {
            sim.step(&hill, &input);
            for (i, ski) in sim.skier.skis.iter().enumerate() {
                broken[i] += usize::from(ski.report.crust_broke);
            }
            for event in &sim.snapshot().events {
                if let SimEvent::CrustBreak { ski } = *event {
                    assert!(sim.skier.skis[ski].report.crust_broke);
                    assert!(last[ski].is_none_or(|before| tick - before >= 100));
                    last[ski] = Some(tick);
                    heard[ski] += 1;
                }
            }
        }
        for i in 0..2 {
            assert!(broken[i] > 50, "no sustained fracture on ski {i}");
            assert!(
                (1..=6).contains(&heard[i]),
                "{} onsets on ski {i}",
                heard[i]
            );
        }
        sim.clear_tracks();
        sim.restart(&hill, start());
    }
}

#[test]
fn a_recording_runs_the_same_twice() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    let mut tape = Recording::new(start(), Setup::default());
    for i in 0..3000 {
        let steer = if i < 1000 { 0.0 } else { 0.5 };
        let input = InputFrame::from_axes(steer, 0.0, 0.0, 0.0, Buttons::default());
        tape.push(input);
        sim.step(&hill, &input);
    }
    assert!(
        sim.snapshot().com.x < -1.0,
        "the recorded turn never started"
    );
    let mut again = Sim::new(&hill, tape.spawn, tape.setup);
    for input in tape.ticks() {
        again.step(&hill, &input);
    }
    assert_eq!(sim.snapshot(), again.snapshot());
    assert_eq!(sim.marks, again.marks);
    assert_eq!(sim.tiles.net_mass(), again.tiles.net_mass());
}

#[test]
fn a_pin_across_a_steep_face_keeps_its_bearing() {
    let hill = Plane::preset(54., SnowPreset::ColdPowder);
    for side in [-1., 1.] {
        let pin = Spawn {
            heading: DVec3::new(0.6 * side, 0., 0.8),
            speed: 0.,
            ..start()
        };
        let mut sim = Sim::new(&hill, start(), Setup::default());
        sim.set_pin(Some(pin));
        for _ in 0..1000 {
            sim.step(&hill, &hold(Buttons::RESTART));
            if sim.snapshot().events.contains(&SimEvent::Restart) {
                break;
            }
        }
        let s = sim.snapshot();
        assert!(s.events.contains(&SimEvent::Restart));
        assert_eq!(sim.pin(), Some(pin));
        assert_eq!(s.velocity, DVec3::ZERO);
        for ski in &s.skis {
            let aim = ski.pose.forward().with_y(0.).normalize();
            assert!(aim.distance(pin.heading) < 1e-9, "{aim:?}");
        }
    }
}

#[test]
fn restart_returns_to_the_pin_and_keeps_tracks() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    for _ in 0..500 {
        sim.step(&hill, &hold(Buttons::default()));
    }
    sim.step(&hill, &hold(Buttons::SET_PIN));
    let pin = sim.pin().expect("pin is set");
    for _ in 0..1000 {
        sim.step(&hill, &hold(Buttons::default()));
    }
    let tracks = sim.tiles.len();
    let mut restarts = 0;
    for _ in 0..800 {
        sim.step(&hill, &hold(Buttons::RESTART));
        restarts += sim
            .snapshot()
            .events
            .iter()
            .filter(|e| matches!(e, SimEvent::Restart))
            .count();
    }
    assert_eq!(restarts, 1);
    let at = sim.snapshot().com;
    assert!((at.x - pin.x).hypot(at.z - pin.z) < 2.0, "{at} {pin:?}");
    assert!(sim.tiles.len() >= tracks);
}

/// A slope that knows a better place to start again than where a skier got to.
struct Lane {
    slope: Plane,
    asked_from: std::cell::Cell<f64>,
}

impl Lane {
    const TOP: f64 = 5.0;
}

impl Terrain for Lane {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.slope.surface(x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.slope.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.slope.appearance(x, z)
    }
    fn bounds(&self) -> Bounds {
        self.slope.bounds()
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn again(&self, x: f64, z: f64) -> Option<Spawn> {
        assert!(x.abs() < 3.0, "asked from {x}, {z}");
        self.asked_from.set(z);
        Some(Spawn {
            z: Self::TOP,
            ..start()
        })
    }
}

/// A slope with trees on it.
struct Wood {
    slope: Plane,
    trees: Vec<Obstacle>,
}

impl Terrain for Wood {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.slope.surface(x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.slope.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.slope.appearance(x, z)
    }
    fn bounds(&self) -> Bounds {
        self.slope.bounds()
    }
    fn obstacles(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        let near = |o: &&Obstacle| (o.position.x - x).hypot(o.position.z - z) < r + o.radius;
        self.trees.iter().filter(near).for_each(visit);
    }
}

/// A skier doing 20 m/s straight past a tower barely nudges the side
/// of it. The same skier headed straight into it catches the ski first.
#[test]
fn a_post_distinguishes_a_graze_from_a_direct_hit() {
    for side in [1., -1.] {
        for (offset, crash, bump) in [(0., true, false), (1., false, true), (1.3, false, false)] {
            let post = Obstacle {
                kind: ObstacleKind::Tree,
                position: DVec3::new(side * offset, -1., if crash { 4. } else { 0.04 }),
                radius: 0.75,
                height: 20.,
                variant: Obstacle::PART,
            };
            let wood = Wood {
                slope: hill(),
                trees: vec![post],
            };
            let mut sim = Sim::new(
                &wood,
                Spawn {
                    speed: 20.,
                    ..start()
                },
                Setup::default(),
            );
            let mut brushed = false;
            for _ in 0..400 {
                sim.step(&wood, &InputFrame::default());
                brushed |= sim
                    .snapshot()
                    .events
                    .iter()
                    .any(|e| matches!(e, SimEvent::ObstacleHit { .. }));
                if sim.fall().is_some() {
                    break;
                }
            }
            assert_eq!(sim.fall().is_some(), crash, "post at {:?}", post.position);
            assert_eq!(brushed, bump, "post at {:?}", post.position);
        }
    }
}

/// At 27 m/s a trunk beside the middle of the skier throws them over. Nobody
/// slides on past it standing up.
#[test]
fn a_hard_hit_beside_the_middle_of_a_trunk_throws_the_skier_over() {
    for offset in [-0.4, -0.3, -0.2, 0.2, 0.3, 0.4] {
        let slope = Plane::preset(8., SnowPreset::Crust);
        let trunk = Obstacle {
            kind: ObstacleKind::Tree,
            position: DVec3::new(offset, slope.height(offset, 12.) - 1., 12.),
            radius: 0.28,
            height: 20.,
            variant: Obstacle::PART,
        };
        let wood = Wood {
            slope,
            trees: vec![trunk],
        };
        let spawn = Spawn {
            speed: 28.,
            ..start()
        };
        let mut sim = Sim::new(&wood, spawn, Setup::default());
        let mut fallen = 0;
        while fallen < 300 {
            sim.step(&wood, &InputFrame::default());
            fallen += usize::from(sim.fall().is_some());
            assert!(sim.snapshot().time < 2., "missed the trunk at {offset} m");
        }
        let body = sim.fall().unwrap().bodies();
        let upright = (body[2].pose.p - body[0].pose.p).normalize().y;
        assert!(
            upright < 0.6,
            "{offset} m: {upright:.2} upright after 0.3 s"
        );
    }
}

/// The same blow that throws the skier round takes the skis off.
#[test]
fn a_hard_hit_on_a_trunk_takes_both_skis_off() {
    use SnowPreset::{ColdPowder, FirmGroomed};
    for (pitch, snow, speed, radius, offset) in [
        (8., FirmGroomed, 30., 0.28, 0.4),
        (8., FirmGroomed, 34., 0.15, 0.),
        (8., ColdPowder, 34., 0.28, 0.45),
        (16., FirmGroomed, 26., 0.15, 0.35),
        (16., FirmGroomed, 34., 0.28, 0.45),
        (16., ColdPowder, 26., 0.15, 0.25),
        (25., FirmGroomed, 26., 0.15, 0.),
    ] {
        let slope = Plane::preset(pitch, snow);
        let trunk = Obstacle {
            kind: ObstacleKind::Tree,
            position: DVec3::new(offset, slope.height(offset, 12.) - 1., 12.),
            radius,
            height: 20.,
            variant: Obstacle::PART,
        };
        let wood = Wood {
            slope,
            trees: vec![trunk],
        };
        let mut sim = Sim::new(&wood, Spawn { speed, ..start() }, Setup::default());
        let case = format!("{pitch} degrees of {snow:?}, {speed} m/s, {offset} m off");
        let mut fallen = 0;
        while fallen < 300 {
            sim.step(&wood, &InputFrame::default());
            fallen += usize::from(sim.fall().is_some());
            assert!(sim.snapshot().time < 2., "missed the trunk: {case}");
        }
        assert_eq!(sim.fall().unwrap().attached(), [false; 2], "{case}");
    }
}

#[test]
fn a_head_on_rock_hit_catches_the_leading_end_before_the_boot() {
    use firn_sim::test_hill::TestHill;
    let hill = TestHill::default();
    let mut stone = None;
    hill.obstacles(-8., 90., 4., &mut |o| {
        if o.kind == ObstacleKind::Rock {
            stone = Some(*o);
        }
    });
    let rock = stone.unwrap();
    for switch in [false, true] {
        for offset in [0.0, 1.75, -1.75] {
            let spawn = Spawn {
                x: rock.position.x + offset,
                speed: 12.,
                z: rock.position.z - 18.,
                ..start()
            };
            let mut sim = Sim::new(&hill, spawn, Setup::default());
            for tick in 0..2000 {
                let input = if switch && (250..440).contains(&tick) {
                    hold(Buttons::SWITCH)
                } else {
                    InputFrame::default()
                };
                sim.step(&hill, &input);
                if sim.toppled().is_some() {
                    break;
                }
            }
            if offset == 0.0 {
                let hit = sim.toppled().expect("skied through a rock");
                let ski = &hit.feet[0];
                assert_eq!(ski.pose.forward().z < 0.0, switch);
                let space = rock.position.z - ski.pose.p.z - rock.radius;
                assert!((0.40..1.).contains(&space), "boot clearance {space} m");
            } else {
                assert!(sim.toppled().is_none(), "offset {offset}, switch {switch}");
                assert!(sim.skier.pelvis.pose.p.z > rock.position.z + 2.);
            }
        }
    }
}

/// Square put another tester back 3 m above the tree that had just stopped them,
/// facing it (run-02ef2 at 293.4 s).
#[test]
fn restart_after_hitting_a_tree_does_not_face_it_again() {
    let slope = hill();
    let tree = |x: f64, z: f64| Obstacle {
        kind: ObstacleKind::Tree,
        position: DVec3::new(x, slope.height(x, z), z),
        radius: 0.25,
        height: 8.0,
        variant: 0,
    };
    let trees = vec![tree(0.0, 30.0), tree(-4.0, 33.0), tree(3.0, 34.0)];
    let wood = Wood {
        slope: hill(),
        trees,
    };
    let mut sim = Sim::new(&wood, start(), Setup::default());
    let run = |sim: &mut Sim, ticks: usize, buttons| {
        for _ in 0..ticks {
            sim.step(&wood, &hold(buttons));
        }
    };
    run(&mut sim, 5000, Buttons::default());
    assert_eq!(sim.snapshot().mode, SkierMode::Crashed);
    run(&mut sim, 100, Buttons::RESTART);
    assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
    let at = sim.snapshot().com;
    assert!(at.z < 28.0, "back at {at}");
    run(&mut sim, 8000, Buttons::default());
    let at = sim.snapshot().com;
    assert_ne!(
        sim.snapshot().mode,
        SkierMode::Crashed,
        "fell again at {at}"
    );
    assert!(at.z > 45.0, "only got to {at}");
}

#[test]
fn getting_up_by_a_tree_leaves_room_for_the_tails_to_swing_past() {
    use firn_sim::ski::SkiPreset;
    use firn_sim::test_hill::{Lane, TestHill};

    // On ice the tail used to start inside the trunk. At lower speed it
    // could also catch as the skis turned downhill a few tenths later.
    for (lane, z, ski, speed, offset, radius) in [
        (Lane::Ice, 60., SkiPreset::Float, 1.65, 0.315, 0.435),
        (Lane::Ice, 60., SkiPreset::Float, 1.65, -0.095, 0.435),
        (Lane::Groomed, 60., SkiPreset::Float, 2., -0.05, 0.115),
        // Standing directly above this trunk on 25° ice led to a
        // second fall after more than a second of unsteered sideslip.
        (Lane::Ice, 210., SkiPreset::Carver, 5.674, -0.037, 0.449),
    ] {
        let spawn = Spawn {
            x: lane.centre(),
            z,
            speed,
            heading: DVec3::Z,
        };
        let (x, z) = (spawn.x + offset, spawn.z + speed + 1.);
        let tree = Obstacle {
            kind: ObstacleKind::Tree,
            position: DVec3::new(x, TestHill::default().height(x, z), z),
            radius,
            height: 9.5,
            variant: 1,
        };
        ski_away(spawn, ski, tree);
    }
}

#[test]
fn a_sideslip_on_ice_clears_the_whole_boulder() {
    use firn_sim::ski::SkiPreset;
    use firn_sim::test_hill::{Lane, TestHill};

    // With the skis clear of the near face but still uphill, the skier
    // used to slide back into the same rock 1.5 to 1.9 seconds later.
    for speed in [1.5, 3.5] {
        let spawn = Spawn {
            x: Lane::Ice.centre(),
            z: 210.,
            speed,
            heading: DVec3::Z,
        };
        let radius = 2.273;
        let (x, z) = (spawn.x + 0.068, spawn.z + speed + 1. + radius);
        let rock = Obstacle {
            kind: ObstacleKind::Rock,
            position: DVec3::new(x, TestHill::default().height(x, z) + radius * 0.25, z),
            radius,
            height: 0.,
            variant: Obstacle::PART,
        };
        ski_away(spawn, SkiPreset::Powder, rock);
    }
}

fn ski_away(spawn: Spawn, ski: firn_sim::ski::SkiPreset, obstacle: Obstacle) {
    let hill = firn_sim::test_hill::TestHill::with_only(obstacle);
    let setup = Setup {
        ski,
        ..Default::default()
    };
    let mut sim = Sim::new(&hill, spawn, setup);
    let mut hit = None;
    let mut back = None;
    for tick in 0..6500 {
        let down = sim.snapshot().mode == SkierMode::Crashed;
        let push = down && tick - *hit.get_or_insert(tick) == 600;
        let buttons = if push {
            Buttons::POLE_PUSH
        } else {
            Buttons::default()
        };
        sim.step(&hill, &hold(buttons));
        let s = sim.snapshot();
        if s.events.contains(&SimEvent::BackUp) {
            back = Some(tick);
        }
        if let Some(up) = back {
            assert_eq!(
                s.mode,
                SkierMode::Skiing,
                "{spawn:?} {obstacle:?}, {} ms after standing",
                tick - up
            );
            if tick - up == 2000 {
                return;
            }
        }
    }
    panic!("did not fall and recover in time at {spawn:?} {obstacle:?}");
}

#[test]
fn player_restart_uses_the_selected_start_after_a_hold_a_pin_and_a_crash() {
    let hill = Lane {
        slope: hill(),
        asked_from: Default::default(),
    };
    let mut sim = Sim::new(&hill, start(), Setup::default());
    sim.falls.get_up = false;
    let go = hold(Buttons::default());
    let back = hold(Buttons::RESTART.with(Buttons::RUN_START));
    for _ in 0..3000 {
        sim.step(&hill, &go);
    }
    assert!(sim.snapshot().com.z > 25.);
    let mut restarts = 0;
    for _ in 0..750 {
        sim.step(&hill, &back);
        if sim.snapshot().events.contains(&SimEvent::Restart) {
            assert!((sim.snapshot().com.z - start().z).abs() < 1.);
            restarts += 1;
        }
    }
    assert_eq!(restarts, 1);
    sim.step(&hill, &go);
    let exit = Spawn { z: 30., ..start() };
    sim.set_run_start(exit);
    sim.restart(&hill, exit);
    sim.set_pin(Some(Spawn { z: 45., ..exit }));
    for _ in 0..360 {
        sim.step(&hill, &back);
    }
    assert!((sim.snapshot().com.z - 45.).abs() < 1.);
    sim.set_pin(None);
    sim.skier.pelvis.velocity.x += 9.;
    sim.skier.upper.velocity.x += 9.;
    for _ in 0..4000 {
        sim.step(&hill, &go);
    }
    assert_eq!(sim.snapshot().mode, SkierMode::Crashed);
    sim.step(&hill, &back);
    assert!(sim.snapshot().events.contains(&SimEvent::Restart));
    assert!((sim.snapshot().com.z - exit.z).abs() < 1.);
    assert_eq!(hill.asked_from.get(), 0.);
}

#[test]
fn restart_goes_where_the_hill_says_unless_there_is_a_pin() {
    let hill = Lane {
        slope: hill(),
        asked_from: Default::default(),
    };
    let ski = |sim: &mut Sim, ticks: usize, buttons| {
        for _ in 0..ticks {
            sim.step(&hill, &hold(buttons));
        }
        sim.snapshot().com.z
    };
    let mut sim = Sim::new(&hill, start(), Setup::default());
    assert!(ski(&mut sim, 3000, Buttons::default()) > 25.0);
    let hold_down = (sim.falls.hold * 1000.0) as usize + 100;
    let back = ski(&mut sim, hold_down, Buttons::RESTART);
    assert!((back - Lane::TOP).abs() < 2.5, "back at {back}");

    // After a fall it counts where the skier fell, not where they slid to.
    sim.falls.get_up = false;
    let upright = ski(&mut sim, 1500, Buttons::default());
    sim.skier.pelvis.velocity.x += 9.0;
    sim.skier.upper.velocity.x += 9.0;
    let slid = ski(&mut sim, 4000, Buttons::default());
    assert_eq!(sim.snapshot().mode, SkierMode::Crashed);
    ski(&mut sim, hold_down, Buttons::RESTART);
    let from = hill.asked_from.get();
    assert!(from - upright < 5.0, "from {from}, fell after {upright}");
    assert!(slid - from > 3.0, "from {from}, slid to {slid}");

    ski(&mut sim, 1500, Buttons::default());
    let pin = ski(&mut sim, 1, Buttons::SET_PIN);
    ski(&mut sim, 1500, Buttons::default());
    let back = ski(&mut sim, hold_down, Buttons::RESTART);
    assert!((back - pin).abs() < 2.5, "pin at {pin}, back at {back}");
}

#[test]
fn a_fall_becomes_a_ragdoll_and_restart_stands_up_again() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    sim.skier.pelvis.velocity.x += 9.0;
    sim.skier.upper.velocity.x += 9.0;
    let mut crashed = false;
    for _ in 0..4000 {
        sim.step(&hill, &hold(Buttons::default()));
        crashed |= sim.snapshot().mode == SkierMode::Crashed;
        assert!(sim.snapshot().com.is_finite());
    }
    assert!(crashed);
    for _ in 0..400 {
        sim.step(&hill, &hold(Buttons::RESTART));
    }
    assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
}

#[test]
fn marks_follow_both_skis_without_gaps() {
    let hill = hill();
    let mut sim = Sim::new(&hill, start(), Setup::default());
    for _ in 0..1000 {
        sim.step(&hill, &hold(Buttons::default()));
    }
    let marks = sim.marks.drain();
    for ski in 0..2 {
        let mut last: Option<DVec3> = None;
        let mut worst = 0.0f64;
        for m in marks.iter().filter(|m| m.ski == ski) {
            assert!(m.depth[0] > -0.02 && m.depth[0] < 0.05, "{:?}", m.depth);
            if let Some(p) = last {
                worst = worst.max(m.position.distance(p) - f64::from(m.length));
            }
            last = Some(m.position);
        }
        assert!(last.is_some());
        assert!(worst < 0.01, "gap of {worst} m");
    }
}

/// A hill as wide as the mountain that ends 30 m ahead of the start.
struct Edge(Plane);

impl Terrain for Edge {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.0.surface(x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.0.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.0.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: -1600.0,
            min_z: -3170.0,
            max_x: 1600.0,
            max_z: 30.0,
        }
    }
}

#[test]
fn the_edge_of_the_map_throws_the_skier_back_over_it() {
    let hill = Edge(hill());
    let mut sim = Sim::new(&hill, start(), Setup::default());
    let (mut crashes, mut high, mut landed) = (0, 0.0_f64, 0.0);
    for i in 0..40_000 {
        // Asks to get up again and again, also in the air.
        let press = sim.fall().is_some() && i % 500 < 100;
        let ask = if press {
            Buttons::POLE_PUSH
        } else {
            Buttons::default()
        };
        sim.step(&hill, &hold(ask));
        let s = sim.snapshot();
        let crashed = |e: &SimEvent| matches!(e, SimEvent::Crash { .. });
        crashes += s.events.iter().filter(|e| crashed(e)).count();
        high = high.max(s.com.y - hill.height(s.com.x, s.com.z));
        if crashes > 0 && sim.fall().is_none() {
            landed = f64::from(i) / 1000.0;
            break;
        }
    }
    let down = sim.snapshot().com;
    println!(
        "up {high:.0} m, down at {:.0} m after {landed:.1} s",
        down.z
    );
    assert_eq!(crashes, 1, "one bang");
    assert!(landed > 0.0, "gets up again");
    assert!((30.0..150.0).contains(&high), "{high:.0} m up");
    assert!(down.z < -90.0, "only {:.0} m from the edge", 30.0 - down.z);

    // The run goes on from there.
    for _ in 0..1000 {
        sim.step(&hill, &hold(Buttons::RESTART));
    }
    let s = sim.snapshot();
    assert_eq!(s.mode, SkierMode::Skiing);
    assert!((s.com - down).with_y(0.0).length() < 10.0);
}

#[test]
fn brushing_tree_branches_emits_brush_event_without_crashing() {
    struct OneTree(Plane);
    impl Terrain for OneTree {
        fn surface(&self, x: f64, z: f64) -> SurfacePoint {
            self.0.surface(x, z)
        }
        fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
            self.0.profile(x, z, out);
        }
        fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
            self.0.appearance(x, z)
        }
        fn bounds(&self) -> Bounds {
            self.0.bounds()
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, visit: &mut dyn FnMut(&Obstacle)) {
            let y = self.0.height(1.15, 6.0);
            visit(&Obstacle {
                kind: ObstacleKind::Tree,
                position: DVec3::new(1.15, y, 6.0),
                radius: 0.22,
                height: 12.0,
                variant: 1, // wide spruce crown (~2.1 m branch radius at torso height)
            });
        }
    }
    let hill = OneTree(hill());
    let mut sim = Sim::new(&hill, start(), Setup::default());
    let mut brushes = 0;
    for _ in 0..1200 {
        sim.step(&hill, &hold(Buttons::default()));
        for e in &sim.snapshot().events {
            if let SimEvent::BranchBrush { intensity, .. } = *e {
                assert!(intensity > 0.05 && intensity <= 1.0);
                brushes += 1;
            }
        }
        assert_ne!(
            sim.snapshot().mode,
            SkierMode::Crashed,
            "should brush boughs without crashing"
        );
    }
    assert!(
        brushes >= 1,
        "expected at least one BranchBrush event, got {brushes}"
    );
}

#[test]
fn buried_crust_breaks_under_shallow_powder() {
    let mut col = SnowPreset::Crust.column(0.8);
    // Add 6 cm of light cold powder on top of the surface crust.
    let dusting = SnowPreset::ColdPowder.column(0.06);
    col.layers.extend(dusting.layers);
    let profile = ContactProfile::from_column(&col, &firn_sim::snow::SnowTuning::default());
    assert!(
        profile.crust_break > 0.0,
        "buried crust under 6 cm powder should still break"
    );
}

#[test]
fn a_low_rock_catches_the_ski_before_the_boot() {
    let slope = hill();
    let mut sim = Sim::new(&slope, start(), Setup::default());
    for _ in 0..300 {
        sim.step(&slope, &InputFrame::default());
    }
    let ski = &sim.skier.skis[0];
    let s = ski.shape.rise_from_tip;
    let at = sim.skier.feet[0]
        .pose
        .point(DVec3::new(0., ski.deflection(s).0, s));
    let rock = Obstacle {
        kind: ObstacleKind::Rock,
        position: at,
        radius: 0.12,
        height: 0.,
        variant: 0,
    };
    let wood = Wood {
        slope,
        trees: vec![rock],
    };
    sim.step(&wood, &InputFrame::default());
    assert!(
        sim.fall().is_some(),
        "the front of the ski passed through the rock"
    );
}

#[test]
fn a_slow_rock_contact_pushes_back_without_a_fall() {
    let slope = Plane::preset(0., SnowPreset::FirmGroomed);
    let spawn = Spawn {
        speed: 1.,
        ..start()
    };
    let mut sim = Sim::new(&slope, spawn, Setup::default());
    let tip = sim.skier.skis[0].shape.tip();
    let foot = sim.skier.feet[0].pose;
    let rock = Obstacle {
        kind: ObstacleKind::Rock,
        position: foot.point(DVec3::new(0., 0.1, tip + 0.18)),
        radius: 0.2,
        height: 0.,
        variant: 0,
    };
    let wood = Wood {
        slope,
        trees: vec![rock],
    };
    sim.step(&wood, &InputFrame::default());
    assert!(sim.fall().is_none());
    assert!(
        sim.snapshot().velocity.z < 0.,
        "{:?}",
        sim.snapshot().velocity
    );
    assert!(
        sim.snapshot()
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::ObstacleHit { rock: true, .. }))
    );
}
