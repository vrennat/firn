use super::*;

fn at_village() -> GameSession {
    let mut game = GameSession::new_sync(Default::default(), true).unwrap();
    game.drop_in_sync().unwrap();
    game.settings.reduced_motion = false;
    let world = game.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).last().unwrap();
    // Only the readout is staged. The offscreen shell also skis all three laps.
    game.last_snapshot.com = DVec3::new(x, game.ride.hill.height(x, z), z);
    assert!(game.nearby_lift().is_some());
    game
}

#[test]
fn map_can_start_the_selected_run_without_moving_either_pin() {
    let mut game = at_village();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui_size = crate::settings::UiSize::Large;
    let here = game.ride.spawn();
    let next = crate::ride::drop_spawn(game.ride.hill.world().unwrap(), 1).unwrap();
    let pin = |start: firn_sim::sim::Spawn| firn_sim::sim::Spawn {
        z: start.z + 20.,
        speed: 0.,
        ..start
    };
    for (index, spawn) in [(1, next), (0, here)] {
        game.settings.drop_index = index;
        game.settings
            .set_run_pin(game.ride.place(), Some(pin(spawn)));
    }
    game.ride.sim_mut().unwrap().set_pin(Some(pin(here)));
    let pins = game.settings.pins.clone();
    let ground = game.ride.ground();
    let click = |g: &mut GameSession, name| click_label(&ctx, g, size, name);
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::EnterMountainMap);
    game.apply_command(UiCommand::MapMark);
    let mark = game.map.waypoint.unwrap();
    click(&mut game, "North Bowl");
    assert_eq!(game.ride.pin(), Some(pin(here)));
    assert_eq!(game.settings.drop_index, 0);
    // Move off the route start. Travel must use its marked drop, never the cursor.
    game.apply_command(UiCommand::MapCentre);
    click(&mut game, "Drop in");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.drop_index, 1);
    assert_eq!(game.ride.start().1, next);
    assert_eq!(game.ride.spawn(), next);
    assert_eq!(game.ride.pin(), Some(pin(next)));
    assert_eq!(game.map.waypoint, Some(mark));
    assert_eq!(game.ride.ground(), ground);
    assert!(
        game.last_snapshot
            .events
            .contains(&firn_sim::snapshot::SimEvent::Restart)
    );
    game.apply_command(UiCommand::EnterMountainMap);
    click(&mut game, "Bell Run");
    click(&mut game, "Go to start");
    assert_eq!(game.ride.spawn(), here);
    assert_eq!(game.ride.pin(), Some(pin(here)));
    assert_eq!(game.settings.pins, pins);
}

#[test]
fn map_travel_cannot_skip_an_expedition_or_interrupt_an_input_tape() {
    let mut g = at_village();
    let here = g.last_snapshot.com;
    g.company = Some(crate::net::Company {
        line: String::new(),
        at: Some(here),
    });
    g.lobby.riders = vec![(0, here)];
    let blocked = |g: &mut GameSession| {
        g.apply_command(UiCommand::EnterMountainMap);
        let start = g.ride.start();
        g.apply_command(UiCommand::MapRun(1));
        assert!(!g.can_start_map_run());
        assert_eq!(g.next_skier(), None);
        g.apply_command(UiCommand::MapSkier(0));
        g.apply_command(UiCommand::RideNearby(0));
        g.apply_command(UiCommand::MapStart);
        assert_eq!(g.screen, Screen::MountainMap);
        assert_eq!(g.ride.start(), start);
        g.apply_command(UiCommand::Back);
    };
    g.expedition = Some(crate::game::expedition::Expedition::new(1, g.settings.ski));
    blocked(&mut g);
    g.expedition = None;
    g.start_recording().unwrap();
    g.step_frame(
        0.05,
        Default::default(),
        Default::default(),
        Default::default(),
    );
    blocked(&mut g);
    let tape = g.ride.stop_recording().unwrap();
    g.start_playback(tape).unwrap();
    blocked(&mut g);
    assert!(g.ride.is_playing_back());
}

#[test]
fn map_keeps_the_destination_through_a_change_and_both_rides() {
    let mut game = at_village();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui_size = crate::settings::UiSize::Large;
    game.apply_command(UiCommand::EnterMountainMap);
    game.transition_t = 1.;
    let pin = game.ride.spawn();
    game.ride.sim_mut().unwrap().set_pin(Some(pin));
    game.company = Some(crate::net::Company {
        line: "With a friend".into(),
        at: Some(game.last_snapshot.com),
    });
    game.apply_command(UiCommand::MapMark);
    let click = |g: &mut GameSession, label| click_label(&ctx, g, size, label);
    click(&mut game, "North Bowl");
    assert_eq!(game.map.selected, 1);
    let labels = |g: &mut GameSession| painted(&ctx, g, size, vec![]).0;
    let plan = labels(&mut game);
    for name in ["Waypoint", "Restart pin", "Partner", "Change at Bell House"] {
        assert!(plan.iter().any(|(s, _)| s == name), "{name}");
    }
    // Even with every symbol present the connection must not sit on top
    // of a legend entry or the track controls.
    let key: Vec<_> = plan
        .iter()
        .filter(|(_, r)| r.left() > size.x * 0.78 && r.bottom() < size.y * 0.9)
        .collect();
    assert!(key.iter().any(|(t, _)| t == "Board lift"));
    for (i, (label, rect)) in key.iter().enumerate() {
        for (other, area) in &key[i + 1..] {
            assert!(!rect.intersects(*area), "{label} overlaps {other}");
        }
    }
    // At the smallest size the list scrolls. Each run must still get a
    // full-height row and stay under the pointer as it becomes selected.
    let count = game.mapped_place().lines.len();
    for i in 0..count {
        game.apply_command(UiCommand::MapRun(i));
        let rows = labels(&mut game);
        let lines = &game.mapped_place().lines;
        let routes: Vec<_> = lines
            .iter()
            .filter_map(|(name, _)| {
                rows.iter()
                    .find(|(s, r)| s == name && r.left() < size.x / 3.)
            })
            .collect();
        assert!(routes.iter().any(|(name, _)| name == &lines[i].0));
        assert!(
            routes.len() >= 2
                && routes
                    .windows(2)
                    .all(|pair| pair[1].1.center().y - pair[0].1.center().y >= 20.)
        );
    }
    game.apply_command(UiCommand::MapRun(1));
    labels(&mut game);
    click(&mut game, "Overlay");
    assert_eq!(game.overlay, crate::game::trail::LineOverlay::Load);
    click(&mut game, "Board lift");
    assert_eq!(game.map.ascent.unwrap().lift.drop, 0);
    assert_eq!(game.map.preview_run(), 1);
    let ride = labels(&mut game);
    assert!(ride.iter().any(|(s, _)| s == "Then North Bowl"));
    click(&mut game, "Cancel");
    assert_eq!(game.map.selected, 1);
    click(&mut game, "Board lift");
    click(&mut game, "Skip ride");
    assert_eq!(game.map.selected, 1);
    assert!(game.map.ascent.is_none());
    let direct = labels(&mut game);
    assert!(
        direct
            .iter()
            .any(|(s, r)| s == "North Bowl" && r.left() > size.x * 0.7)
    );
    click(&mut game, "Board lift");
    assert_eq!(game.map.ascent.unwrap().lift.drop, 1);
    click(&mut game, "Skip ride");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.drop_index, 1);
}

#[test]
fn station_actions_fade_with_the_run_and_stop_accepting_clicks_on_departure() {
    let mut game = at_village();
    game.settings.button_hints = true;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui_size = crate::settings::UiSize::Large;
    game.step_hints(1. / 60.);
    let first = game.hints.opacity;
    assert!(first > 0. && first < 1.);
    // Repainting the window cannot advance the fade.
    painted(&ctx, &mut game, size, vec![]);
    assert_eq!(game.hints.opacity, first);
    for _ in 0..15 {
        game.step_hints(1. / 60.);
    }
    assert_eq!(game.hints.opacity, 1.);
    let labels = painted(&ctx, &mut game, size, vec![]).0;
    let actions = [
        ("Gondola to ", UiCommand::Gondola),
        ("Map", UiCommand::EnterMountainMap),
        ("Pause", UiCommand::Pause),
    ];
    let targets = actions.map(|(label, cmd)| {
        let (_, rect) = labels
            .iter()
            .find(|(s, _)| s.starts_with(label))
            .expect(label);
        assert!(rect.right() <= size.x && rect.bottom() <= size.y);
        assert_eq!(click_at(&ctx, &mut game, size, rect.center()), cmd);
        rect.center()
    });
    // Both ends of Bell Run have a lift. Pick a point on the piste.
    let world = game.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).nth(450).unwrap();
    game.last_snapshot.com = DVec3::new(x, game.ride.hill.height(x, z), z);
    assert!(game.nearby_lift().is_none());
    game.step_hints(1. / 60.);
    assert!(game.hints.opacity > 0. && game.hints.opacity < 1.);
    for pos in targets {
        assert_eq!(click_at(&ctx, &mut game, size, pos), UiCommand::None);
    }
}

#[test]
fn map_honours_hidden_hints_and_leaves_boarding_available() {
    let mut game = at_village();
    let ctx = egui::Context::default();
    let size = vec2(1280., 720.);
    game.settings.reduced_motion = true;
    game.settings.button_hints = true;
    game.step_hints(1. / 60.);
    let has_prompt = |g: &mut GameSession| {
        painted(&ctx, g, size, vec![])
            .0
            .iter()
            .any(|(t, _)| t.contains("Gondola"))
    };
    has_prompt(&mut game);
    assert!(has_prompt(&mut game));
    game.settings.button_hints = false;
    assert!(!has_prompt(&mut game));
    assert!(game.nearby_lift().is_some());
    game.apply_command(UiCommand::EnterMountainMap);
    click_label(&ctx, &mut game, size, "Board lift");
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn a_cluster_selects_individual_skiers_and_travel_needs_an_explicit_click() {
    let mut g = at_village();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    g.settings.ui_size = crate::settings::UiSize::Large;
    g.apply_command(UiCommand::EnterMountainMap);
    let before = g.ride.start();
    let world = g.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).nth(450).unwrap();
    let at = DVec3::new(x, g.ride.hill.height(x, z) + 1., z);
    g.company = Some(crate::net::Company {
        line: String::new(),
        at: Some(at),
    });
    g.lobby.shared = true;
    g.lobby.seat = Some(1);
    g.lobby.locations = vec![at, at];
    g.lobby.riders = vec![(11, at), (6, at)];
    let click = |g: &mut GameSession, label| click_label(&ctx, g, size, label);
    click(&mut g, "×2");
    assert_eq!(g.map.target, Target::Rider(6));
    click(&mut g, "×2");
    assert_eq!(g.map.target, Target::Rider(11));
    click(&mut g, "Next skier");
    assert_eq!(g.map.target, Target::Rider(6));
    let labels = painted(&ctx, &mut g, size, vec![]).0;
    assert!(labels.iter().any(|(s, _)| s.starts_with("Skier 6 ")));
    let button = |name: &str| labels.iter().find(|(s, _)| s == name).unwrap().1;
    assert!(button("Next skier").right() < button("Ride nearby").left());
    click(&mut g, "Mark");
    let mark = g.map.waypoint.unwrap();
    click(&mut g, "North Bowl");
    assert_eq!(g.map.target, Target::Run);
    assert!(g.can_start_map_run());
    click(&mut g, "Find skier  ·  2");
    assert_eq!(g.ride.start(), before);
    g.apply_command(UiCommand::Ask(Confirm::ClearTracks));
    g.apply_command(UiCommand::RideNearby(6));
    assert_eq!(g.ride.start(), before);
    click(&mut g, "Cancel");
    click(&mut g, "Ride nearby");
    assert_eq!(g.screen, Screen::Skiing);
    assert_eq!(g.map.waypoint, Some(mark));
    assert!(g.last_snapshot.com.distance(at) < 16.);
}

#[test]
fn the_shared_start_counts_visitors_once_and_splits_as_the_map_zooms_in() {
    let mut game = GameSession::new_sync(Default::default(), true).unwrap();
    game.drop_in_sync().unwrap();
    game.apply_command(UiCommand::EnterMountainMap);
    let ctx = egui::Context::default();
    let here = game.last_snapshot.com;
    game.lobby.shared = true;
    game.company = Some(crate::net::Company {
        line: String::new(),
        at: Some(here),
    });
    for size in [vec2(960., 540.), vec2(1600., 900.)] {
        game.map.zoom = 1.;
        // Four rows at the gate, with one newcomer farther up the slope.
        game.lobby.locations = (0..14)
            .map(|i| here - DVec3::new(f64::from(i % 4), 0., f64::from(i / 4)) * 3.5)
            .chain([here - DVec3::Z * 42.])
            .collect();
        let groups = |g: &mut GameSession| {
            painted(&ctx, g, size, vec![])
                .0
                .into_iter()
                .filter_map(|(label, _)| label.starts_with('×').then_some(label))
                .collect::<Vec<_>>()
        };
        assert_eq!(groups(&mut game), ["×15"]);
        game.map.zoom = 24.;
        assert_eq!(groups(&mut game), ["×14"]);
        game.lobby.locations.clear();
        assert!(groups(&mut game).is_empty());
    }
}
