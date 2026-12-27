use super::*;
use crate::settings::{CameraPreset, MemoryStorage};

/// Chosen like a mountain, but there at once.
fn on_the_test_hill() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    GameSession::new_sync(settings, false).unwrap()
}

#[test]
fn going_to_another_mountain_loads_it_and_lets_go_of_the_last() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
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
fn a_place_is_picked_and_only_then_changes_anything() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let press = |game: &mut GameSession, actions| {
        game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, actions);
    };
    let actions = MenuActions::default;
    let last = places::places().len() - 1;
    let up = MenuActions {
        up: true,
        ..actions()
    };
    let confirm = MenuActions {
        confirm: true,
        ..actions()
    };
    let back = MenuActions {
        back: true,
        ..actions()
    };

    // Up from the first is the last, the Test Hill. Going back forgets it.
    game.apply_command(UiCommand::GoPlaces);
    assert_eq!((game.screen, game.places_focus), (Screen::Places, 0));
    let tick = game.last_snapshot.tick;
    press(&mut game, up);
    assert_eq!(game.places_focus, last);
    assert_eq!(game.last_snapshot.tick, tick);
    assert!(game.wants_paused_audio());
    press(&mut game, back);
    assert_eq!(game.screen, Screen::Title);
    assert_eq!(game.settings.place, "firn");

    game.apply_command(UiCommand::GoPlaces);
    assert_eq!(game.places_focus, 0);
    press(&mut game, up);
    press(&mut game, confirm);
    assert_eq!(game.screen, Screen::Overview);
    assert_eq!(game.view().shot.shutter, 0.);
    assert_eq!(game.settings.place, TEST_HILL);
    assert!(game.settings_dirty);
    assert_eq!(game.drop_infos.len(), 1);

    // Back goes up one step at a time, to the place just left.
    press(&mut game, back);
    assert_eq!((game.screen, game.places_focus), (Screen::Places, last));
    game.apply_command(UiCommand::SelectPlace(0));
    press(&mut game, confirm);
    let next = PostLoadTarget::Overview;
    assert_eq!(game.screen, Screen::Loading { next });
    assert_eq!(game.settings.place, "firn");
}

#[test]
fn the_title_run_starts_over_before_the_edge_of_any_map() {
    use firn_sim::test_hill::TestHill;
    let hill = TestHill::default();
    let b = hill.bounds();
    let mut s = Snapshot::default();
    let mid = DVec3::new((b.min_x + b.max_x) * 0.5, 0.0, (b.min_z + b.max_z) * 0.5);
    let mut at = |com: DVec3, velocity: DVec3| {
        (s.com, s.velocity) = (com, velocity);
        menus::leaving(&hill, &s)
    };
    assert!(!at(mid, DVec3::Z * 9.0));
    assert!(at(
        DVec3 {
            z: b.max_z - 9.0,
            ..mid
        },
        DVec3::Z * 9.0
    ));
    assert!(at(
        DVec3 {
            x: b.min_x + 9.0,
            ..mid
        },
        DVec3::X * -9.0
    ));
    // A start near the edge that leads away from it, or along it.
    assert!(!at(
        DVec3 {
            z: b.min_z + 9.0,
            ..mid
        },
        DVec3::Z * 9.0
    ));
    assert!(!at(
        DVec3 {
            x: b.min_x + 9.0,
            ..mid
        },
        DVec3::Z * 9.0
    ));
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

    for _ in 0..300 {
        session.step_frame(1.0 / 60.0, carve, DVec2::ZERO, MenuActions::default());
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

    // Pin via InputFrame, ski on, return via hold RESTART
    session.step_frame(
        1.0 / 60.0,
        InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::SET_PIN),
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(session.ride.pin().is_some());

    // Look-Back & Replay transitions
    session.apply_command(UiCommand::EnterLookBack);
    assert_eq!(session.screen, Screen::LookBack);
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

    session.apply_command(UiCommand::ExitReplay);
    assert_eq!(session.screen, Screen::Skiing);

    // Settings persistence check
    let store = MemoryStorage::default();
    session.settings.fov = 65.0;
    session.settings_dirty = true;
    session.flush_settings(&store);
    assert_eq!(UserSettings::load(&store).fov, 65.0);
}

#[test]
fn playback_survives_settings_refresh_and_presents_the_final_tick() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording();
    let input = InputFrame::from_axes(0.45, 0.1, 0.8, 0.0, Buttons::POLE_PUSH);
    for _ in 0..5 {
        game.step_frame(0.02, input, DVec2::ZERO, MenuActions::default());
    }
    let expected = game.ride.snapshot().clone();
    let recording = game.ride.stop_recording().unwrap();
    let data = ron::to_string(&recording).unwrap();
    game.start_playback(ron::from_str(&data).unwrap()).unwrap();
    while game.ride.is_playing_back() {
        game.sync_settings_to_subsystems();
        game.step_frame(
            0.033,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    assert_eq!(game.ride.snapshot().pelvis, expected.pelvis);
    assert_eq!(game.ride.snapshot(), &expected);
    assert_eq!(game.last_snapshot.pelvis, expected.pelvis);
}

#[test]
fn cinematic_sampling_and_event_times_are_independent_of_redraws() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..5 {
        game.step_frame(
            0.05,
            InputFrame {
                buttons: Buttons::POLE_PUSH,
                ..Default::default()
            },
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    let clip = game.replay_buffer.freeze_clip();
    assert_eq!(clip.snapshots.len(), 31);
    let pushes: Vec<_> = clip
        .events
        .iter()
        .filter(|e| e.event == SimEvent::PolePush)
        .collect();
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].record_time, 0.001);
}

#[test]
fn look_back_and_pause_do_not_repeat_pole_push() {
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
    game.apply_command(UiCommand::EnterLookBack);
    for (action, then) in [
        (MenuActions::default(), Screen::LookBack),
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
    game.apply_command(UiCommand::RestartRun);
    assert!(game.replay_player.is_none() && game.last_replay_frame.is_none());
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
fn restart_ring_stays_empty_after_one_restart_until_release() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let hold = InputFrame {
        buttons: Buttons::RESTART,
        ..Default::default()
    };
    for _ in 0..12 {
        game.step_frame(0.05, hold, DVec2::ZERO, MenuActions::default());
    }
    assert_eq!(game.restart_hold_progress, 0.0);
    game.step_frame(
        0.05,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    game.step_frame(0.05, hold, DVec2::ZERO, MenuActions::default());
    assert!(game.restart_hold_progress > 0.0);
}

#[test]
fn recorded_run_survives_a_tuning_change() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording();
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
fn held_menu_confirm_does_not_push_poles_after_drop() {
    let mut game = on_the_test_hill();
    game.apply_command(UiCommand::GoOverview);
    let enter = InputFrame {
        buttons: Buttons::POLE_PUSH,
        ..Default::default()
    };
    game.step_frame(
        0.01,
        enter,
        DVec2::ZERO,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    game.step_frame(0.01, enter, DVec2::ZERO, MenuActions::default());
    assert!(!game.last_snapshot.events.contains(&SimEvent::PolePush));
    game.step_frame(
        0.01,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    game.step_frame(0.01, enter, DVec2::ZERO, MenuActions::default());
    assert!(game.last_snapshot.events.contains(&SimEvent::PolePush));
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
fn settings_edit_by_pad_and_apply_a_picked_camera() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    press(&mut game, |a| a.pause = true);
    game.apply_command(UiCommand::OpenSettings);
    press(&mut game, |a| a.tab_next = true);
    assert_eq!(game.options_tab, OptionsTab::Controls);
    let row = |id| {
        OptionsTab::Controls
            .options()
            .iter()
            .position(|&o| o == id)
            .unwrap()
    };
    for _ in 0..row(OptionId::InvertLookX) {
        press(&mut game, |a| a.down = true);
    }
    press(&mut game, |a| a.confirm = true);
    assert!(game.settings.invert_look_x);

    // An unrelated option keeps the camera chosen while skiing.
    game.camera
        .set_mode(CamMode::from_preset(CameraPreset::Ski));
    press(&mut game, |a| a.right = true);
    assert_eq!(game.camera.mode, CamMode::from_preset(CameraPreset::Ski));
    game.settings.camera = CameraPreset::First;
    game.apply_command(UiCommand::OptionChanged(OptionId::Camera));
    assert_eq!(game.camera.mode, CamMode::from_preset(CameraPreset::First));
}

/// One frame with a single menu action.
fn press(game: &mut GameSession, set: impl Fn(&mut MenuActions)) {
    let mut actions = MenuActions::default();
    set(&mut actions);
    game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, actions);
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
fn feedback_stops_when_leaving_a_run_for_the_menus_or_scout() {
    let mut game = on_the_test_hill();
    game.apply_command(UiCommand::DropTestHill);
    assert!(game.wants_active_haptics() && !game.wants_paused_audio());
    press(&mut game, |a| a.pause = true);
    for cmd in [
        UiCommand::None,
        UiCommand::GoOverview,
        UiCommand::OpenSettings,
        UiCommand::Back,
        UiCommand::ScoutDrop,
    ] {
        game.apply_command(cmd);
        assert!(!game.wants_active_haptics(), "{:?}", game.screen);
        assert!(game.wants_paused_audio(), "{:?}", game.screen);
    }
    assert!(game.scout_from_overview);
}

#[test]
fn dialog_defaults_to_cancel_and_takes_all_input() {
    let mut game = paused_run();
    let last = game.pause_items().len() - 1;
    press(&mut game, |a| a.up = true);
    assert_eq!(game.pause_focus, last);
    press(&mut game, |a| a.confirm = true);
    assert_eq!(game.confirm, Some(Confirm::Leave));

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
fn quitting_to_title_starts_a_fresh_attract_run() {
    let mut game = paused_run();
    game.apply_command(UiCommand::Ask(Confirm::QuitToTitle));
    let yes = Confirm::QuitToTitle.choices().len() - 1;
    game.apply_command(UiCommand::ChooseConfirm(yes));
    assert_eq!((game.screen, game.confirm), (Screen::Title, None));
    let spawn = game.ride.spawn();
    let start = game.last_snapshot.com;
    assert!((start.x - spawn.x).hypot(start.z - spawn.z) < 1.0);
    let tick = game.ride.snapshot().tick;
    press(&mut game, |_| {});
    assert_ne!(game.ride.snapshot().tick, tick, "the title scene is frozen");
    press(&mut game, |a| a.confirm = true);
    assert_eq!(game.screen, Screen::Skiing, "the first entry drops in");
}

#[test]
fn removing_the_pin_forgets_it_without_growing_the_pause_menu() {
    let mut game = paused_run();
    let plain = game.pause_items().len();
    assert!(plain <= 8);
    game.apply_command(UiCommand::Resume);
    let pin = InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::SET_PIN);
    game.step_frame(0.02, pin, DVec2::ZERO, MenuActions::default());
    press(&mut game, |a| a.pause = true);
    assert_eq!(game.pause_items().len(), plain);
    assert_eq!(game.pause_items()[1].label, "RESTART FROM PIN");
    press(&mut game, |a| a.action_y = true);
    assert!(game.ride.pin().is_none() && game.settings.pins.is_empty());
    assert_eq!(game.pause_items()[1].label, "RESTART RUN");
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
fn resetting_one_tab_leaves_the_others() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.settings.fov = 80.0;
    game.settings.volumes.wind = 0.1;
    game.apply_command(UiCommand::ResetOptions(OptionsTab::Audio));
    assert_eq!(game.settings.volumes, Default::default());
    assert_eq!(game.settings.fov, 80.0);
}

#[test]
fn loading_ignores_stale_navigation_but_allows_quit() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let loading = Screen::Loading {
        next: PostLoadTarget::DropIn,
    };
    game.screen = loading;
    game.apply_command(UiCommand::DropTestHill);
    assert_eq!(game.screen, loading);
    game.apply_command(UiCommand::Quit);
    assert!(game.quit_requested);
}

#[test]
fn one_tick_clip_reaches_the_last_event() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let input = InputFrame {
        buttons: Buttons::POLE_PUSH,
        ..Default::default()
    };
    game.step_frame(0.001, input, DVec2::ZERO, MenuActions::default());
    game.enter_replay();
    let clip = game.replay_player.as_ref().unwrap().clip();
    assert_eq!(clip.end_time(), 0.001);
    assert_eq!(clip.snapshots.last().unwrap().snapshot.tick, 1);
    assert!(
        clip.events
            .iter()
            .any(|e| e.record_time == clip.end_time() && e.event == SimEvent::PolePush)
    );
}

#[test]
fn leaving_a_run_stops_recording_before_attract_mode() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording();
    game.step_frame(
        0.02,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    game.apply_command(UiCommand::GoOverview);
    game.apply_command(UiCommand::Back);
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
fn failed_world_does_not_turn_a_mountain_drop_into_test_hill() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.load_error = Some("failed to load".to_string());
    game.apply_command(UiCommand::DropIn);
    assert_eq!(
        game.screen,
        Screen::Loading {
            next: PostLoadTarget::DropIn
        }
    );
    assert!(game.load_error().is_some());
    game.apply_command(UiCommand::Quit);
    game.step_frame(
        0.016,
        Default::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(game.loader.is_none());
}

#[test]
fn leaving_replay_restores_the_live_view_immediately() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..5 {
        game.step_frame(
            0.02,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    let eye = game.last_view.eye;
    game.enter_replay();
    assert_ne!(game.last_view.eye, eye);
    game.apply_command(UiCommand::Back);
    assert_eq!(game.last_view.eye, eye);
    assert!(game.replay_player.is_none());
}

#[test]
fn scout_can_ascend_then_back_out_without_dropping() {
    let mut game = on_the_test_hill();
    game.apply_command(UiCommand::GoOverview);
    game.apply_command(UiCommand::ScoutDrop);
    let rise = InputFrame {
        go: u16::MAX,
        ..Default::default()
    };
    game.step_frame(
        0.02,
        rise,
        DVec2::ZERO,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(game.scout_from_overview);
    game.step_frame(
        0.02,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    assert_eq!(game.screen, Screen::Overview);
    assert_ne!(game.camera.mode, CamMode::Scout);
}

#[test]
fn playback_rebuilds_test_hill_profiles_with_recorded_snow() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    for (_, k) in &mut game.snow_tune.stiffness {
        *k *= 0.6;
    }
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording();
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
    game.snow_tune = SnowTuning::default();
    game.apply_command(UiCommand::DropTestHill);
    game.start_playback(tape).unwrap();
    while game.ride.is_playing_back() {
        game.step_frame(
            0.05,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    assert_eq!(end.pelvis, game.ride.snapshot().pelvis);
    assert_eq!(&end, game.ride.snapshot());
}

#[test]
fn recording_and_playback_begin_clean_runs_even_from_replay() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let tick = |game: &mut GameSession| {
        game.step_frame(
            0.02,
            Default::default(),
            DVec2::ZERO,
            MenuActions::default(),
        )
    };
    tick(&mut game);
    game.enter_replay();
    game.start_recording();
    assert_eq!(game.screen, Screen::Skiing);
    assert!(game.replay_player.is_none());
    let clip = game.replay_buffer.freeze_clip();
    assert_eq!(clip.start_time(), clip.end_time());
    tick(&mut game);
    let tape = game.ride.stop_recording().unwrap();
    game.enter_replay();
    game.start_playback(tape).unwrap();
    assert_eq!(game.screen, Screen::Skiing);
    assert!(game.replay_player.is_none());
    assert_eq!(game.trail.points().len(), 1);
    let clip = game.replay_buffer.freeze_clip();
    assert_eq!(clip.start_time(), clip.end_time());
    tick(&mut game);
    assert_eq!(game.last_snapshot.tick, 20);
}

#[test]
fn space_zooms_without_toggling_overlay_or_pausing_free_orbit() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.step_frame(
        0.03,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let zoom = InputFrame {
        go: u16::MAX,
        ..Default::default()
    };
    let space = MenuActions {
        confirm: true,
        ..Default::default()
    };
    game.enter_look_back();
    let mode = game.overlay;
    game.step_frame(0.01, zoom, DVec2::ZERO, space);
    assert_eq!(mode, game.overlay);
    game.enter_replay();
    game.apply_command(UiCommand::ReplayToggleOrbit);
    game.step_frame(0.01, zoom, DVec2::ZERO, space);
    assert!(!game.replay_player.as_ref().unwrap().is_paused());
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
fn conditions_navigation_can_edit_all_custom_fields_then_leave() {
    let mut game = on_the_test_hill();
    game.apply_command(UiCommand::GoOverview);
    game.apply_command(UiCommand::SelectOverviewTab(OverviewTab::Conditions));
    game.apply_command(UiCommand::SelectWeather(4));
    let down = MenuActions {
        down: true,
        ..Default::default()
    };
    for _ in 0..7 {
        game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, down);
        assert_eq!(game.settings.weather_index, 4);
        let before = game.settings.custom_weather;
        for right in [true, false, true] {
            game.step_frame(
                0.01,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions {
                    left: !right,
                    right,
                    ..Default::default()
                },
            );
            if before != game.settings.custom_weather {
                break;
            }
        }
        assert_ne!(before, game.settings.custom_weather);
    }
    game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, down);
    assert_eq!(game.settings.weather_index, 0);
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
fn menu_operations_end_playback_with_the_players_own_pin() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording();
    game.step_frame(
        0.02,
        Default::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let tape = game.ride.stop_recording().unwrap();
    game.step_frame(
        0.02,
        InputFrame {
            buttons: Buttons::SET_PIN,
            ..Default::default()
        },
        DVec2::ZERO,
        MenuActions::default(),
    );
    let pin = game.ride.pin().unwrap();
    for action in [UiCommand::ClearTracks, UiCommand::RestartRun] {
        game.start_playback(tape.clone()).unwrap();
        assert!(game.ride.pin().is_none());
        game.apply_command(action);
        assert_eq!(game.ride.pin(), Some(pin));
        assert!(!game.ride.is_playing_back());
    }
}

#[test]
fn restart_from_replay_cuts_the_camera_to_the_spawn_immediately() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..12 {
        game.step_frame(
            0.02,
            Default::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    game.enter_replay();
    let replay_eye = game.last_view.eye;
    game.apply_command(UiCommand::RestartRun);
    assert_ne!(game.last_view.eye, replay_eye);
    let eye = game.last_view.eye;
    game.step_frame(0.0, Default::default(), DVec2::ZERO, MenuActions::default());
    assert!(game.last_view.eye.distance(eye) < 1e-8);
}

#[test]
fn recording_from_title_uses_the_saved_pin_on_the_first_tick() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let mut pin = game.ride.sim().unwrap().here();
    pin.z += 10.0;
    pin.speed = 0.0;
    game.settings.pins.insert(TEST_HILL.into(), pin);
    game.start_recording();
    assert_eq!(game.ride.pin(), Some(pin));
    assert_eq!(game.ride.stop_recording().unwrap().pin, Some(pin));
}

#[test]
fn ab_swap_after_switching_hills_stays_on_the_current_terrain() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let start = game.ride.spawn();
    let mountain = firn_sim::sim::Spawn {
        x: 1500.0,
        z: 2100.0,
        ..start
    };
    game.restart_with_tuning(("firn".into(), mountain));
    assert_eq!(game.ride.spawn(), start);
    let overlapping = firn_sim::sim::Spawn {
        z: start.z + 30.,
        ..start
    };
    game.restart_with_tuning(("firn".into(), overlapping));
    assert_eq!(game.ride.spawn(), start);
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
fn replay_records_and_plays_back_spray_within_memory_budget() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let mem_before = game.replay_buffer.memory_usage();

    // Carve hard on the Test Hill so skis throw snow spray.
    for i in 0..90 {
        let steer = if (i / 20) % 2 == 0 { 0.65 } else { -0.65 };
        let input = InputFrame::from_axes(steer, 0.1, 0.35, 0.0, Buttons::default());
        game.step_frame(1.0 / 60.0, input, DVec2::ZERO, MenuActions::default());
        // Drain live spray each frame just like the real renderer loop does.
        let (_, _) = game.take_pending_spray();
    }

    let mem_after = game.replay_buffer.memory_usage();
    assert_eq!(
        mem_before, mem_after,
        "recording spray must stay within the pre-allocated ring budget"
    );
    assert!(mem_after.total_bytes <= ReplayConfig::default().hard_memory_cap_bytes);
    assert!(
        game.replay_buffer.spray_count() > 0,
        "expected skiing turns to record spray into ReplayBuffer"
    );

    // Enter replay: initial cut clears stale particles and prepares playback.
    game.enter_replay();
    assert_eq!(game.screen, Screen::Replay);
    let (cleared, mut played) = game.take_pending_spray();
    assert!(cleared, "entering replay must clear prior live particles");

    // Step replay forward and verify recorded spray is emitted back to the renderer.
    for _ in 0..90 {
        game.step_frame(
            1.0 / 60.0,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        let (_, batch) = game.take_pending_spray();
        played.extend(batch);
    }
    assert!(
        !played.is_empty(),
        "replay playback must emit recorded spray parcels"
    );

    // Pausing replay emits zero additional spray; scrubbing backfills with a clear.
    game.apply_command(UiCommand::ReplayTogglePause);
    game.step_frame(
        1.0 / 60.0,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let (paused_clear, paused_items) = game.take_pending_spray();
    assert!(!paused_clear && paused_items.is_empty());

    let clip_end = game.replay_player.as_ref().unwrap().clip().end_time();
    game.apply_command(UiCommand::ReplayScrub(clip_end));
    game.step_frame(
        1.0 / 60.0,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let (scrub_clear, scrub_items) = game.take_pending_spray();
    assert!(scrub_clear, "scrubbing must clear stale spray");
    assert!(
        !scrub_items.is_empty(),
        "scrubbing near end of carving clip must backfill active spray plume"
    );
}

#[test]
fn camera_cut_and_controller_setter_track_state() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    assert!(game.take_camera_cut());
    assert!(!game.take_camera_cut());
    game.apply_command(UiCommand::GoOverview);
    assert!(game.take_camera_cut());
    assert!(!game.take_camera_cut());

    assert_eq!(game.controller_name(), None);
    assert_eq!(game.pad_style(), PadStyle::Xbox);
    game.set_controller(
        Some("DualSense Wireless Controller"),
        PadStyle::from_controller_name("DualSense Wireless Controller"),
    );
    assert_eq!(
        game.controller_name(),
        Some("DualSense Wireless Controller")
    );
    assert_eq!(game.pad_style(), PadStyle::PlayStation);
    game.set_controller(None, PadStyle::Xbox);
    assert_eq!(game.controller_name(), None);
    assert_eq!(game.pad_style(), PadStyle::Xbox);
}

/// How far a run turned about the vertical, in degrees.
#[derive(Debug, Default)]
struct Turned {
    /// Most the skis pointed away from the direction of travel.
    skid: f64,
    /// Full circles the skis made relative to the direction of travel.
    spins: f64,
    /// Most the chest was turned from the skis.
    twist: f64,
    /// Seconds with the skis more than 60 degrees across the path.
    across: f64,
    falls: usize,
}

/// Skis the real mountain from the sixth drop with a scripted stick.
fn turned(game: &mut GameSession, trace: bool, stick: impl Fn(f64) -> [f64; 3]) -> Turned {
    let level = |v: DVec3| DVec3::new(v.x, 0.0, v.z);
    let angle = |a: DVec3, b: DVec3| {
        let (a, b) = (level(a), level(b));
        a.cross(b).y.atan2(a.dot(b)).to_degrees()
    };
    game.settings.drop_index = 5;
    game.begin_drop_in();
    let (mut out, mut last, mut sum) = (Turned::default(), 0.0, 0.0);
    let mut skiing = true;
    for i in 0..15 * 60 {
        let t = f64::from(i) / 60.0;
        let [steer, right, left] = stick(t);
        let input = InputFrame::from_axes(steer, 0.0, right, left, Buttons::default());
        game.step_frame(1.0 / 60.0, input, DVec2::ZERO, MenuActions::default());
        let s = game.ride.snapshot();
        if s.mode != SkierMode::Skiing {
            // Leaving the ground is not a fall.
            let down = s.mode != SkierMode::Airborne;
            out.falls += usize::from(down && skiing);
            skiing &= !down;
            (last, sum) = (0.0, 0.0);
            continue;
        }
        skiing = true;
        let skis = s.boots[0].forward() + s.boots[1].forward();
        let twist = angle(skis, s.upper.forward());
        out.twist = out.twist.max(twist.abs());
        let skid = angle(s.velocity, skis);
        if trace && i % 6 == 0 {
            let k = &game.ride.sim().unwrap().skier;
            let f = &k.control.sense;
            let n = game.ride.hill.surface(s.com.x, s.com.z).normal();
            println!(
                "{t:5.1} v {:4.1} slope {:4.1} fall-line {:6.1} skid {skid:6.1} chest {twist:6.1} lean {:5.1}>{:5.1} edge {:5.1} {:5.1}>{:5.1} x {:5.2} z {:4.2} load {:4.0} {:4.0} contact {:.1} {:.1} deep {:.2} grip {:.2} sink {:.2} {:.2} yaw {:5.2}",
                s.velocity.length(),
                n.y.acos().to_degrees(),
                angle(n, skis),
                f.lean.to_degrees(),
                k.control.lean.to_degrees(),
                f.edge[0].to_degrees(),
                f.edge[1].to_degrees(),
                k.control.edge.to_degrees(),
                f.offset.y,
                f.offset.z,
                k.skis[0].report.load,
                k.skis[1].report.load,
                f.contact[0],
                f.contact[1],
                f.deep,
                f.grip,
                k.skis[0].report.depth_mid,
                k.skis[1].report.depth_mid,
                f.yaw_rate,
            );
        }
        if level(s.velocity).length() < 2.0 {
            continue;
        }
        sum += (skid - last + 540.0).rem_euclid(360.0) - 180.0;
        last = skid;
        out.spins = out.spins.max(sum.abs() / 360.0);
        out.skid = out.skid.max(skid.abs());
        out.across += f64::from(u8::from(skid.abs() > 60.0)) / 60.0;
    }
    out
}

#[test]
#[ignore = "bakes the mountain; run with --ignored"]
fn turning_does_not_spin_the_rider() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    let wave = |size: f64, half: f64| {
        move |t: f64| {
            let side = if (t / half) as i64 % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            [if t < 1.0 { 0.0 } else { side * size }, 0.0, 0.0]
        }
    };
    let hold = |x: f64| move |t: f64| [if t < 1.0 { 0.0 } else { x }, 0.0, 0.0];
    let tap = |x: f64| move |t: f64| [if t % 3.0 > 2.4 { x } else { 0.0 }, 0.0, 0.0];
    let runs: [(&str, Box<dyn Fn(f64) -> [f64; 3]>); 11] = [
        ("no stick", Box::new(hold(0.0))),
        ("hold 0.2", Box::new(hold(0.2))),
        ("hold -0.2", Box::new(hold(-0.2))),
        ("hold 0.5", Box::new(hold(0.5))),
        ("hold -0.5", Box::new(hold(-0.5))),
        ("hold 1", Box::new(hold(1.0))),
        ("hold -1", Box::new(hold(-1.0))),
        ("wave 0.4", Box::new(wave(0.4, 2.0))),
        ("wave 1", Box::new(wave(1.0, 1.5))),
        ("tap 1", Box::new(tap(1.0))),
        ("tap -1", Box::new(tap(-1.0))),
    ];
    let trace = std::env::var("TRACE").unwrap_or_default();
    let mut bad = Vec::new();
    for (name, stick) in runs {
        if !trace.is_empty() && trace != name {
            continue;
        }
        let r = turned(&mut game, trace == name, stick);
        println!(
            "{name:10} skid {:5.0}  spins {:4.1}  across {:4.1} s  chest off skis {:5.0}  falls {}",
            r.skid, r.spins, r.across, r.twist, r.falls
        );
        if r.skid > 60.0 || r.twist > 70.0 || r.falls > 0 {
            bad.push(name);
        }
    }
    assert!(bad.is_empty(), "whips round or falls: {bad:?}");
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

    // Entering replay starts on new snow of its own, at the start of the clip.
    game.enter_replay();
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
    assert!(game.ride.snow().1.cell(end_sample.x, end_sample.z).packed > 0.);
}

/// A body digs in the cells of the game, and a replay has cells of its own.
#[test]
fn a_replay_digs_the_trough_of_a_fallen_body() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let mut at = DVec3::ZERO;
    for i in 0..60 {
        let input = InputFrame::from_axes(0., 0., 0., 0., Buttons::default());
        game.step_frame(1.0 / 60.0, input, DVec2::ZERO, MenuActions::default());
        if i == 0 {
            at = game.last_snapshot.com + DVec3::X * 3.;
        }
        // A hip slides down the hill beside the skis.
        let mark = firn_sim::snow::SkiMark {
            position: at + DVec3::Z * 0.1 * f64::from(i),
            along: DVec3::Z,
            across: DVec3::X,
            half_width: 0.14,
            length: 0.1,
            depth: [0.3; 2],
            ski: firn_sim::snow::BODY,
            ..Default::default()
        };
        game.ride.keep_marks(&[mark]);
        let marks = game.ride.take_replay_marks();
        game.record_live_marks(&marks);
    }
    game.enter_replay();
    let end = game.replay_player.as_ref().unwrap().clip().end_time();
    game.apply_command(UiCommand::ReplayTogglePause);
    game.apply_command(UiCommand::ReplayScrub(end));
    let idle = InputFrame::default();
    game.step_frame(1.0 / 60.0, idle, DVec2::ZERO, MenuActions::default());
    let tiles = game.replay_tiles().unwrap();
    let dug = |x: f64, z: f64| tiles.cell(at.x + x, at.z + z).packed;
    assert!((1..50).all(|i| dug(0., 0.1 * f64::from(i)) == 0.3));
    assert!(dug(0.1, 2.) > 0.2 && dug(-0.1, 2.) > 0.2);
    assert_eq!(dug(0.3, 2.), 0.);
}

#[test]
fn a_replay_shows_the_pole_marks_and_leaves_the_snow_cells_alone() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let mut poles = crate::poles::Poles::default();
    let mut at = DVec3::ZERO;
    for _ in 0..60 {
        let input = InputFrame::from_axes(0., 0., 0., 0., Buttons::default());
        game.step_frame(1.0 / 60.0, input, DVec2::ZERO, MenuActions::default());
        // The left tip drags 3 m beside the skis, the right one is in the air.
        let s = &game.last_snapshot;
        at = s.com + DVec3::X * 3.;
        at.y = game.ride.hill.height(at.x, at.z);
        let tips = [at, at + DVec3::Y];
        let (marks, _) = poles.follow(tips, s.time, &*game.ride.hill);
        game.ride.keep_marks(&marks);
        let marks = game.ride.take_replay_marks();
        game.record_live_marks(&marks);
    }
    game.enter_replay();
    let end = game.replay_player.as_ref().unwrap().clip().end_time();
    game.apply_command(UiCommand::ReplayTogglePause);
    game.apply_command(UiCommand::ReplayScrub(end));
    let idle = InputFrame::default();
    game.step_frame(1.0 / 60.0, idle, DVec2::ZERO, MenuActions::default());
    let marks = game.take_pending_marks();
    let count = |ski| marks.iter().filter(|m| m.ski == ski).count();
    assert!(count(crate::poles::FIRST) > 10, "{}", marks.len());
    assert_eq!(count(crate::poles::FIRST + 1), 0);
    let cell = game.replay_tiles().unwrap().cell(at.x, at.z);
    assert_eq!(cell.packed, 0.);
}

#[test]
fn the_air_is_still_on_a_race_hill_and_nowhere_else() {
    let presets = firn_sim::weather::presets();
    let most = |place: &str| {
        let mut settings = UserSettings::default();
        settings.choose_place(place);
        let winds = (presets.iter()).map(|p| build_setup(&settings, p).wind.length());
        winds.fold(0.0, f64::max)
    };
    assert_eq!(most("clatter"), 0.0);
    assert!(most("firn") > 5.0 && most("park") > 5.0);
}

#[test]
fn places_tabs_filter_and_jump_cleanly() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let press = |game: &mut GameSession, actions| {
        game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, actions);
    };
    let all = places::places();
    game.apply_command(UiCommand::GoPlaces);
    assert_eq!(game.places_tab, PlacesTab::All);

    // Right jumps forward 5 places within the active tab.
    press(
        &mut game,
        MenuActions {
            right: true,
            ..Default::default()
        },
    );
    assert_eq!(game.places_focus, 5);

    // Tab switches to Mountains, then Parks, keeping focus on a matching entry.
    press(
        &mut game,
        MenuActions {
            tab_next: true,
            ..Default::default()
        },
    );
    assert_eq!(game.places_tab, PlacesTab::Mountains);
    assert_eq!(all[game.places_focus].kind, "MOUNTAIN");

    press(
        &mut game,
        MenuActions {
            tab_next: true,
            ..Default::default()
        },
    );
    assert_eq!(game.places_tab, PlacesTab::Parks);
    assert_eq!(all[game.places_focus].kind, "PARK");

    // Stepping up/down stays within the filtered tab.
    let first_park = game.places_focus;
    press(
        &mut game,
        MenuActions {
            down: true,
            ..Default::default()
        },
    );
    assert_ne!(game.places_focus, first_park);
    assert_eq!(all[game.places_focus].kind, "PARK");

    // Choosing a specific drop from the legend carries that drop index into Overview.
    game.apply_command(UiCommand::SelectPlace(0));
    game.apply_command(UiCommand::ChoosePlaceDrop(2));
    assert_eq!(game.settings.place, "firn");
    assert_eq!(game.settings.drop_index, 2);
}

#[test]
fn gear_access_and_size_follow_the_next_drop() {
    use crate::progression::Mode;
    use firn_sim::skier::SkierSize;
    let mut game = on_the_test_hill();
    game.settings.progress.mode = Mode::Earn;
    game.overview_tab = OverviewTab::GearAndLight;
    game.apply_command(UiCommand::SelectSki(SkiPreset::Compact));
    game.apply_command(UiCommand::SelectSki(SkiPreset::Float));
    assert_eq!(game.settings.ski, SkiPreset::Compact);
    game.step_overview(
        0.016,
        DVec2::ZERO,
        MenuActions {
            right: true,
            ..Default::default()
        },
    );
    assert_eq!(game.settings.ski, SkiPreset::Carver);
    game.settings.progress.clean_landing();
    game.settings.progress.clean_landing();
    game.step_overview(
        0.016,
        DVec2::ZERO,
        MenuActions {
            left: true,
            ..Default::default()
        },
    );
    assert_eq!(game.settings.ski, SkiPreset::Float);
    game.settings.skier_size = SkierSize::Heavy;
    game.begin_drop_in();
    let sim = game.ride.sim().unwrap();
    assert_eq!(sim.setup.ski, SkiPreset::Float);
    assert!((sim.skier.mass() - 102.).abs() < 1e-9);
    game.settings.skier_size = SkierSize::Light;
    game.drop_in_sync().unwrap();
    assert!((game.ride.sim().unwrap().skier.mass() - 72.).abs() < 1e-9);
}
