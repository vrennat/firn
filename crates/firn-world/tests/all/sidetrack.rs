//! Ski Redline from the top. Rewind needs the last two jumps together
//! to reproduce the fall before the bank.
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

#[test]
fn the_last_line_has_two_big_airs_with_room_to_ski_away() {
    let drop = &YARD.drop_points()[4];
    let mut sim = Sim::new(
        &*YARD,
        Spawn {
            x: drop.position.x,
            z: drop.position.z,
            heading: drop.facing.with_y(0.).normalize(),
            speed: 2.5,
        },
        Setup::default(),
    );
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
    let track = &park.tracks()[lane];
    let last = track.features().last().unwrap().end;
    // A tuck from the drop reaches the second approach at 16 m/s.
    let mut entry = track.run_in(track.features().len() - 2);
    entry.speed = 16.;
    let mut sim = Sim::new(&*YARD, entry, Setup::default());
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
