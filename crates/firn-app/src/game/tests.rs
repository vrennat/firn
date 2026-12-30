use super::*;
use crate::settings::MemoryStorage;

/// Chosen like a mountain, but there at once.
fn on_the_test_hill() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    GameSession::new_sync(settings, false).unwrap()
}

fn advance_hints(game: &mut GameSession, frames: usize) -> Option<hints::Cue> {
    for _ in 0..frames {
        game.step_hints(1. / 60.);
    }
    game.hints.cue
}

#[test]
fn on_snow_cues_respond_to_sustained_actions_without_replaying_the_intro() {
    use hints::Cue::*;
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    game.last_snapshot.velocity = DVec3::Z * 12.;
    assert_eq!(advance_hints(&mut game, 18), Some(Start));
    game.last_snapshot.control.draw = 0.7;
    assert_eq!(advance_hints(&mut game, 3), Some(Start));
    assert_eq!(advance_hints(&mut game, 17), Some(Pop));
    assert_eq!(game.hints.opacity, 1.);
    game.last_snapshot.control.draw = 0.;
    assert_eq!(advance_hints(&mut game, 24), None);
    game.last_snapshot.velocity = DVec3::ZERO;
    assert_eq!(advance_hints(&mut game, 12), None);
    assert_eq!(advance_hints(&mut game, 24), Some(Push));
    game.last_snapshot.velocity = DVec3::Z * 2.;
    assert_eq!(advance_hints(&mut game, 24), Some(Push));
    game.last_snapshot.velocity = DVec3::Z * 12.;
    assert_eq!(advance_hints(&mut game, 24), None);
    game.slide = Some(Default::default());
    assert_eq!(advance_hints(&mut game, 16), Some(Rail));
    game.settings.button_hints = false;
    assert_eq!(advance_hints(&mut game, 12), None);
    game.settings.button_hints = true;
    game.apply_command(UiCommand::RestartRun);
    assert!(game.slide.is_none());
    assert_eq!(game.hints.feature, 0.);
    assert_eq!(advance_hints(&mut game, 12), None);
}

fn ski(game: &mut GameSession, frames: usize) {
    for _ in 0..frames {
        game.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
    }
}

#[test]
fn only_the_stance_at_touchdown_can_trigger_face_forward() {
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    ski(&mut game, 317);
    let landing = |game: &mut GameSession| {
        let trick = Trick {
            spins: 1,
            ..Default::default()
        };
        let landed = Landed::Clean;
        game.trick_note = Some((trick, landed, 1.8));
        game.last_snapshot
            .events
            .push(SimEvent::Trick { trick, landed });
        game.step_hints(1. / 60.);
    };
    // A 180 out of switch ends facing forward. Pivoting back while the
    // score is still visible must not offer the exit control.
    landing(&mut game);
    assert!(game.hints.cue.is_none());
    game.step_frame(
        1. / 60.,
        InputFrame {
            buttons: Buttons::SWITCH,
            ..Default::default()
        },
        DVec2::ZERO,
        Default::default(),
    );
    ski(&mut game, 90);
    assert!(game.trick_note.is_some());
    assert_eq!(game.hints.switch, 1.);
    assert!(game.hints.cue.is_none(), "{:?}", game.hints);
    // The same result judged while riding backwards does offer it.
    landing(&mut game);
    ski(&mut game, 18);
    assert_eq!(game.hints.cue, Some(hints::Cue::Forward));
    assert_eq!(game.hints.opacity, 1.);
}

#[test]
fn a_grab_or_release_retires_the_air_controls_until_the_next_jump() {
    use hints::Cue::*;
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    game.ride.sim_mut().unwrap().skier.control.flight.left = 2.;
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    assert_eq!(advance_hints(&mut game, 10), None);
    assert_eq!(advance_hints(&mut game, 16), Some(Air));
    game.last_snapshot.trick.turned[0] = 1.5;
    assert_eq!(advance_hints(&mut game, 16), Some(Air));
    game.last_snapshot.trick.grab = Some(firn_sim::skier::Grab::Mute);
    assert_eq!(advance_hints(&mut game, 10), None);
    game.last_snapshot.trick.tuck = 0.9;
    game.last_snapshot.trick.due = true;
    assert_eq!(advance_hints(&mut game, 6), None);
    assert_eq!(game.hints.release, 1.);
    game.last_snapshot.trick.grab = None;
    game.last_snapshot.trick.due = false;
    assert_eq!(advance_hints(&mut game, 12), None);
    assert_eq!(game.hints.release, 0.);
    game.last_snapshot.trick = Default::default();
    game.last_snapshot.mode = SkierMode::Skiing;
    assert_eq!(advance_hints(&mut game, 2), None);
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    assert_eq!(advance_hints(&mut game, 24), Some(Air));
    assert_eq!(advance_hints(&mut game, 42), None);
}

#[test]
fn rotation_stays_visible_until_the_skis_settle_without_claiming_a_landing() {
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    game.last_snapshot.velocity = DVec3::Z * 17.;
    assert_eq!(advance_hints(&mut game, 18), None);
    for scored in [false, true] {
        game.last_snapshot.mode = SkierMode::Airborne;
        game.last_snapshot.trick.on = true;
        game.last_snapshot.trick.turned = [2.9, 0.];
        advance_hints(&mut game, 45);
        game.last_snapshot.mode = SkierMode::Skiing;
        game.last_snapshot.trick = Default::default();
        advance_hints(&mut game, 14);
        assert_eq!(game.hints.flight.turned, [2.9, 0.]);
        assert_eq!(game.hints.feature, 1.);
        assert!(game.trick_note.is_none());
        if scored {
            game.trick_note = Some((
                Trick {
                    spins: 1,
                    ..Default::default()
                },
                Landed::Clean,
                1.8,
            ));
            advance_hints(&mut game, 1);
            assert_eq!(game.hints.feature, 1.);
        } else {
            advance_hints(&mut game, 8);
            assert!(game.hints.feature > 0. && game.hints.feature < 1.);
            advance_hints(&mut game, 12);
            assert_eq!(game.hints.feature, 0.);
        }
        assert!(!game.hints.flight.on);
    }
}

#[test]
fn a_small_hop_cannot_announce_the_previous_landing_again() {
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    ski(&mut game, 30);
    game.trick_note = Some((
        Trick {
            spins: 4,
            ..Default::default()
        },
        Landed::Sketchy,
        1.8,
    ));
    ski(&mut game, 1);
    assert!(game.trick_note.is_some());
    let skier = &mut game.ride.sim_mut().unwrap().skier;
    let [left, right] = &mut skier.feet;
    for body in [&mut skier.upper, &mut skier.pelvis, left, right] {
        body.velocity.y += 2.4;
    }
    let mut airborne = false;
    for _ in 0..64 {
        ski(&mut game, 1);
        airborne |= game.last_snapshot.mode == SkierMode::Airborne;
    }
    assert!(airborne);
    assert_eq!(game.last_snapshot.mode, SkierMode::Skiing);
    assert!(game.trick_note.is_none(), "old grade returned on touchdown");
}

#[test]
fn parks_and_pistes_share_the_map_and_big_air_launches_directly() {
    let mut game = GameSession::new_sync(Default::default(), true).unwrap();
    game.apply_command(UiCommand::EnterMountainMap);
    assert!(game.choosing_run());
    for name in ["Freight Yard", "Spillway", "Juniper Park", "Big Air"] {
        let index = game.drop_infos.iter().position(|d| d.name == name).unwrap();
        game.apply_command(UiCommand::MapRun(index));
        assert_eq!(game.map.selected, index);
        assert!(game.can_start_map_run());
    }
    game.apply_command(UiCommand::Back);
    assert_eq!(game.screen, Screen::Title);
    assert_eq!(game.settings.drop_index, 0);
    game.apply_command(UiCommand::BigAir);
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.drop_infos[game.settings.drop_index].name, "Big Air");
}

#[test]
fn going_to_another_mountain_loads_it_and_lets_go_of_the_last() {
    let mut settings = UserSettings::default();
    settings.choose_place("firn");
    let mut game = GameSession::new_sync(settings, false).unwrap();
    let dummy = loader::tests::dummy("Dummy", "not in the game");
    game.install_world(World::build(&dummy).unwrap());
    assert_eq!(game.ride.place(), "dummy");
    assert_eq!(game.drop_infos.len(), 1);

    // Each place has a pin of its own.
    let mut pin = game.ride.sim().unwrap().here();
    pin.speed = 0.0;
    let elsewhere = firn_sim::sim::Spawn { x: 200.0, ..pin };
    game.settings.pins.insert("firn".into(), elsewhere);
    game.restore_pin();
    assert_eq!(game.ride.pin(), None);
    game.settings.pins.insert("dummy".into(), pin);
    game.restore_pin();
    assert_eq!(game.ride.pin(), Some(pin));

    // The settings say Mount Firn. The dummy must not stand in for it, not even
    // when it only waits behind the Test Hill.
    for behind in [false, true] {
        if behind {
            game.install_world(World::build(&dummy).unwrap());
            game.apply_command(UiCommand::DropTestHill);
            assert!(game.cached_world.is_some());
            game.settings.choose_place("firn");
        }
        game.begin_drop_in();
        let next = PostLoadTarget::DropIn;
        assert_eq!(game.screen, Screen::Loading { next });
        assert!(game.ride.hill.world().is_none() && game.cached_world.is_none());
        assert_eq!(game.drop_infos[1].name, "Needle Gate");
        game.screen = Screen::Title;
    }
}

#[test]
fn state_transitions_cover_full_flow_and_pause_is_exact() {
    let mut session = on_the_test_hill();
    assert_eq!(session.screen, Screen::Title);
    assert!(!session.wants_active_haptics());

    // Title -> Overview -> Drop In -> Skiing
    session.apply_command(UiCommand::GoOverview);
    assert_eq!(session.screen, Screen::Overview);
    assert!(!session.wants_active_haptics());

    session.begin_drop_in();
    assert_eq!(session.screen, Screen::Skiing);
    assert!(session.wants_active_haptics());

    // Ski for 0.5 s
    let carve = InputFrame::from_axes(0.3, 0.1, 0.2, 0.0, Buttons::default());
    for _ in 0..30 {
        session.step_frame(1.0 / 60.0, carve, DVec2::ZERO, MenuActions::default());
    }
    assert!(!session.holds_detail() && !session.holds_skiers());
    session.note_open = true;
    assert!(session.holds_detail() && session.holds_skiers());
    session.note_open = false;
    let before_pause = session.ride.snapshot().clone();

    // Pause for 5 seconds of frames: simulation must NOT advance by even 1 tick!
    session.step_frame(
        1.0 / 60.0,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            pause: true,
            ..Default::default()
        },
    );
    assert_eq!(session.screen, Screen::Pause);
    assert!(!session.wants_active_haptics());
    assert!(session.wants_paused_audio());

    let picture = session.view();
    for _ in 0..300 {
        assert!(session.holds_detail() && session.holds_skiers());
        session.step_frame(1.0 / 60.0, carve, DVec2::ZERO, MenuActions::default());
        assert_eq!(session.view().eye, picture.eye);
        assert_eq!(session.view().direction, picture.direction);
        assert_eq!(session.ride.snapshot(), &before_pause);
    }
    assert_eq!(session.ride.snapshot().tick, before_pause.tick);
    assert_eq!(session.ride.snapshot().pelvis, before_pause.pelvis);

    // Pause -> Settings -> Back -> Pause -> Resume
    session.apply_command(UiCommand::OpenSettings);
    assert_eq!(
        session.screen,
        Screen::Settings {
            return_to: ReturnTo::Pause
        }
    );
    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Pause);
    session.apply_command(UiCommand::Resume);
    assert_eq!(session.screen, Screen::Skiing);

    assert!(!session.holds_detail() && !session.holds_skiers());

    // Pin via InputFrame, ski on, return via hold RESTART
    session.step_frame(
        1.0 / 60.0,
        InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::SET_PIN),
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(session.ride.pin().is_some());

    // Mountain map & Replay transitions
    let live_eye = session.last_view.eye;
    session.apply_command(UiCommand::EnterMountainMap);
    assert_eq!(session.screen, Screen::MountainMap);
    assert!(!session.wants_active_haptics());
    let before_overlay = session.overlay;
    session.apply_command(UiCommand::CycleOverlay);
    assert_ne!(session.overlay, before_overlay);

    session.apply_command(UiCommand::EnterReplay);
    assert_eq!(session.screen, Screen::Replay);
    assert!(session.replay_player.is_some());
    session.step_frame(
        1.0 / 60.0,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(session.last_replay_frame.is_some());

    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Skiing);

    assert_eq!(session.last_view.eye, live_eye);
    assert!(session.replay_player.is_none());

    // Settings persistence check
    let store = MemoryStorage::default();
    session.settings.fov = 65.0;
    session.settings_dirty = true;
    session.flush_settings(&store);
    assert_eq!(UserSettings::load(&store).fov, 65.0);
}

#[test]
fn map_opened_mid_carve_waits_for_the_stick_and_trigger_to_be_released() {
    let mut g = on_the_test_hill();
    g.begin_drop_in();
    let held = InputFrame::from_axes(0.88, 0., 1., 0., Default::default());
    g.step_frame(
        0.016,
        held,
        DVec2::X,
        MenuActions {
            mountain_map: true,
            ..Default::default()
        },
    );
    let start = g.map.cursor;
    for _ in 0..16 {
        g.step_frame(0.016, held, DVec2::X, Default::default());
    }
    assert_eq!(g.map.cursor, start);
    assert_eq!(g.map.zoom, 1.);
    assert_eq!(g.map.turn, 0.);
    press(&mut g, |_| {});
    g.step_frame(0.016, held, DVec2::X, Default::default());
    assert!(g.map.cursor.x > start.x);
    assert!(g.map.zoom > 1.);
    assert!(g.map.turn > 0.);
    g.map.turn = core::f64::consts::FRAC_PI_2;
    let start = g.map.cursor;
    g.step_frame(0.016, held, DVec2::ZERO, Default::default());
    assert!((g.map.cursor.x - start.x).abs() < 0.001);
    assert!(g.map.cursor.y > start.y);
    g.apply_command(UiCommand::MapCentre);
    assert_eq!(g.map.turn, 0.);
}

#[test]
fn mountain_map_is_a_pause_and_waypoints_never_move_the_restart_pin() {
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    let dt = 1. / 60.;
    let input = InputFrame::from_axes(0., 0., 0., 0., Buttons::SET_PIN);
    game.step_frame(dt, input, DVec2::ZERO, Default::default());
    let pin = game.ride.pin().unwrap();
    let drop = game.settings.drop_index;
    let saved = game.ride.snapshot().clone();
    let eye = game.last_view.eye;
    let track = game.trail.points().len();
    press(&mut game, |a| a.mountain_map = true);
    assert_eq!(game.screen, Screen::MountainMap);
    assert!(!game.wants_active_haptics() && game.wants_paused_audio());
    let cursor = game.map.cursor;
    let p = game.map.terrain(cursor);
    assert!((p.x - game.last_snapshot.com.x).abs() < 1e-6);
    game.apply_command(UiCommand::MapRun(2));
    assert_eq!(game.map.selected, 2);
    press(&mut game, |a| a.map_run = 1);
    assert_eq!(game.map.selected, 3);
    game.apply_command(UiCommand::MapCentre);
    assert_eq!(game.map.cursor, cursor);
    assert!(game.map.zoom > 1.);
    let move_cursor = InputFrame::from_axes(0.7, -0.8, 0.6, 0., Default::default());
    for _ in 0..300 {
        game.step_frame(dt, move_cursor, DVec2::ZERO, Default::default());
    }
    let mark = game.map.cursor;
    assert_ne!(mark, cursor);
    assert!(mark.cmple(game.map.size).all());
    assert!(game.map.zoom <= 24.);
    press(&mut game, |a| a.confirm = true);
    assert_eq!(game.map.waypoint, Some(mark));
    press(&mut game, |a| a.mountain_map = true);
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.last_view.eye, eye);
    assert_eq!(game.ride.snapshot().tick, saved.tick);
    assert_eq!(game.ride.snapshot().pelvis, saved.pelvis);
    assert_eq!(game.ride.pin(), Some(pin));
    assert_eq!(game.settings.drop_index, drop);
    assert_eq!(game.trail.points().len(), track);
    press(&mut game, |a| a.mountain_map = true);
    assert!(game.map.on_mark());
    press(&mut game, |a| a.confirm = true);
    assert_eq!(game.map.waypoint, None);
    press(&mut game, |a| a.back = true);
    assert_eq!(game.screen, Screen::Skiing);
    game.step_frame(dt, Default::default(), DVec2::ZERO, Default::default());
    // Two frames of unpaused play at 60 Hz, including the partial tick.
    assert_eq!(game.ride.snapshot().tick, 33);
}

#[test]
fn map_mark_is_local_to_a_run_and_clear_tracks_requires_confirmation() {
    let mut game = paused_run();
    press(&mut game, |a| a.mountain_map = true);
    assert_eq!(game.screen, Screen::MountainMap);
    game.apply_command(UiCommand::MapMark);
    let mark = game.map.waypoint.unwrap();
    let before = game.trail.points().len();
    assert!(before > 0);
    press(&mut game, |a| a.camera_cycle = true);
    assert_eq!(game.confirm, Some(Confirm::ClearTracks));
    press(&mut game, |a| a.mountain_map = true);
    assert_eq!(game.confirm, Some(Confirm::ClearTracks));
    press(&mut game, |a| a.back = true);
    assert_eq!(game.trail.points().len(), before);
    press(&mut game, |a| a.camera_cycle = true);
    game.apply_command(UiCommand::ChooseConfirm(1));
    assert!(game.trail.points().is_empty());
    assert_eq!(game.map.waypoint, Some(mark));
    press(&mut game, |a| a.mountain_map = true);
    assert_eq!(game.screen, Screen::Pause);
    game.apply_command(UiCommand::DropTestHill);
    assert_eq!(game.map.waypoint, None);
}

#[test]
fn map_and_pause_do_not_repeat_pole_push() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.step_frame(
        0.01,
        InputFrame {
            buttons: Buttons::POLE_PUSH,
            ..Default::default()
        },
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(game.last_snapshot.events.contains(&SimEvent::PolePush));
    for action in [
        MenuActions {
            pause: true,
            ..Default::default()
        },
        MenuActions::default(),
    ] {
        game.step_frame(0.01, Default::default(), DVec2::ZERO, action);
        assert!(game.last_snapshot.events.is_empty());
    }
    game.apply_command(UiCommand::EnterMountainMap);
    for (action, then) in [
        (MenuActions::default(), Screen::MountainMap),
        (
            MenuActions {
                back: true,
                ..Default::default()
            },
            Screen::Pause,
        ),
        (MenuActions::default(), Screen::Pause),
    ] {
        game.step_frame(0.01, Default::default(), DVec2::ZERO, action);
        assert_eq!(game.screen, then);
        assert!(game.last_snapshot.events.is_empty());
    }
}

#[test]
fn menu_restart_cuts_history_and_dismisses_replay() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.step_frame(
        0.04,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    game.enter_replay();
    let replay_eye = game.last_view.eye;
    game.apply_command(UiCommand::RestartRun);
    assert!(game.replay_player.is_none() && game.last_replay_frame.is_none());
    assert_ne!(game.last_view.eye, replay_eye);
    let eye = game.last_view.eye;
    game.step_frame(0.0, Default::default(), DVec2::ZERO, MenuActions::default());
    assert!(game.last_view.eye.distance(eye) < 1e-8);
    assert_eq!(game.trail.points().last().unwrap().segment, 1);
    assert_eq!(
        game.replay_buffer
            .freeze_clip()
            .events
            .last()
            .unwrap()
            .event,
        SimEvent::Restart
    );
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn recorded_run_survives_a_tuning_change() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording().unwrap();
    for _ in 0..4 {
        game.step_frame(
            0.05,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    let expected = game.ride.snapshot().pelvis;
    let rec = game.ride.stop_recording().unwrap();
    game.ride.sim_mut().unwrap().skier.tune.leg[1] -= 0.08;
    game.start_playback(rec).unwrap();
    while game.ride.is_playing_back() {
        game.step_frame(
            0.05,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    assert_eq!(game.ride.snapshot().pelvis, expected);
}

#[test]
fn pin_survives_a_new_session_and_weather_change_on_same_hill() {
    let store = MemoryStorage::default();
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.step_frame(
        0.01,
        InputFrame {
            buttons: Buttons::SET_PIN,
            ..Default::default()
        },
        DVec2::ZERO,
        MenuActions::default(),
    );
    let pin = game.ride.pin().unwrap();
    game.flush_settings(&store);
    drop(game);
    let mut game = GameSession::new_sync(UserSettings::load(&store), false).unwrap();
    game.apply_command(UiCommand::SelectWeather(1));
    game.apply_command(UiCommand::DropTestHill);
    assert_eq!(game.ride.pin(), Some(pin));
}

#[test]
fn holding_restart_on_redline_returns_to_the_drop_instead_of_a_jump() {
    let mut settings = UserSettings::default();
    settings.choose_place("sidetrack");
    settings.drop_index = 4;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    let top = game.ride.spawn();
    assert!((top.x - 475.).abs() < 1. && top.z < 20., "{top:?}");
    // A reset here used to pick the second jump's approach at z = 171 m.
    game.ride
        .restart(Some(firn_sim::sim::Spawn { z: 307., ..top }));
    assert!(game.ride.pin().is_none());
    let back = InputFrame {
        buttons: Buttons::RESTART,
        ..InputFrame::default()
    };
    for _ in 0..40 {
        game.step_frame(0.01, back, DVec2::ZERO, MenuActions::default());
    }
    let skier = game.ride.snapshot().com;
    assert!(
        (skier.z - top.z).abs() < 1. && (skier.x - top.x).abs() < 1.,
        "{skier:?}"
    );
    assert!(game.ride.pin().is_none());
}

#[test]
fn a_spillway_restart_never_goes_back_to_pendulum() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    // A pin saved by a build which only knew the mountain, not the start.
    let pin = firn_sim::sim::Spawn {
        x: 1405.53,
        z: 2049.66,
        speed: 0.,
        heading: DVec3::Z,
    };
    game.settings.pins.insert(firn_world::HOME.to_owned(), pin);
    let pin = firn_sim::sim::Spawn {
        x: pin.x + 1024.,
        z: pin.z + 2048.,
        ..pin
    };
    let drop = |game: &mut GameSession, index| {
        game.settings.drop_index = index;
        game.drop_in_sync().unwrap();
    };
    drop(&mut game, 10);
    assert_eq!(game.ride.pin(), Some(pin));
    drop(&mut game, 8);
    assert_eq!(game.ride.pin(), None);
    game.apply_command(UiCommand::RestartRun);
    assert!((game.ride.snapshot().com.x - 3006.).abs() < 1.);
    game.step_frame(
        0.01,
        InputFrame {
            buttons: Buttons::SET_PIN,
            ..Default::default()
        },
        DVec2::ZERO,
        MenuActions::default(),
    );
    let pipe = game.ride.pin().unwrap();
    assert!((pipe.x - 3006.).abs() < 1.);
    let store = MemoryStorage::default();
    game.flush_settings(&store);
    game.settings = UserSettings::load(&store);
    drop(&mut game, 10);
    assert_eq!(game.ride.pin(), Some(pin));
    game.apply_command(UiCommand::Pause);
    press(&mut game, |a| a.action_y = true);
    assert_eq!(game.ride.pin(), None);
    press(&mut game, |a| a.action_y = true);
    assert_eq!(game.ride.pin(), Some(pin));
    assert_eq!(game.settings.run_pin(firn_world::HOME), Some(pin));
    press(&mut game, |a| a.action_y = true);
    game.apply_command(UiCommand::Resume);
    game.flush_settings(&store);
    game.settings = UserSettings::load(&store);
    drop(&mut game, 8);
    assert_eq!(game.ride.pin(), Some(pipe));
    drop(&mut game, 10);
    game.apply_command(UiCommand::Pause);
    assert!(game.pause_pin_action().is_none());
    press(&mut game, |a| a.action_y = true);
    assert_eq!(game.ride.pin(), None);
}

/// One frame with a single menu action.
fn press(game: &mut GameSession, set: impl Fn(&mut MenuActions)) {
    let mut actions = MenuActions::default();
    set(&mut actions);
    game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, actions);
}

fn nightjar() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place("nightjar");
    let mut g = GameSession::new_sync(settings, true).unwrap();
    g.drop_in_sync().unwrap();
    g
}

fn arrive(g: &mut GameSession, run: usize) {
    let (x, z) = g
        .ride
        .hill
        .world()
        .unwrap()
        .mountain()
        .route(run)
        .last()
        .unwrap();
    g.ride.restart(Some(firn_sim::sim::Spawn {
        x,
        z,
        speed: 2.,
        heading: DVec3::Z,
    }));
    g.finish_restart();
    press(g, |_| {});
}

#[test]
fn a_village_transfer_keeps_the_summit_line_and_stops_for_a_change_at_the_bell() {
    let mut g = GameSession::new_sync(UserSettings::default(), true).unwrap();
    g.drop_in_sync().unwrap();
    let ground = g.ride.ground();
    let m = g.ride.hill.world().unwrap().mountain().clone();
    let stops = &m.stations[0].departures;
    for reduced in [false, true] {
        g.settings.reduced_motion = reduced;
        for &line in stops {
            arrive(&mut g, 0);
            press(&mut g, |a| a.mountain_map = true);
            g.apply_command(UiCommand::MapRun(line));
            press(&mut g, |a| a.lift = true);
            if !reduced {
                assert_eq!(g.map.ascent.unwrap().lift.drop, 0);
                press(&mut g, |a| a.back = true);
                assert!(g.map.ascent.is_none());
                assert_eq!(g.map.selected, line);
                assert!((g.last_snapshot.com.z - m.stations[1].at.1).abs() < 25.);
                press(&mut g, |a| a.lift = true);
                g.finish_lift();
            }
            assert!((g.last_snapshot.com.z - m.stations[0].at.1).abs() < 40.);
            assert_eq!(g.screen, Screen::MountainMap);
            assert_eq!(g.settings.drop_index, 0);
            assert_eq!(g.map.selected, line);
            assert_eq!(g.nearby_lift().unwrap().drop, line);
            press(&mut g, |a| a.lift = true);
            if !reduced {
                g.finish_lift();
            }
            assert_eq!(g.screen, Screen::Skiing);
            assert_eq!(g.settings.drop_index, line);
            assert_eq!(g.ride.ground(), ground);
            assert!((g.last_snapshot.com.z - m.drops[line].at.1).abs() < 1.);
        }
    }
}

#[test]
fn every_home_line_has_a_lift_connection_on_the_same_snow() {
    let mut g = GameSession::new_sync(UserSettings::default(), true).unwrap();
    g.drop_in_sync().unwrap();
    let here = g.grounds();
    assert_eq!(here.place, firn_world::HOME);
    assert_eq!(g.settings.drop_index, 0);
    assert_eq!(g.drop_infos.len(), g.mapped_place().lines.len());
    assert_eq!(g.drop_infos[13].name, "Big Air");
    g.settings.reduced_motion = true;
    // Arrive from the bowl, village and north face. Pick every route
    // advertised at that station, including both race starts.
    let ground = g.ride.ground();
    let m = g.ride.hill.world().unwrap().mountain().clone();
    assert_eq!(m.stations.len(), 3);
    let mut reached = vec![];
    for (from, station) in [1, 0, 17].into_iter().zip(&m.stations) {
        let end = DVec2::from(m.route(from).last().unwrap());
        assert!(end.distance(station.at.into()) < 25.);
        for &drop in &station.departures {
            arrive(&mut g, from);
            press(&mut g, |a| a.mountain_map = true);
            g.apply_command(UiCommand::MapRun(drop));
            assert_eq!(
                g.nearby_lift().map(|l| l.drop),
                Some(drop),
                "{from} -> {drop}"
            );
            press(&mut g, |a| a.lift = true);
            assert_eq!(g.screen, Screen::Skiing);
            assert_eq!(g.settings.drop_index, drop);
            assert_eq!(g.grounds(), here);
            assert_eq!(g.ride.ground(), ground);
            let spawn = drop_spawn(g.ride.hill.world().unwrap(), drop).unwrap();
            assert_eq!(g.ride.spawn(), spawn);
            reached.push(drop);
        }
    }
    reached.sort_unstable();
    assert_eq!(reached, (0..m.drops.len()).collect::<Vec<_>>());
    // Someone who has just taken the village lift can change to every
    // upper platform without trying to climb back up to the interchange.
    arrive(&mut g, 0);
    press(&mut g, |a| a.mountain_map = true);
    g.apply_command(UiCommand::MapRun(0));
    press(&mut g, |a| a.lift = true);
    press(&mut g, |a| a.mountain_map = true);
    for &drop in &m.stations[0].departures {
        g.apply_command(UiCommand::MapRun(drop));
        assert_eq!(g.nearby_lift().map(|l| l.drop), Some(drop));
    }
    press(&mut g, |a| a.back = true);
    for run in 0..g.drop_infos.len() {
        arrive(&mut g, run);
        assert!(g.nearby_lift().is_some(), "stranded on {run}");
    }
    g.company = Some(crate::net::Company {
        line: "Together".into(),
        at: None,
    });
    assert!(g.nearby_lift().is_some(), "stranded with a friend");
}

#[test]
fn lift_stations_are_reachable_from_all_nightjar_finishes() {
    let mut g = nightjar();
    assert!(g.nearby_lift().is_none());
    press(&mut g, |a| a.mountain_map = true);
    g.map.cursor = DVec2::new(919., 1618.);
    press(&mut g, |a| a.lift = true);
    assert!(g.map.ascent.is_none(), "moving the map cannot board");
    press(&mut g, |a| a.back = true);
    for run in 0..g.ride.hill.world().unwrap().drop_points().len() {
        arrive(&mut g, run);
        g.settings.drop_index = run;
        assert_eq!(
            g.nearby_lift().map(|l| l.drop),
            Some(run),
            "at finish {run}"
        );
    }
    g.expedition = Some(expedition::Expedition::new(19, g.settings.ski));
    assert!(g.nearby_lift().is_none());
}

#[test]
fn lift_preserves_tracks_and_switches_pins_only_on_arrival() {
    let mut g = nightjar();
    arrive(&mut g, 0);
    g.settings.reduced_motion = false;
    let pin = g.ride.sim().unwrap().here();
    g.settings.set_run_pin(g.ride.place(), Some(pin));
    let sim = g.ride.sim_mut().unwrap();
    sim.set_pin(Some(pin));
    sim.tiles.deposit(630., 700., 3., 0.4, 117.);
    let depth = sim.tiles.height_change(630., 700.);
    assert!(depth > 0.);
    let last = g.last_snapshot.clone();
    let segment = g.trail.points().last().unwrap().segment;
    press(&mut g, |a| a.lift = true);
    assert_eq!(g.screen, Screen::MountainMap);
    for _ in 0..90 {
        press(&mut g, |_| {});
    }
    assert!((g.map.ascent.unwrap().progress() - 0.5).abs() < 1e-6);
    press(&mut g, |a| a.back = true);
    assert_eq!(g.screen, Screen::Skiing);
    assert_eq!(g.last_snapshot.pelvis, last.pelvis);
    assert_eq!(g.last_snapshot.tick, last.tick);
    press(&mut g, |a| a.mountain_map = true);
    g.apply_command(UiCommand::MapRun(1));
    press(&mut g, |a| a.lift = true);
    assert_eq!(g.map.ascent.unwrap().lift.drop, 1);
    press(&mut g, |a| a.back = true);
    assert_eq!(g.screen, Screen::MountainMap);
    assert_eq!(g.map.selected, 1);
    assert_eq!(g.ride.pin(), Some(pin));
    assert!(g.map.cursor.y < 200.);
    press(&mut g, |a| a.lift = true);
    press(&mut g, |a| a.confirm = true);
    assert_eq!(g.screen, Screen::Skiing);
    assert_eq!(g.settings.drop_index, 1);
    assert_eq!(
        g.ride.spawn(),
        drop_spawn(g.ride.hill.world().unwrap(), 1).unwrap()
    );
    assert_eq!(g.ride.pin(), None);
    assert_eq!(g.ride.sim().unwrap().tiles.height_change(630., 700.), depth);
    assert_eq!(g.trail.points().last().unwrap().segment, segment + 1);
    assert!(g.last_snapshot.com.z < 200.);
    assert!(g.nearby_lift().is_none());
    arrive(&mut g, 1);
    press(&mut g, |a| a.mountain_map = true);
    g.apply_command(UiCommand::MapRun(0));
    press(&mut g, |a| a.lift = true);
    g.finish_lift();
    assert_eq!(g.ride.pin(), Some(pin));
}

#[test]
fn lift_unloads_once_in_both_motion_settings() {
    let mut g = nightjar();
    for (run, reduce) in [(2, false), (3, true)] {
        arrive(&mut g, run);
        g.settings.reduced_motion = reduce;
        press(&mut g, |a| a.lift = true);
        if !reduce {
            for _ in 0..181 {
                press(&mut g, |_| {});
            }
        }
        assert_eq!(g.screen, Screen::Skiing);
        assert!(g.map.ascent.is_none());
        assert_eq!(g.settings.drop_index, run);
        assert_eq!(
            g.ride.spawn(),
            drop_spawn(g.ride.hill.world().unwrap(), run).unwrap()
        );
        assert!(g.last_snapshot.com.z < 540.);
    }
}

fn paused_run() -> GameSession {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..30 {
        press(&mut game, |_| {});
    }
    press(&mut game, |a| a.pause = true);
    assert_eq!(game.screen, Screen::Pause);
    game
}

#[test]
fn replay_pause_holds_the_directors_lens_as_well_as_the_skier() {
    let mut game = paused_run();
    game.enter_replay();
    press(&mut game, |_| {});
    let before = game.view();
    assert!(!game.holds_detail());
    game.apply_command(UiCommand::ReplayTogglePause);
    assert!(game.holds_detail());
    let at = game.last_snapshot.time;
    for _ in 0..60 {
        press(&mut game, |_| {});
    }
    assert_eq!(game.last_snapshot.time, at);
    assert_eq!(game.view().eye, before.eye);
    assert_eq!(game.view().direction, before.direction);
    assert_eq!(game.view().roll, before.roll);
}

#[test]
fn replay_pointer_seek_holds_the_selected_frame_immediately() {
    let mut game = paused_run();
    game.enter_replay();
    let clip = game.replay_player.as_ref().unwrap().clip();
    let at = 0.5 * (clip.start_time() + clip.end_time());
    let selected = clip.sample_snapshot(at).unwrap().snapshot;
    game.apply_command(UiCommand::ReplayScrub(at));
    assert_eq!(game.last_snapshot.time, selected.time);
    assert_eq!(game.last_snapshot.pelvis, selected.pelvis);
    assert!(game.replay_player.as_ref().unwrap().is_paused());
    press(&mut game, |_| {});
    assert_eq!(game.last_snapshot.time, selected.time);
}

#[test]
fn camera_preview_uses_the_title_skier_and_preserves_a_live_camera_choice() {
    let mut title = on_the_test_hill();
    title.apply_command(UiCommand::OpenSettings);
    title.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Camera));
    let tick = title.last_snapshot.tick;
    press(&mut title, |a| a.action_y = true);
    assert!(title.last_snapshot.tick > tick);
    assert_eq!(title.camera.mode, CamMode::Action);
    let action = title.view();
    assert!(title.take_camera_cut());
    press(&mut title, |a| a.right = true);
    assert_eq!(title.camera.mode, CamMode::Chase);
    assert!(title.take_camera_cut());
    // The mounts are less than a metre apart. The actual lens is what
    // distinguishes the frame from the previous view.
    assert_eq!(title.view().shot.bend, title.camera.rig().lens.bend);
    assert!(title.view().fov < action.fov);
    press(&mut title, |a| a.right = true);
    assert!(title.view().shot.worn > 0.9);
    press(&mut title, |a| a.back = true);
    assert_eq!(title.camera.mode, CamMode::Chase);
    assert_eq!(title.view().shot.worn, 0.);
    assert!(title.take_camera_cut());
    assert!(matches!(title.screen, Screen::Settings { .. }));

    let mut game = paused_run();
    game.apply_command(UiCommand::Resume);
    press(&mut game, |a| a.camera_cycle = true);
    assert_eq!(game.camera.mode, CamMode::Helmet);
    press(&mut game, |a| a.pause = true);
    let tick = game.ride.snapshot().tick;
    let actual = game.view();
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Camera));
    game.apply_command(UiCommand::ToggleSettingsPreview);
    assert_ne!(game.view().eye, actual.eye);
    press(&mut game, |a| a.down = true);
    let old = game.view().fov;
    press(&mut game, |a| a.right = true);
    assert!(game.view().fov > old);
    press(&mut game, |a| a.back = true);
    assert_eq!(game.view().eye, actual.eye);
    press(&mut game, |a| a.back = true);
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.ride.snapshot().tick, tick);
    assert_eq!(game.camera.mode, CamMode::Helmet);
    assert_eq!(game.settings.camera, CameraPreset::Action);
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn frame_limit_focus_recovers_when_the_display_changes_during_preview() {
    use crate::pace::{Goal, Report};
    use crate::settings::FrameRate;
    let mut game = paused_run();
    game.pacing = Some(Report {
        goal: Goal {
            refresh: 1. / 144.,
            sync: true,
            limit: FrameRate::Display,
        },
        frame: 1. / 144.,
        work: [0.; 2],
        waited: 0.,
        room: 1. / 144.,
        size: 1.,
        held_by: None,
    });
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Display));
    press(&mut game, |a| a.down = true);
    press(&mut game, |a| a.down = true);
    press(&mut game, |a| a.action_y = true);
    let focused = |g: &GameSession| g.options_tab.options()[g.options_focus];
    assert_eq!(focused(&game), OptionId::FrameRate);
    let original = game.settings.clone();
    game.pacing.as_mut().unwrap().goal.refresh = 1. / 60.;
    press(&mut game, |_| {});
    assert!(game.settings_preview);
    assert_eq!(focused(&game), OptionId::VSync);
    assert_eq!(game.settings, original);
    press(&mut game, |a| a.down = true);
    assert_eq!(focused(&game), OptionId::Resolution);
}

#[test]
fn cancelling_a_preview_keeps_the_paused_run_and_its_recording() {
    let mut game = on_the_test_hill();
    game.begin_drop_in();
    game.start_recording().unwrap();
    press(&mut game, |_| {});
    press(&mut game, |a| a.pause = true);
    let setup = game.setup_summary();
    let original = game.settings.clone();
    let tick = game.ride.snapshot().tick;
    let view = game.last_view;
    game.apply_command(UiCommand::GoOverview);
    game.apply_command(UiCommand::SelectWeather(game.custom_weather_index()));
    game.apply_command(UiCommand::SelectTimeOfDay(TimeOfDay::Night));
    let store = MemoryStorage::default();
    game.flush_settings(&store);
    let saved = UserSettings::load(&store);
    assert_eq!(saved.time_of_day, original.time_of_day);
    assert_eq!(saved.weather_index, original.weather_index);
    game.apply_command(UiCommand::ScoutDrop);
    press(&mut game, |a| a.back = true);
    assert_eq!(game.screen, Screen::Overview);
    press(&mut game, |a| a.back = true);
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.setup_summary(), setup);
    assert_eq!(game.ride.snapshot().tick, tick);
    assert_eq!(game.last_view.eye, view.eye);
    assert_eq!(game.last_view.direction, view.direction);
    assert!(game.ride.is_recording());
    game.apply_command(UiCommand::GoOverview);
    game.apply_command(UiCommand::SelectTimeOfDay(TimeOfDay::Night));
    game.apply_command(UiCommand::DropIn);
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.time_of_day, TimeOfDay::Night);
    assert!(!game.ride.is_recording());
}

#[test]
fn confirming_cancel_does_not_change_the_overlay_behind_a_dialog() {
    let mut game = paused_run();
    game.apply_command(UiCommand::EnterMountainMap);
    let overlay = game.overlay;
    game.apply_command(UiCommand::Ask(Confirm::ClearTracks));
    press(&mut game, |a| a.confirm = true);
    assert_eq!(game.confirm, None);
    assert_eq!(game.screen, Screen::MountainMap);
    assert_eq!(game.overlay, overlay);
}

#[test]
fn dialog_defaults_to_cancel_and_takes_all_input() {
    let mut game = paused_run();
    let last = game.pause_items().len() - 1;
    press(&mut game, |a| a.up = true);
    assert_eq!(game.pause_focus, last);
    press(&mut game, |a| a.confirm = true);
    assert_eq!(game.confirm, Some(Confirm::Quit));

    // Confirming straight away is a safe no, and the menu behind stays put.
    press(&mut game, |a| a.confirm = true);
    assert_eq!((game.confirm, game.quit_requested), (None, false));
    assert_eq!((game.screen, game.pause_focus), (Screen::Pause, last));

    // Back closes the dialog without also resuming the run.
    press(&mut game, |a| a.confirm = true);
    press(&mut game, |a| {
        a.back = true;
        a.pause = true;
    });
    assert_eq!((game.confirm, game.screen), (None, Screen::Pause));

    press(&mut game, |a| a.confirm = true);
    press(&mut game, |a| a.right = true);
    press(&mut game, |a| a.confirm = true);
    assert!(game.quit_requested);
}

#[test]
fn losing_focus_or_the_pad_pauses_only_a_live_run() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.focus_lost();
    game.controller_lost();
    assert_eq!(game.screen, Screen::Title);

    game.apply_command(UiCommand::DropTestHill);
    game.controller_lost();
    assert_eq!(game.screen, Screen::Pause);
    assert!(game.status_banner.is_some());

    game.apply_command(UiCommand::Resume);
    game.focus_lost();
    assert_eq!(game.screen, Screen::Pause);
}

#[test]
fn leaving_a_run_stops_recording_before_attract_mode() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording().unwrap();
    game.step_frame(
        0.02,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::QuitToTitle);
    assert_eq!(game.screen, Screen::Title);
    game.step_frame(
        0.02,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(!game.ride.is_recording());
    assert_eq!(
        game.ride
            .last_recording()
            .unwrap()
            .recording
            .ticks()
            .count(),
        20
    );
}

#[test]
fn playback_rebuilds_test_hill_profiles_with_recorded_snow() {
    use firn_sim::skier::SkierSize;
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    // As in runs from before everybody weighed the same.
    game.skier_tune.size = SkierSize::Heavy;
    for (_, k) in &mut game.snow_tune.stiffness {
        *k *= 0.6;
    }
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording().unwrap();
    for _ in 0..8 {
        game.step_frame(
            0.025,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    let end = game.ride.snapshot().clone();
    let tape = game.ride.stop_recording().unwrap();
    // This run also predates free pipe entrances.
    let recorded = ron::to_string(&tape).unwrap();
    let old = recorded.replace(",free_entry:true", "");
    assert_ne!(old, recorded);
    game.snow_tune = SnowTuning::default();
    game.skier_tune.size = SkierSize::Standard;
    // Distinguish keeping the live values from resetting to defaults.
    game.skier_tune.most_edge *= 0.9;
    game.snow_tune.stiffness[0].1 *= 1.1;
    let live = (game.skier_tune.clone(), game.snow_tune.clone());
    for natural in [true, false] {
        game.apply_command(UiCommand::DropTestHill);
        game.start_playback(ron::from_str(&old).unwrap()).unwrap();
        let sim = game.ride.sim().unwrap();
        assert!((sim.skier.mass() - 102.).abs() < 1e-9);
        assert!(!sim.skier.tune.ride.free_entry);
        if natural {
            while game.ride.is_playing_back() {
                game.step_frame(0.05, Default::default(), DVec2::ZERO, Default::default());
            }
            assert_eq!(&end, game.ride.snapshot());
        } else {
            game.step_frame(0.05, Default::default(), DVec2::ZERO, Default::default());
            assert!(game.ride.is_playing_back());
            game.end_input_session();
        }
        game.apply_command(UiCommand::RestartRun);
        assert!(game.ride.began_with_playback());
        assert!(!game.ride.sim().unwrap().skier.tune.ride.free_entry);
        game.apply_command(UiCommand::DropTestHill);
        let sim = game.ride.sim().unwrap();
        assert!(!game.ride.began_with_playback());
        assert_eq!(sim.skier.tune, live.0);
        assert_eq!(sim.snow, live.1);
    }
}

/// A replay that starts over or goes back hands the camera an earlier moment.
#[test]
fn every_view_takes_a_replay_that_goes_back() {
    let mut game = on_the_test_hill();
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..80 {
        game.step_frame(0.05, InputFrame::default(), DVec2::ZERO, Default::default());
    }
    game.enter_replay();
    for view in CameraPreset::ALL {
        press(&mut game, |a| a.replay_view = true);
        for frame in 0..110 {
            let was = game.last_snapshot.time;
            let actions = MenuActions {
                left: frame == 30,
                ..Default::default()
            };
            game.step_frame(0.05, InputFrame::default(), DVec2::ZERO, actions);
            let v = game.view();
            assert!(
                v.eye.is_finite() && v.direction.is_normalized() && v.fov.is_finite(),
                "{view:?} from {was} to {}: {v:?}",
                game.last_snapshot.time
            );
        }
    }
}

#[test]
fn transient_save_failure_keeps_pending_settings_for_retry() {
    struct Unavailable;
    impl Storage for Unavailable {
        fn load(&self, _: &str) -> Option<String> {
            None
        }
        fn save(&self, _: &str, _: &str) -> Result<(), String> {
            Err("unavailable".into())
        }
    }
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::SelectDrop(5));
    game.flush_settings(&Unavailable);
    assert!(game.settings_dirty);
    let storage = MemoryStorage::default();
    game.flush_settings(&storage);
    assert_eq!(UserSettings::load(&storage).drop_index, 5);
    assert!(!game.settings_dirty);
}

#[test]
fn panicking_loader_surfaces_visible_error_and_allows_retry() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let mut loader = WorldLoader::new();
    loader.spawn_for_test(|| panic!("simulated worker crash"));
    game.loader = Some(loader);
    game.screen = Screen::Loading {
        next: PostLoadTarget::Title,
    };

    let start = std::time::Instant::now();
    while matches!(game.screen, Screen::Loading { .. }) {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "panicking loader left session stuck on Loading"
        );
        game.step_frame(
            1.0 / 60.0,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        std::thread::yield_now();
    }

    assert_eq!(game.screen, Screen::Title);
    let err = game
        .load_error()
        .expect("panic must populate visible load_error");
    assert!(err.contains("simulated worker crash"), "err was: {err}");

    // Retrying from Title via ActionY re-enters Loading cleanly.
    game.step_frame(
        1.0 / 60.0,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            action_y: true,
            ..Default::default()
        },
    );
    assert_eq!(
        game.screen,
        Screen::Loading {
            next: PostLoadTarget::Title
        }
    );
}

#[test]
fn replay_syncs_snow_marks_without_leaking_future_tracks() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    for i in 0..90 {
        let steer = if (i / 20) % 2 == 0 { 0.65 } else { -0.65 };
        let input = InputFrame::from_axes(steer, 0.1, 0.35, 0.0, Buttons::default());
        game.step_frame(1.0 / 60.0, input, DVec2::ZERO, MenuActions::default());
        let marks = game.ride.marks();
        game.record_live_marks(&marks);
        let _ = game.ride.take_replay_marks();
        let _ = game.take_pending_spray();
    }
    assert!(game.replay_buffer.mark_count() > 0);
    let end_mark = game
        .replay_buffer
        .freeze_clip()
        .marks
        .into_iter()
        .rev()
        .map(|m| m.mark)
        .find(|m| m.depth[0].max(m.depth[1]) > 0.001)
        .expect("recorded end mark with positive depth");
    let edge_sign = if end_mark.depth[0] >= end_mark.depth[1] {
        1.0
    } else {
        -1.0
    };
    let end_sample =
        end_mark.position + end_mark.across * (edge_sign * f64::from(end_mark.half_width));

    // A late sluff in the live world must not be audible on a clean replay.
    game.ride.sim_mut().unwrap().tiles.sluff.fingers[0].mass = 7.;
    assert_eq!(game.audible_sluff().unwrap().mass(), 7.);
    game.enter_replay();
    assert_eq!(game.audible_sluff().unwrap().mass(), 0.);
    let new_snow = |game: &mut GameSession| {
        let tiles = game.replay_tiles.as_mut();
        tiles.is_some_and(|t| t.take_cleared())
    };
    assert!(new_snow(&mut game));
    let initial_marks = game.take_pending_marks();
    assert!(
        game.replay_tiles().is_some(),
        "replay must maintain its own SnowTiles"
    );
    let start_end_cell = game
        .replay_tiles()
        .unwrap()
        .cell(end_sample.x, end_sample.z);
    assert!(
        start_end_cell.packed < 1e-4,
        "future track leaked into replay start: {start_end_cell:?}"
    );

    // Stepping forward adds marks to the same snow.
    let mut forward_marks = initial_marks;
    let mut saw_incremental = false;
    for _ in 0..45 {
        game.step_frame(
            1.0 / 60.0,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        let batch = game.take_pending_marks();
        if !new_snow(&mut game) && !batch.is_empty() {
            saw_incremental = true;
        }
        forward_marks.extend(batch);
    }
    assert!(
        saw_incremental && !forward_marks.is_empty(),
        "expected incremental replay marks while stepping forward"
    );

    // Pause, then scrub to end and verify the end mark populates inside replay_tiles.
    game.apply_command(UiCommand::ReplayTogglePause);
    let clip_end = game.replay_player.as_ref().unwrap().clip().end_time();
    game.apply_command(UiCommand::ReplayScrub(clip_end));
    game.step_frame(
        1.0 / 60.0,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let scrub_marks = game.take_pending_marks();
    assert!(new_snow(&mut game));
    // Every mark so far, not only those around the skier.
    let first = game.replay_buffer.freeze_clip().marks[0].mark.position;
    assert!(scrub_marks.iter().any(|m| m.position == first));
    assert!(
        game.replay_tiles()
            .unwrap()
            .cell(end_sample.x, end_sample.z)
            .packed
            > 0.0,
        "expected end mark {end_mark:?} packed at {end_sample:?}"
    );

    // Afterwards the hill is as it was before, and nothing is printed twice.
    game.apply_command(UiCommand::ExitReplay);
    assert!(game.replay_tiles().is_none());
    assert!(game.take_pending_marks().is_empty());
    assert_eq!(game.audible_sluff().unwrap().mass(), 7.);
    assert!(game.ride.snow().1.cell(end_sample.x, end_sample.z).packed > 0.);
}

#[test]
fn every_drop_has_its_own_squalls_and_keeps_them() {
    let presets = firn_sim::weather::presets();
    let storm = presets.iter().find(|p| p.name == "Storm day").unwrap();
    let snow = |place: &str, drop| {
        let mut settings = UserSettings::default();
        settings.choose_place(place);
        settings.drop_index = drop;
        let setup = build_setup(&settings, storm);
        [0.0, 20.0, 40.0].map(|t| setup.weather(t).snow)
    };
    let one = snow("firn", 0);
    assert_eq!(one, snow("firn", 0));
    for other in [snow("firn", 1), snow("cinderbank", 0), snow("park", 0)] {
        let off = one.iter().zip(other).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0, f64::max) > 0.05, "{one:?} {other:?}");
    }
}

#[test]
fn skiing_through_the_selected_park_finish_awards_one_saved_unlock() {
    let storage = MemoryStorage::default();
    let mut g = GameSession::new_sync(UserSettings::load(&storage), true).unwrap();
    g.apply_command(UiCommand::EnterMountainMap);
    let chosen = g
        .drop_infos
        .iter()
        .position(|d| d.name == "Juniper Park")
        .unwrap();
    g.apply_command(UiCommand::MapRun(chosen));
    g.apply_command(UiCommand::MapStart);
    assert_eq!(g.screen, Screen::Skiing);
    assert_eq!(g.settings.drop_index, chosen);
    assert_eq!(g.settings.progress.next(), Some((1, "Puffer jacket")));
    let world = g.ride.hill.world().unwrap();
    let target = world
        .finishes()
        .iter()
        .find(|goal| goal.finishes_drop(chosen))
        .unwrap();
    let heading = DVec3::new(target.forward.x, 0., target.forward.y);
    let from = target.center - 6. * heading;
    // Skip the approach, then let the regular live simulation cross the line.
    g.ride.restart(Some(firn_sim::sim::Spawn {
        x: from.x,
        z: from.z,
        heading,
        speed: 12.,
    }));
    g.settings_dirty = false;
    for _ in 0..90 {
        g.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    assert!(g.finishes.arrival().is_some_and(|a| a.is_target));
    assert!(g.settings_dirty);
    g.settings.save(&storage).unwrap();
    let profile = UserSettings::load(&storage);
    assert!(
        profile
            .progress
            .style(crate::character::look::Part::Jacket, 1)
    );
    assert_eq!(profile.progress.next(), Some((1, "Float skis")));
    assert_eq!(profile.drop_index, chosen);
}

#[test]
fn gear_access_follows_the_next_drop() {
    use crate::progression::Mode;
    let mut game = on_the_test_hill();
    game.settings.progress.mode = Mode::Earn;
    game.overview_tab = OverviewTab::GearAndLight;
    game.apply_command(UiCommand::SelectSki(SkiPreset::AllMountain));
    game.apply_command(UiCommand::SelectSki(SkiPreset::Float));
    assert_eq!(game.settings.ski, SkiPreset::AllMountain);
    // Skip all the locked pairs in both directions and wrap at the last tile.
    for next in [SkiPreset::TwinTip, SkiPreset::Carver] {
        game.step_overview(
            0.016,
            DVec2::ZERO,
            MenuActions {
                right: true,
                ..Default::default()
            },
        );
        assert_eq!(game.settings.ski, next);
    }
    game.apply_command(UiCommand::SelectSki(SkiPreset::TwinTip));
    let left = |game: &mut GameSession| {
        game.step_overview(
            0.016,
            DVec2::ZERO,
            MenuActions {
                left: true,
                ..Default::default()
            },
        );
    };
    left(&mut game);
    assert_eq!(game.settings.ski, SkiPreset::AllMountain);
    game.settings.progress.earn();
    game.settings.progress.earn();
    game.apply_command(UiCommand::SelectSki(SkiPreset::TwinTip));
    left(&mut game);
    assert_eq!(game.settings.ski, SkiPreset::Float);
    game.begin_drop_in();
    let sim = game.ride.sim().unwrap();
    assert_eq!(sim.setup.ski, SkiPreset::Float);
    assert!((sim.skier.mass() - 87.).abs() < 1e-9);
}

#[test]
fn picture_limits_restore_after_low_quality_reduced_motion_and_reload() {
    use crate::settings::{GraphicsTier, Resolution};
    let mut game = paused_run();
    let original = game.render_cfg;
    game.settings.camera = CameraPreset::Chest;
    game.settings.motion_blur = 0.4;
    game.settings.camera_shake = 0.85;
    game.settings.lens_snow = 0.6;
    game.settings.graphics.bloom = false;
    game.settings.graphics.sharpening = 0.25;
    game.settings.graphics.particles = 0.5;
    game.settings.graphics.shading = false;
    game.settings.resolution = Resolution::Percent50;
    game.apply_command(UiCommand::OptionChanged(OptionId::Camera));
    for _ in 0..8 {
        game.sync_settings_to_subsystems();
        let cfg = game.render_cfg.picture();
        assert_eq!(cfg.picture_size([3840, 2160]), [1920, 1080]);
        assert_eq!(cfg.sharpen, original.sharpen * 0.25);
        assert_eq!([cfg.bloom, cfg.flare, cfg.streak], [0.; 3]);
        assert!(!cfg.shaded());
        assert_eq!(cfg.particles, 0.5);
        assert_eq!(cfg.glass, 0.6);
        assert!(cfg.far_shadows());
    }
    game.settings.tier = GraphicsTier::Low;
    game.settings.reduced_motion = true;
    game.apply_command(UiCommand::SaveSettings);
    assert!(!game.render_cfg.far_shadows());
    assert_eq!(game.view().shot.shutter, 0.);
    assert_eq!(game.render_cfg.glass, 0.);
    let store = MemoryStorage::default();
    game.flush_settings(&store);
    assert_eq!(UserSettings::load(&store), game.settings);
    game.settings.tier = GraphicsTier::High;
    game.settings.reduced_motion = false;
    game.settings.resolution = Resolution::Automatic;
    game.render_cfg.particles = 0.3;
    game.render_cfg.effects = 0.45;
    game.sync_settings_to_subsystems();
    let frame = game.render_cfg.picture();
    assert!(frame.far_shadows());
    assert_eq!(frame.particles, 0.3);
    assert_eq!(frame.glass, 0.6);
    assert_eq!(game.settings.blur(), f64::from(0.4_f32));
    game.apply_command(UiCommand::ResetOptions(OptionsTab::Graphics));
    let restored = game.render_cfg.picture();
    assert_eq!((restored.effects, restored.particles), (0.45, 0.3));
    assert_eq!(restored.bloom, original.bloom);
    assert_eq!(restored.sharpen, original.sharpen);
    assert_eq!(game.camera.mode, CamMode::Chest);
}

#[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
#[test]
fn music_fader_is_the_second_audio_row_and_survives_relaunch() {
    use crate::options::Control;
    let mut game = paused_run();
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Audio));
    let old = game.settings.volumes.to_mix(false);
    press(&mut game, |a| a.down = true);
    let music = game.options_tab.options()[game.options_focus];
    assert_eq!(music.label(), "Music");
    let value = |s: &UserSettings| {
        let Control::Slider(slider) = music.control(s, None) else {
            panic!("Expected the Music slider")
        };
        slider.text()
    };
    assert_eq!(value(&game.settings), "100%");
    game.settings_dirty = false;
    press(&mut game, |a| a.left = true);
    assert!(game.settings_dirty);
    assert_eq!(game.settings.volumes.to_mix(false), old);
    let storage = MemoryStorage::default();
    game.flush_settings(&storage);
    assert_eq!(value(&UserSettings::load(&storage)), "95%");
    press(&mut game, |a| a.right = true);
    assert_eq!(value(&game.settings), "100%");
    for _ in 0..21 {
        press(&mut game, |a| a.left = true);
    }
    game.flush_settings(&storage);
    let muted = UserSettings::load(&storage);
    assert_eq!(muted.volumes.music, 0.);
    assert_eq!(muted.volumes.to_mix(false), old);
    game.apply_command(UiCommand::ResetOptions(OptionsTab::Audio));
    assert_eq!(value(&game.settings), "100%");
}
