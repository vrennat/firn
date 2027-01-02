use super::*;
use firn_sim::{
    input::InputFrame,
    math::Pose,
    pilot::{Pilot, Plan},
    sim::{Setup, Sim, Spawn},
    skier::Grab,
    snapshot::SkiSnap,
    snow::SnowPreset,
    test_hill::Plane,
};
use glam::{DQuat, DVec3};

#[test]
fn linked_carves_in_the_sim_build_a_combo_without_a_jump() {
    let hill = Plane::preset(15.0, SnowPreset::SoftGroomed);
    let plan = Plan::Links {
        stick: 0.55,
        across: 0.8,
    };
    let spawn = Spawn {
        speed: 9.0,
        heading: DVec3::Z,
        ..Spawn::default()
    };
    let mut coast = Sim::new(&hill, spawn, Setup::default());
    let mut sim = coast.clone();
    let mut pilot = Pilot::new(plan, 0);
    let mut score = Score::default();
    let mut straight = Score::default();
    for _ in 0..12_000 {
        coast.step(&hill, &InputFrame::default());
        straight.tick(coast.snapshot());
        assert_eq!(straight.pending + straight.banked, 0);

        let input = pilot.drive(&sim, &hill);
        sim.step(&hill, &input);
        assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
        score.tick(sim.snapshot());
        if score.links == 2 {
            break;
        }
    }
    assert_eq!((score.links, score.multiplier, score.pending), (2, 2, 312));
    score.bank();
    assert_eq!(
        (score.banked, score.technique, score.freestyle),
        (312, 312, 0)
    );
}

fn snow() -> Snapshot {
    Snapshot {
        velocity: 12.0 * DVec3::Z,
        skis: [
            SkiSnap {
                attached: true,
                load: 450.0,
                ..SkiSnap::default()
            },
            SkiSnap::default(),
        ],
        ..Snapshot::default()
    }
}

fn tick(score: &mut Score, snap: &mut Snapshot, event: SimEvent) {
    snap.events.push(event);
    score.tick(snap);
    snap.events.clear();
}

fn carve(score: &mut Score, switch: bool, slip: f64, jitter: bool) {
    let mut snap = snow();
    snap.skis[0].side_force = 90.0;
    snap.skis[0].slip_speed = 0.8;
    for i in 0..500 {
        snap.skis[0].slip_angle = if i % 2 == 0 { slip } else { -slip };
        let yaw = -f64::from(i) * 0.0006;
        let stance = yaw + if switch { std::f64::consts::PI } else { 0.0 };
        snap.velocity = 12.0 * (DQuat::from_rotation_y(yaw) * DVec3::Z);
        snap.skis[0].pose = Pose::new(DVec3::ZERO, DQuat::from_rotation_y(stance));
        snap.skis[0].edge_angle = if switch ^ (jitter && i % 2 == 0) {
            -0.28
        } else {
            0.28
        };
        score.tick(&snap);
    }
}

#[test]
fn less_slip_earns_more_on_the_same_arc_in_either_direction() {
    for (switch, slip, label, points) in [
        (false, 0.02, "Clean carve", 130),
        (false, 0.08, "Carve", 100),
        (false, 0.16, "Skidded carve", 60),
        (true, 0.02, "Clean switch carve", 208),
        (true, 0.16, "Skidded switch carve", 96),
    ] {
        let mut score = Score::default();
        carve(&mut score, switch, slip, false);
        assert_eq!(score.last, Some((label.into(), points)));
        assert_eq!(score.pending, points);
    }
}

#[test]
fn a_switch_carve_needs_a_gripping_arc_and_cannot_pay_twice_on_the_same_edge() {
    let mut skid = Score::default();
    carve(&mut skid, true, 0.4, false);
    let mut jitter = Score::default();
    carve(&mut jitter, true, 0.08, true);
    assert_eq!(skid.pending + jitter.pending, 0);

    let mut score = Score::default();
    carve(&mut score, true, 0.08, false);
    carve(&mut score, true, 0.08, false);
    assert_eq!((score.pending, score.links), (160, 1));
    assert_eq!(
        score.last.as_ref().map(|(name, _)| name.as_str()),
        Some("Switch carve")
    );
}

#[test]
fn air_rail_and_landing_hold_the_combo_then_crashes_lose_only_pending() {
    let mut score = Score::default();
    carve(&mut score, false, 0.08, false);
    let mut snow = snow();
    for _ in 0..score.clock - 1 {
        score.tick(&snow);
    }
    let remaining = score.remaining;
    assert!(remaining > 0.0 && remaining < 0.01);

    let mut air = Snapshot {
        mode: SkierMode::Airborne,
        ..Snapshot::default()
    };
    air.trick.grab = Some(Grab::Mute);
    for _ in 0..1_500 {
        score.tick(&air);
    }
    assert_eq!((score.pending, score.remaining), (100, remaining));
    tick(&mut score, &mut snow, SimEvent::Landing { speed: 2.0 });
    for _ in 0..250 {
        score.tick(&snow);
    }
    assert_eq!((score.banked, score.remaining), (0, remaining));
    let trick = Trick {
        spins: 2,
        grab: Some(Grab::Mute),
        ..Trick::default()
    };
    let result = SimEvent::Trick {
        trick,
        landed: Landed::Clean,
    };
    for _ in 0..10 {
        tick(&mut score, &mut snow, result);
    }
    assert_eq!((score.pending, score.links), (1_030, 2));

    let matter = Matter::Steel;
    snow.grind.on = true;
    snow.grind.speed = 10.3;
    let remaining = score.remaining;
    tick(
        &mut score,
        &mut snow,
        SimEvent::RailOn { matter, speed: 1.0 },
    );
    for _ in 1..400 {
        score.tick(&snow);
    }
    assert_eq!((score.pending, score.remaining), (1_030, remaining));
    snow.grind.on = false;
    for _ in 0..10 {
        tick(
            &mut score,
            &mut snow,
            SimEvent::RailOff {
                matter,
                exit: Exit::Pop,
            },
        );
    }
    // 241 rail base + 25 for variety, at 3×.
    assert_eq!((score.pending, score.links), (1_828, 3));
    for _ in 0..COMBO_TICKS + AIR_RIDEOUT {
        score.tick(&snow);
    }
    assert_eq!((score.banked, score.best, score.pending), (1_828, 1_828, 0));
    assert_eq!((score.technique, score.freestyle), (100, 1_728));
    assert_eq!(score.multiplier, 1);
    score.bank();
    assert_eq!(score.banked, 1_828);

    score.tick(&air);
    tick(
        &mut score,
        &mut snow,
        SimEvent::Trick {
            trick,
            landed: Landed::Sketchy,
        },
    );
    assert_eq!(score.pending, 135);
    snow.events
        .extend([result, SimEvent::Crash { energy: 100.0 }]);
    score.tick(&snow);
    snow.events.clear();
    assert_eq!((score.banked, score.best, score.pending), (1_828, 1_828, 0));
    assert_eq!(
        score.last.as_ref().map(|(name, _)| name.as_str()),
        Some("Combo lost")
    );
    for _ in 0..NOTICE_TICKS {
        score.tick(&snow);
    }
    assert!(score.last.is_none());
    tick(&mut score, &mut snow, SimEvent::Restart);
    assert_eq!(
        (score.banked, score.best, score.technique, score.freestyle),
        (0, 0, 0, 0)
    );
}

#[test]
fn repetition_stales_and_a_long_combo_has_a_ceiling() {
    let mut score = Score::default();
    for gain in [100, 150, 180, 200, 250] {
        score.award(Move::Carve, 100);
        assert_eq!(score.last.as_ref().map(|(_, points)| *points), Some(gain));
    }
    for _ in 0..250 {
        score.award(Move::Carve, 100);
    }
    assert_eq!(
        (score.pending, score.multiplier),
        (MAX_COMBO, MAX_MULTIPLIER)
    );
    score.bank();
    assert_eq!(
        (score.banked, score.technique, score.best),
        (MAX_COMBO, MAX_COMBO, MAX_COMBO)
    );
}

fn hold(score: &mut Score, snap: &Snapshot, ticks: u16) {
    for _ in 0..ticks {
        score.tick(snap);
    }
}

fn air() -> Snapshot {
    Snapshot {
        mode: SkierMode::Airborne,
        ..Snapshot::default()
    }
}

fn straight_air(ticks: u16) -> Score {
    let mut score = Score::default();
    hold(&mut score, &snow(), 500);
    tick(&mut score, &mut air(), SimEvent::Takeoff);
    hold(&mut score, &air(), ticks - 1);
    assert_eq!((score.pending, score.banked), (0, 0));
    score
}

#[test]
fn hangtime_counts_one_stable_landing_and_rewards_longer_cleaner_air() {
    let points = |ticks: u16, speed, slip| {
        let mut score = straight_air(ticks - 1);
        let mut trim = air();
        trim.trick.on = true;
        trim.trick.turned = [-0.017, 0.21];
        score.tick(&trim);
        let mut ground = snow();
        ground.skis[0].slip_angle = slip;
        tick(&mut score, &mut ground, SimEvent::Landing { speed });
        hold(&mut score, &ground, 100);
        assert_eq!(score.pending, 0);
        hold(&mut score, &ground, AIR_RIDEOUT);
        assert_eq!(score.links, 1);
        assert_eq!(score.last, Some(("Hangtime".into(), score.pending)));
        score.bank();
        assert_eq!(score.freestyle, score.banked);
        score.banked
    };
    let clean = points(1_925, 4.23, 0.08);
    assert!(clean > points(900, 4.23, 0.08));
    assert!(clean > points(1_925, 7.0, 0.08));
    assert!(clean > points(1_925, 4.23, 0.45));
    assert!(points(15_000, 2.0, 0.0) < 190);
}

#[test]
fn hangtime_ignores_rollers_clock_jumps_and_failed_rideouts() {
    let mut score = straight_air(396);
    let mut ground = snow();
    ground.time = 90.0;
    let landing = SimEvent::Landing { speed: 2.0 };
    for _ in 0..5 {
        tick(&mut score, &mut ground, landing);
        hold(&mut score, &ground, 400);
        hold(&mut score, &air(), 396);
    }
    assert_eq!(score.pending + score.banked, 0);
    for event in [
        SimEvent::Crash { energy: 80.0 },
        SimEvent::Trick {
            trick: Trick::default(),
            landed: Landed::Bail,
        },
        SimEvent::Restart,
    ] {
        let mut score = straight_air(1_925);
        tick(&mut score, &mut ground, landing);
        hold(&mut score, &ground, 120);
        tick(&mut score, &mut ground, event);
        hold(&mut score, &ground, AIR_RIDEOUT);
        assert_eq!(score.pending + score.banked, 0);
    }
}

#[test]
fn hangtime_needs_a_snow_rideout_but_later_rollers_do_not_erase_it() {
    let landing = SimEvent::Landing { speed: 4.23 };
    for (supported, expected) in [(120, 0), (500, 115)] {
        let mut score = straight_air(1_925);
        tick(&mut score, &mut snow(), landing);
        hold(&mut score, &snow(), supported);
        hold(&mut score, &air(), 393);
        tick(&mut score, &mut snow(), landing);
        hold(&mut score, &snow(), AIR_RIDEOUT);
        assert_eq!(score.pending, expected);
    }
}

#[test]
fn hangtime_excludes_rail_catches_dismounts_and_delayed_tricks() {
    let mut score = straight_air(1_200);
    let mut rail = snow();
    let matter = Matter::Steel;
    rail.grind.on = true;
    rail.events.push(SimEvent::RailOn { matter, speed: 2.0 });
    let landing = SimEvent::Landing { speed: 2.0 };
    tick(&mut score, &mut rail, landing);
    hold(&mut score, &rail, 400);
    tick(
        &mut score,
        &mut air(),
        SimEvent::RailOff {
            matter,
            exit: Exit::Pop,
        },
    );
    hold(&mut score, &air(), 1_200);
    tick(&mut score, &mut snow(), landing);
    hold(&mut score, &snow(), AIR_RIDEOUT);
    assert_eq!(score.pending + score.banked, 0);

    let mut score = straight_air(1_200);
    let mut spin = air();
    spin.trick.on = true;
    score.tick(&spin);
    hold(&mut score, &air(), 900);
    tick(&mut score, &mut snow(), landing);
    hold(&mut score, &snow(), 800);
    let trick = Trick {
        spins: 1,
        ..Trick::default()
    };
    tick(
        &mut score,
        &mut snow(),
        SimEvent::Trick {
            trick,
            landed: Landed::Clean,
        },
    );
    hold(&mut score, &snow(), AIR_RIDEOUT);
    assert_eq!((score.links, score.pending), (1, 190));
}
