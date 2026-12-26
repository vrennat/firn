//! Start at the actual drops. An isolated rail test cannot catch a bad
//! dismount that sets up a miss at the next takeoff.
use firn_sim::{
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    snapshot::SkierMode,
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
fn the_bank_slows_lane_three_before_the_boundary() {
    let lane = 3;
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
