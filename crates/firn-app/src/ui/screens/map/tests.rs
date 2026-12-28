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
    let routes: Vec<_> = game
        .mapped_place()
        .lines
        .iter()
        .map(|(name, _)| {
            plan.iter()
                .find(|(s, r)| s == name && r.left() < size.x / 3.)
                .unwrap()
                .1
        })
        .collect();
    assert_eq!(routes.len(), 13);
    assert!(
        routes
            .windows(2)
            .all(|rows| rows[1].center().y - rows[0].center().y >= 20.)
    );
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
