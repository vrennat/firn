//! Ski Redline from the top. Rewind needs the last two jumps together
//! to reproduce the fall before the bank.
use firn_sim::{
    grind::Exit,
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    snapshot::SkierMode,
    terrain::Terrain,
    weather::presets,
};
use firn_world::rails::trial::{EVER, Entry, Steer, Trick, attempt};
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

/// How each of these robots leaves the rail of that name, upright.
fn leaves(name: &str, entries: impl IntoIterator<Item = Entry>) {
    let index = (YARD.rails().iter())
        .position(|r| r.plan.name == name)
        .unwrap();
    for entry in entries {
        let told = attempt(&YARD, index, &entry, |_, _| ());
        let well = told.exit == Some(Exit::End) && told.fell.is_none();
        assert!(well, "{name}: {entry:?} {told:?}");
    }
}

#[test]
fn a_push_just_after_the_touch_turns_round_only_who_goes_on_holding() {
    // From so long after the touch until so long after it, s, all to the left: every push of
    // the player's runs up to 0.4.5 that began on a rail. They only steered.
    for (name, from, to) in [
        ("Platform", 0.031, 0.416),
        ("Platform", 0.059, 0.335),
        ("Low bar", 0.093, 0.309),
    ] {
        let index = (YARD.rails().iter())
            .position(|r| r.plan.name == name)
            .unwrap();
        let [steered, held] = [to, EVER].map(|to| {
            let entry = Entry {
                trick: Trick::Steer(Steer {
                    over: [-from, to],
                    far: 1.0,
                }),
                side: -1.0,
                ..Entry::default()
            };
            attempt(&YARD, index, &entry, |_, _| ())
        });
        let case = format!("{name} from {from} s: {steered:?} {held:?}");
        assert!(steered.fell.is_none() && held.fell.is_none(), "{case}");
        assert!(steered.turned < 100.0 && !steered.backward, "{case}");
        assert!(held.turned > 300.0, "{case}");
    }
}

#[test]
fn light_skis_get_round_a_bend() {
    // Taps at a quarter more than the usual pace. While the skis swing round they cannot
    // push off from the bend, and without the help for that all of these lose the rail.
    for (name, side, switch) in [
        ("Crescent", -1.0, false),
        ("Crescent", 1.0, false),
        ("Outbound", 1.0, false),
        ("Outbound", 1.0, true),
    ] {
        let entry = Entry {
            trick: Trick::Taps(1),
            side,
            switch,
            pace: 1.25,
            ..Entry::default()
        };
        leaves(name, [entry]);
    }
}

#[test]
fn a_foot_beside_a_wide_top_gets_up_on_it() {
    // In switch and at an angle one foot comes down beside the box. A turn needs both on it.
    leaves(
        "Platform",
        [(-1.0, 0.4), (-1.0, 0.6), (1.0, 0.6)].map(|(side, aside)| Entry {
            trick: Trick::Taps(1),
            side,
            aside,
            aim: -6.0,
            switch: true,
            ..Entry::default()
        }),
    );
}
