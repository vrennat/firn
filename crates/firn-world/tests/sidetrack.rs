//! Start at the actual drops. An isolated rail test cannot catch a bad
//! dismount that sets up a miss at the next takeoff.
use firn_sim::{
    grind::{Exit, Mode},
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn, TICK},
    snapshot::{SimEvent, SkierMode},
    weather::presets,
};
use firn_world::{World, mountain};
use std::sync::LazyLock;

static YARD: LazyLock<World> = LazyLock::new(|| {
    let mut world = World::build(mountain("sidetrack").unwrap()).unwrap();
    world.apply_conditions(&presets()[0], &Default::default());
    world
});

fn start(index: usize) -> Sim {
    let drop = &YARD.drop_points()[index];
    Sim::new(
        &*YARD,
        Spawn {
            x: drop.position.x,
            z: drop.position.z,
            heading: drop.facing.with_y(0.).normalize(),
            speed: 2.5,
        },
        Setup::default(),
    )
}

#[test]
fn boxes_and_steel_link_from_the_start_at_both_paces() {
    for (lane, count, finish, minimum) in [(0, 5, 250., 64.), (1, 6, 345., 92.)] {
        for go in [0., 1.] {
            let input = InputFrame::from_axes(0., 0., go, 0., Buttons::default());
            let mut sim = start(lane);
            let mut rails = Vec::new();
            let mut distance = 0.;
            for _ in 0..45000 {
                sim.step(&*YARD, &input);
                let s = sim.snapshot();
                assert!(sim.fall().is_none(), "lane {lane}, Go {go}, {:?}", s.com);
                let g = &sim.skier.grind;
                if g.mode == Mode::On && s.grind.on {
                    if rails.last() != Some(&g.rail) {
                        rails.push(g.rail);
                    }
                    distance += s.grind.speed * TICK;
                }
                if s.com.z >= finish {
                    break;
                }
            }
            assert!(sim.snapshot().com.z >= finish);
            assert_eq!(rails.len(), count, "lane {lane}, Go {go}: {rails:?}");
            assert!(distance > minimum, "{distance} m");
        }
    }
}

#[test]
fn popping_to_either_side_clears_the_widest_box_and_lands_once() {
    for side in [-1., 1.] {
        let mut sim = start(0);
        let initial = sim.snapshot().com.x;
        let mut left = None;
        let mut landings = 0;
        let mut on = 0;
        for tick in 1..=10000 {
            on += u32::from(sim.skier.grind.mode == Mode::On);
            let (steer, body) = match on {
                1..300 => (0., -1.),
                300..400 => (side, 1.),
                _ => (0., 0.),
            };
            let input = InputFrame::from_axes(steer, 0., 0., 0., Buttons::default());
            sim.step(&*YARD, &input.with_body(body, 0.));
            let s = sim.snapshot();
            for &event in &s.events {
                match event {
                    SimEvent::RailOff { exit, .. } => {
                        assert_eq!(exit, Exit::Pop);
                        assert!(left.replace(tick).is_none());
                    }
                    SimEvent::Landing { .. } if left.is_some() => landings += 1,
                    _ => {}
                }
            }
            assert!(sim.fall().is_none(), "{side} at {tick}");
            if left.is_some_and(|when| tick > when + 1200) {
                assert_eq!(landings, 1);
                let shift = -side * (s.com.x - initial);
                assert!((0.9..4.5).contains(&shift), "{shift} m");
                break;
            }
        }
        assert!(left.is_some_and(|when| when < 8800));
    }
}

#[test]
fn the_last_line_has_two_big_airs_with_room_to_ski_away() {
    let mut sim = start(4);
    let tuck = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
    let mut flights = Vec::new();
    let mut in_air = 0;
    let mut fast = 0f64;
    for _ in 0..30000 {
        sim.step(&*YARD, &tuck);
        let s = sim.snapshot();
        fast = fast.max(s.velocity.length());
        assert!(sim.fall().is_none());
        if s.mode == SkierMode::Airborne {
            in_air += 1;
        } else {
            if in_air > 1000 {
                flights.push(in_air);
            }
            in_air = 0;
        }
        if s.com.z >= 540. {
            break;
        }
    }
    assert!(sim.snapshot().com.z >= 540.);
    assert!(fast > 38.);
    assert_eq!(flights.len(), 2);
    assert!(flights[1] > 3000, "{flights:?}");
}

#[test]
fn the_bank_slows_every_lane_before_the_boundary() {
    for lane in 0..5 {
        let park = YARD.park().unwrap();
        let last = park.tracks()[lane].features().last().unwrap().end;
        let mut sim = start(lane);
        let tuck = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
        assert!(!park.on_runout(sim.snapshot().com.x, last));
        for _ in 0..50000 {
            sim.step(&*YARD, &tuck);
            let s = sim.snapshot();
            assert!(sim.fall().is_none(), "lane {lane} at {:?}", s.com);
            if s.com.z > last && s.velocity.length() < 7.5 {
                break;
            }
        }
        let s = sim.snapshot();
        assert!(park.on_runout(s.com.x, s.com.z), "lane {lane}");
        assert!(s.velocity.length() < 7.5 && s.com.z < YARD.mountain().size as f64 - 60.);
    }
}

#[test]
fn a_switch_entry_stays_switch_across_a_box_and_after_a_rail() {
    for lane in [0, 1] {
        let mut sim = start(lane);
        let mut ground = false;
        let mut on = 0;
        let mut across = false;
        for ms in 0..12000 {
            let button = if (500..600).contains(&ms) {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            sim.step(&*YARD, &InputFrame::from_axes(0., 0., 1., 0., button));
            let s = sim.snapshot();
            assert!(sim.fall().is_none());
            if ms >= 1700 {
                assert!(sim.skier.tricks.in_switch(), "lane {lane}, {ms} ms");
            }
            let alignment = s.boots[0].forward().dot(s.velocity.normalize());
            if s.grind.on {
                on += 1;
                across |= alignment.abs() < 0.4;
                if lane == 0 {
                    assert!(alignment < -0.9);
                }
            }
            if s.com.z >= 80. {
                assert!(alignment < -0.95);
                ground = s.mode == SkierMode::Skiing;
                break;
            }
        }
        assert!(ground && on > 500);
        assert_eq!(across, lane == 1);
    }
}
