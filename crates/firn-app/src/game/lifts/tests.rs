use super::*;

// Both lower gates are on the Lodge apron. The nearer one (Spur)
// leaves the skier 58 m from the next rope on a hill with 42 m reach.
const HILL: &str = r#"(
    name: "Three lifts", about: "One slope", size: 640,
    heights: (1000, 1160), seed: 1, trees: (full: 100, none: 200),
    relief: (detail: 0, rock: 0),
    stations: [
        (name: "Saddle", at: (320, 220), departures: [3]),
        (name: "Base", at: (320, 580), departures: [0, 1]),
        (name: "Lodge", at: (320, 400), departures: [2]),
    ],
    drops: [
        (name: "Spur", note: "", at: (282, 400), line: [(320, 580)]),
        (name: "Lower", note: "", at: (320, 400), line: [(320, 580)]),
        (name: "Middle", note: "", at: (320, 220), line: [(320, 400)]),
        (name: "Upper", note: "", at: (320, 40), line: [(320, 580)]),
    ],
    scenery: (lifts: [
        (from: (300, 580), to: (260, 400), towers: 3, height: 15),
        (from: (340, 400), to: (340, 220), towers: 3, height: 15),
        (from: (300, 220), to: (300, 40), towers: 3, height: 15),
    ]),
)"#;

fn hill(edit: impl FnOnce(&mut Mountain)) -> GameSession {
    // Use an existing map's run slots for the synthetic mountain.
    // Falls evenly to the south, a height every 8 m.
    let slope = (0..81 * 81_u32).map(|k| ((80 - k / 81) * 65_535 / 80) as u16);
    let heights: Vec<u8> = slope.flat_map(u16::to_le_bytes).collect();
    let mut mountain = Mountain::parse(firn_world::HOME, HILL, &heights).unwrap();
    edit(&mut mountain);
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.install_world(World::build(&Arc::new(mountain)).unwrap());
    game.finish_enter_skiing();
    game
}

fn at_base(game: &mut GameSession) {
    game.ride.restart(Some(firn_sim::sim::Spawn {
        x: 320.,
        z: 580.,
        heading: DVec3::Z,
        speed: 2.,
    }));
    game.finish_restart();
    game.enter_map();
}

#[test]
fn two_changes_stop_at_each_gate_and_keep_the_final_run_across_laps() {
    let mut game = hill(|_| {});
    let ground = game.ride.ground();
    for reduced in [false, true] {
        game.settings.ui.reduced_motion = reduced;
        at_base(&mut game);
        if !reduced {
            game.select_map_run(3);
        }
        // On the second lap the map reopens on the run just skied.
        assert_eq!(game.map.selected, 3);
        for (drop, change) in [(1, Some("Lodge")), (2, Some("Saddle")), (3, None)] {
            let lift = game.nearby_lift().unwrap();
            assert_eq!(lift.destination(), 3);
            assert_eq!(lift.drop, drop);
            assert_eq!(lift.change_at(&game), change);
            if !reduced && drop == 2 {
                let here = game.ride.start();
                assert!(game.board());
                game.cancel_lift();
                assert_eq!(game.ride.start(), here);
                assert_eq!(game.map.selected, 3);
            }
            assert!(game.board());
            if !reduced {
                assert_eq!(game.map.preview_run(), 3);
                game.finish_lift();
            }
            assert!(game.map.ascent.is_none());
            assert_eq!(game.ride.ground(), ground);
            assert_eq!(game.settings.run.drop_index, drop);
            assert_eq!(
                game.ride.spawn(),
                drop_spawn(game.ride.hill.world().unwrap(), drop).unwrap()
            );
            if change.is_some() {
                assert_eq!(game.screen, Screen::MountainMap);
                assert_eq!(game.map.selected, 3);
            }
        }
        assert_eq!(game.screen, Screen::Skiing);
    }
}

#[test]
fn a_farther_platform_can_save_a_change() {
    let mut game = hill(|m| {
        let mut express = m.scenery.lifts[0];
        express.from = (356., 580.);
        express.to = (432., 220.);
        m.scenery.lifts.push(express);
        let mut exit = m.drops[2].clone();
        exit.name = "Express".into();
        exit.at = (336., 220.);
        m.drops.push(exit);
        m.stations[1].departures.push(4);
    });
    at_base(&mut game);
    game.select_map_run(3);
    let lift = game.nearby_lift().unwrap();
    assert_eq!(lift.drop, 4);
    assert_eq!(lift.change_at(&game), Some("Saddle"));
    game.select_map_run(4);
    let direct = game.nearby_lift().unwrap();
    assert_eq!(direct.drop, 4);
    assert_eq!(direct.change_at(&game), None);
}

#[test]
fn a_loop_cannot_promise_a_change_to_an_unreachable_start() {
    let mut game = hill(|m| {
        // Shorten the last lift. It now serves only a gate back on the
        // Saddle apron, even though Upper is still listed there.
        m.scenery.lifts[2].to = (300., 145.);
        let mut exit = m.drops[2].clone();
        exit.name = "Loop".into();
        exit.at = (320., 210.);
        m.drops.push(exit);
        m.stations[0].departures.push(4);
    });
    at_base(&mut game);
    game.select_map_run(2);
    assert_eq!(game.nearby_lift().unwrap().drop, 1);
    game.select_map_run(3);
    let local = game.nearby_lift().unwrap();
    assert_eq!(local.destination(), 0);
    assert_eq!(local.change_at(&game), None);
    game.last_snapshot.com.y += 40.;
    assert!(game.nearby_lift().is_none());
}
