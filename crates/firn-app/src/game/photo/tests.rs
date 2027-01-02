use super::*;
use crate::controls::PhotoInput;
use crate::replay::director::skier_chest_world;
use Command::*;

fn carve() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    settings.run.weather_index = 2;
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.drop_in_sync().unwrap();
    game.start_recording().unwrap();
    for i in 0..260 {
        let steer = if i < 220 { 0. } else { 0.72 };
        let input = InputFrame::from_axes(steer, 0.1, 0.9, 0., Buttons::default());
        game.step_frame(1. / 60., input, DVec2::ZERO, MenuActions::default());
        let marks = game.ride.marks();
        game.record_live_marks(&marks);
        game.ride.take_replay_marks();
        game.take_pending_spray();
    }
    game.apply_command(UiCommand::Pause);
    assert!(game.replay_buffer.spray_count() > 0);
    assert!(game.replay_buffer.mark_count() > 0);
    assert!(game.ride.weather(game.last_snapshot.time).snow > 0.);
    game
}

fn idle(game: &mut GameSession) {
    game.step_frame(
        1. / 60.,
        Default::default(),
        DVec2::ZERO,
        Default::default(),
    );
}

fn view(v: View) -> (DVec3, DVec3, f64, f64, crate::camera::Shot) {
    (v.eye, v.direction, v.roll, v.fov, v.shot)
}

#[test]
fn spot_tracks_a_world_point_and_manual_holds_forward_metres() {
    use std::sync::mpsc::{TryRecvError, channel};
    let mut game = carve();
    let original = view(game.view());
    game.frame_photo(Open);
    game.frame_photo(Spot([0.25, 0.75]));
    let photo = game.photo.as_mut().unwrap();
    let camera = &mut photo.camera.view;
    camera.direction = DVec3::Z;
    camera.shot.bend = 0.7;
    camera.roll = 0.5;
    let point = camera.eye + DVec3::new(3., 0., 4.);
    let (tx, rx) = channel();
    assert_eq!(
        photo.focus.resolve(|uv| {
            assert_eq!(uv, [0.25, 0.75]);
            rx
        }),
        Err(TryRecvError::Empty)
    );
    camera.eye.z += 1.;
    tx.send(Some(point)).unwrap();
    photo
        .focus
        .resolve(|_| panic!("duplicate reading"))
        .unwrap();
    assert_eq!(photo.view().shot.focus.distance, 3.);
    assert!(photo.view().shot.focus.peaking);
    game.frame_photo(Distance(7.5));
    game.frame_photo(Aperture(0));
    game.frame_photo(Hide);
    game.photo.as_mut().unwrap().camera.view.eye.z += 2.;
    let lens = game.view().shot.focus;
    assert_eq!((lens.distance, lens.aperture), (7.5, 1.4));
    assert!(!lens.peaking);
    game.frame_photo(Hide);
    assert!(game.view().shot.focus.peaking);
    game.frame_photo(FocusTools);
    assert_eq!(game.view().shot.focus, lens);
    game.apply_command(UiCommand::Back);
    assert_eq!(view(game.view()), original);
}

#[test]
fn focus_ring_covers_the_near_plane_to_infinity_and_cancels_stale_picks() {
    let mut controls = focus::Controls::default();
    let (old, rx) = std::sync::mpsc::channel();
    controls.spot([0.5; 2]);
    assert!(controls.resolve(|_| rx).is_err());
    controls.spot([0.8, 0.2]);
    assert!(old.send(Some(DVec3::ZERO)).is_err());
    controls
        .resolve(|_| {
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(None).unwrap();
            rx
        })
        .unwrap();
    assert_eq!(controls.plane, Plane::Spot(None));
    for depth in [0.06, 0.4, 2., 37., 240., 1500., FAR] {
        let t = Plane::fraction(depth);
        assert!((0. ..=1.).contains(&t));
        assert!((Plane::metres(t) / depth - 1.).abs() < 1e-6);
    }
}

fn photograph(game: &mut GameSession) {
    let underlying = game.screen;
    let settings = game.settings.clone();
    let displayed = game.last_snapshot.clone();
    let live = game.ride.snapshot().clone();
    let sim = game.ride.sim().unwrap();
    let snow = sim.tiles.clone();
    let spray = sim.spray.clone();
    let replay_snow = game.replay.tiles.clone();
    let replay_time = |g: &GameSession| g.replay.player.as_ref().map(|p| p.replay_time());
    let at = replay_time(game);
    let recorded = game.replay_buffer.record_time();
    let source = game.view();
    let focus = game.focus();
    let camera = game.camera.mode;
    let pause_focus = game.menus.pause_focus;
    let held = InputFrame::from_axes(1., -1., 0.9, 0., Buttons::default());
    game.step_frame(
        0.05,
        held,
        DVec2::X,
        MenuActions {
            photo: PhotoInput {
                open: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    assert!(game.photo.is_some());
    assert!(game.holds_detail() && game.holds_skiers());
    assert!(!game.wants_active_haptics() && game.wants_paused_audio());
    // The same sticks that were scrubbing or navigating must not move the eye.
    game.step_frame(0.05, held, DVec2::X, Default::default());
    assert_eq!(game.view().eye, source.eye);
    assert_eq!(game.view().direction, source.direction);
    assert_eq!(game.view().fov, source.fov);
    assert_eq!(game.view().shot.shutter, 0.);
    idle(game);
    // Try input that would otherwise restart, seek or change the replay.
    for _ in 0..240 {
        game.step_frame(
            1. / 60.,
            held,
            DVec2::new(0.7, -0.45),
            MenuActions {
                tab_next: true,
                left: true,
                slow_mo: true,
                replay_view: true,
                photo: PhotoInput {
                    lens: -1,
                    roll: 1,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    assert_ne!(game.view().eye, source.eye);
    assert_eq!(game.view().fov, FOV[0]);
    assert_ne!(game.view().roll, source.roll);
    assert!(game.view().direction.is_normalized());
    game.apply_command(UiCommand::Photo(Grid));
    game.apply_command(UiCommand::Photo(Hide));
    game.apply_command(UiCommand::Photo(Save));
    let p = game.photo.as_ref().unwrap();
    assert!(p.hidden && p.grid && p.shutter);
    for blocked in [
        UiCommand::Resume,
        UiCommand::RestartRun,
        UiCommand::ExitReplay,
        UiCommand::ReplayScrub(0.),
    ] {
        game.apply_command(blocked);
    }
    assert_eq!(game.ride.snapshot(), &live);
    assert_eq!(game.last_snapshot, displayed);
    assert_eq!(game.ride.sim().unwrap().tiles, snow);
    assert_eq!(game.ride.sim().unwrap().spray, spray);
    assert_eq!(game.replay.tiles, replay_snow);
    assert_eq!(game.replay_buffer.record_time(), recorded);
    assert_eq!(replay_time(game), at);
    assert_eq!(game.take_pending_spray(), (false, vec![]));
    assert!(game.take_pending_marks().is_empty());
    game.apply_command(UiCommand::Photo(Reset));
    assert_eq!(game.view().eye, source.eye);
    assert_eq!(game.view().fov, source.fov);
    game.apply_command(UiCommand::Back);
    assert!(game.photo.is_none());
    assert_eq!(game.screen, underlying);
    assert_eq!(game.settings, settings);
    assert_eq!(game.camera.mode, camera);
    assert_eq!(game.menus.pause_focus, pause_focus);
    assert_eq!(view(game.view()), view(source));
    assert_eq!(game.focus(), focus);
}

#[test]
fn live_photo_preserves_the_run_spray_and_partial_tick() {
    let mut game = carve();
    let mut control = carve();
    assert!(!game.ride.sim().unwrap().spray.parcels.is_empty());
    assert!(!game.ride.sim().unwrap().tiles.is_empty());
    game.menus.pause_focus = 3;
    photograph(&mut game);
    assert!(game.ride.is_recording());
    for g in [&mut game, &mut control] {
        g.apply_command(UiCommand::Resume);
        idle(g);
    }
    assert_eq!(game.ride.snapshot(), control.ride.snapshot());
    assert_eq!(game.last_snapshot, control.last_snapshot);
    assert_eq!(view(game.view()), view(control.view()));
}

#[test]
fn photos_preserve_the_selected_replay_sample_view_speed_and_snow() {
    let mut g = carve();
    g.enter_replay();
    g.apply_command(UiCommand::ReplayToggleSlowMo);
    g.apply_command(UiCommand::ReplayNextView);
    let end = g.replay.player.as_ref().unwrap().clip().end_time();
    g.apply_command(UiCommand::ReplayScrub(end - 0.2));
    assert!(!g.take_pending_spray().1.is_empty());
    assert!(!g.take_pending_marks().is_empty());
    assert!(!g.replay.tiles.as_ref().unwrap().is_empty());
    photograph(&mut g);
    assert!(g.replay.camera.is_some());
    assert!(g.replay.player.as_ref().unwrap().manual_slow_motion());
    assert!(g.replay.player.as_ref().unwrap().is_paused());
    g.apply_command(UiCommand::ReplayToggleOrbit);
    idle(&mut g);
    photograph(&mut g);
    assert!(g.replay.player.as_ref().unwrap().is_free_orbit());
    g.apply_command(UiCommand::ReplayTogglePause);
    idle(&mut g);
    g.take_pending_marks();
    g.take_pending_spray();
    photograph(&mut g);
    let before = g.last_snapshot.time;
    idle(&mut g);
    assert!(g.last_snapshot.time > before);
    g.apply_command(UiCommand::ExitReplay);
    assert_eq!(g.screen, Screen::Pause);
}

#[test]
fn orbit_keeps_the_skier_centred_and_fine_slows_every_axis() {
    let mut g = carve();
    let chest = skier_chest_world(&g.last_snapshot);
    g.apply_command(UiCommand::Photo(Open));
    g.apply_command(UiCommand::Photo(Orbit));
    let start = g.view();
    let nudge = |g: &mut GameSession| {
        let p = PhotoInput {
            lens: 1,
            roll: -1,
            ..Default::default()
        };
        g.step_frame(
            0.05,
            Default::default(),
            DVec2::X,
            MenuActions {
                photo: p,
                ..Default::default()
            },
        );
    };
    nudge(&mut g);
    let normal = g.view();
    g.apply_command(UiCommand::Photo(Reset));
    g.apply_command(UiCommand::Photo(Orbit));
    g.apply_command(UiCommand::Photo(Fine));
    nudge(&mut g);
    let fine = g.view();
    let shorter = |a: f64, b: f64| assert!(a > 0. && a < b * 0.2, "{a} vs {b}");
    shorter(fine.eye.distance(start.eye), normal.eye.distance(start.eye));
    shorter(fine.fov - start.fov, normal.fov - start.fov);
    shorter(start.roll - fine.roll, start.roll - normal.roll);
    g.apply_command(UiCommand::Photo(Fine));
    for _ in 0..300 {
        g.step_frame(
            1. / 60.,
            Default::default(),
            DVec2::new(1., -0.25),
            Default::default(),
        );
        let v = g.view();
        let (u, w) = v.project_uv(chest, 1.6).unwrap();
        assert!((u - 0.5).abs().max((w - 0.5).abs()) < 1e-5);
        assert!(v.eye.y > g.ride.hill.height(v.eye.x, v.eye.z));
    }
    let turned = view(g.view());
    g.apply_command(UiCommand::Photo(Orbit));
    assert_eq!(view(g.view()), turned);
}

#[test]
fn sample_steps_work_in_free_orbit_and_stop_at_both_ends() {
    let mut g = carve();
    g.enter_replay();
    g.apply_command(UiCommand::ReplayToggleOrbit);
    let step = |g: &mut GameSession, frame_step| {
        g.step_frame(
            0.05,
            Default::default(),
            DVec2::ZERO,
            MenuActions {
                frame_step,
                ..Default::default()
            },
        );
        let p = g.replay.player.as_ref().unwrap();
        assert!(p.is_paused() && p.is_free_orbit());
        p.replay_time()
    };
    let clip = g.replay.player.as_ref().unwrap().clip().clone();
    assert_eq!(step(&mut g, -1), clip.start_time());
    assert_eq!(step(&mut g, 1), clip.snapshots[1].record_time);
    g.apply_command(UiCommand::ReplayScrub(clip.end_time() - 1e-6));
    assert_eq!(step(&mut g, 1), clip.end_time());
    assert_eq!(step(&mut g, 1), clip.end_time());
    assert_eq!(
        step(&mut g, -1),
        clip.snapshots[clip.snapshots.len() - 2].record_time
    );
}

fn paused_replay() -> GameSession {
    let mut g = carve();
    g.enter_replay();
    let end = g.replay.player.as_ref().unwrap().clip().end_time();
    g.apply_command(UiCommand::ReplayScrub(end - 0.3));
    g.take_pending_marks();
    g.take_pending_spray();
    g
}

#[test]
fn camera_handoff_keeps_the_panned_replay_orbit_until_explicitly_reframed() {
    let mut g = paused_replay();
    g.apply_command(UiCommand::ReplayToggleOrbit);
    for _ in 0..6 {
        let pan = InputFrame::from_axes(0.8, 0.3, 0., 0., Buttons::default());
        g.step_frame(1. / 60., pan, DVec2::ZERO, Default::default());
    }
    let frame = g.replay.frame.as_ref().unwrap();
    let at = frame.replay_time;
    let source = g.view();
    let target = source.eye + source.direction * f64::from(frame.focus_distance);
    let chest = skier_chest_world(&g.last_snapshot);
    assert!(target.distance(chest) > 0.1);
    let aimed = |v: View, point: DVec3| {
        assert!(v.direction.dot((point - v.eye).normalize()) > 0.99999);
    };
    g.apply_command(UiCommand::Photo(Open));
    for _ in 0..2 {
        assert!(g.photo.as_ref().unwrap().camera.orbit);
        assert_eq!(g.view().eye, source.eye);
        assert_eq!(g.view().direction, source.direction);
        g.step_frame(0.05, Default::default(), DVec2::X, Default::default());
        assert_ne!(g.view().eye, source.eye);
        aimed(g.view(), target);
        g.apply_command(UiCommand::Photo(Orbit));
        g.apply_command(UiCommand::Photo(Orbit));
        aimed(g.view(), chest);
        g.apply_command(UiCommand::Photo(Reset));
    }
    g.apply_command(UiCommand::Back);
    idle(&mut g);
    let p = g.replay.player.as_ref().unwrap();
    assert!(p.is_paused() && p.is_free_orbit());
    assert_eq!(p.replay_time(), at);
    assert_eq!(view(g.view()), view(source));
}

#[test]
fn replay_photo_shortcut_returns_to_the_same_instant_with_transport_visible() {
    let mut g = carve();
    g.enter_replay();
    for _ in 0..180 {
        idle(&mut g);
    }
    assert_eq!(g.replay.playback.opacity(false), 0.);
    let at = g.replay.player.as_ref().unwrap().replay_time();
    let toggle = MenuActions {
        photo: PhotoInput {
            open: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g.step_frame(0.05, Default::default(), DVec2::ZERO, toggle);
    assert!(g.photo.is_some());
    idle(&mut g);
    g.step_frame(0.05, Default::default(), DVec2::ZERO, toggle);
    assert!(g.photo.is_none());
    let p = g.replay.player.as_ref().unwrap();
    assert!(!p.is_paused());
    assert_eq!(p.replay_time(), at);
    assert_eq!(g.replay.playback.opacity(false), 1.);
    idle(&mut g);
    assert!(g.replay.player.as_ref().unwrap().replay_time() > at);
}

#[test]
fn camera_handoff_to_orbit_and_back_retains_the_held_director_shot() {
    let mut g = carve();
    g.enter_replay();
    for _ in 0..90 {
        idle(&mut g);
    }
    g.apply_command(UiCommand::ReplayTogglePause);
    idle(&mut g);
    let original = g.view();
    g.apply_command(UiCommand::ReplayToggleOrbit);
    g.step_frame(0.05, Default::default(), DVec2::X, Default::default());
    assert_ne!(g.view().eye, original.eye);
    g.apply_command(UiCommand::ReplayToggleOrbit);
    idle(&mut g);
    assert_eq!(view(g.view()), view(original));
}

#[test]
fn camera_handoff_to_photo_uses_the_just_clicked_view_or_shot() {
    let mut g = paused_replay();
    for command in [
        UiCommand::ReplayNextView,
        UiCommand::ReplayToggleOrbit,
        UiCommand::ReplayPrevShot,
        UiCommand::ReplayNextShot,
        UiCommand::ReplayToggleOrbit,
    ] {
        g.apply_command(command);
        let at = g.replay.player.as_ref().unwrap().replay_time();
        g.apply_command(UiCommand::Photo(Open));
        let photo = g.view();
        let pose = g.last_snapshot.clone();
        g.apply_command(UiCommand::Back);
        idle(&mut g);
        assert_eq!(g.replay.frame.as_ref().unwrap().replay_time, at);
        assert_eq!(pose, g.last_snapshot);
        assert_eq!(photo.eye, g.view().eye);
        assert_eq!(photo.direction, g.view().direction);
        assert_eq!(photo.fov, g.view().fov);
    }
}

#[test]
fn camera_handoff_starts_orbit_at_the_displayed_chase_lens() {
    let mut g = paused_replay();
    for _ in 0..2 {
        g.apply_command(UiCommand::ReplayNextView);
        idle(&mut g);
    }
    assert_eq!(g.replay.camera.as_ref().unwrap().mode, CamMode::Chase);
    let chase = g.view();
    g.apply_command(UiCommand::ReplayToggleOrbit);
    idle(&mut g);
    let orbit = g.view();
    assert!(
        chase.eye.distance(orbit.eye) < 1e-4,
        "{:?} -> {:?}",
        chase.eye,
        orbit.eye
    );
    assert!((chase.fov - orbit.fov).abs() < 1e-4);
    let chest = skier_chest_world(&g.last_snapshot);
    assert!(orbit.direction.dot((chest - orbit.eye).normalize()) > 0.99999);
    g.apply_command(UiCommand::ReplayToggleOrbit);
    idle(&mut g);
    assert_eq!(view(g.view()), view(chase));
}

#[test]
fn camera_handoff_never_reseeds_snow_on_a_still_frame() {
    let mut g = paused_replay();
    for _ in 0..2 {
        g.apply_command(UiCommand::ReplayToggleOrbit);
        idle(&mut g);
        let (clear, spray) = g.take_pending_spray();
        assert!(
            !clear && spray.is_empty(),
            "reloaded {} parcels",
            spray.len()
        );
        assert!(g.take_pending_marks().is_empty());
    }
}

#[test]
fn replay_orbit_pans_zooms_and_recenters_on_the_same_frozen_sample() {
    let mut g = paused_replay();
    g.apply_command(UiCommand::ReplayToggleOrbit);
    let frame = g.last_snapshot.clone();
    let at = g.replay.player.as_ref().unwrap().replay_time();
    let chest = skier_chest_world(&frame);
    let step = |g: &mut GameSession, x, y, zoom: f64, actions| {
        g.step_frame(
            1. / 60.,
            InputFrame::from_axes(x, y, zoom.max(0.), (-zoom).max(0.), Buttons::default()),
            DVec2::ZERO,
            actions,
        );
        let p = g.replay.player.as_ref().unwrap();
        assert!(p.is_free_orbit() && p.is_paused());
        assert_eq!(p.replay_time(), at);
        assert_eq!(g.last_snapshot, frame);
        assert!(g.take_pending_marks().is_empty());
        let (reset, spray) = g.take_pending_spray();
        assert!(!reset && spray.is_empty());
    };
    for _ in 0..45 {
        g.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::Y,
            MenuActions::default(),
        );
    }
    let original = g.view();
    for _ in 0..19 {
        step(
            &mut g,
            1.,
            0.25,
            0.,
            MenuActions {
                right: true,
                ..Default::default()
            },
        );
    }
    let shifted = g.view();
    assert!(shifted.eye.distance(original.eye) > 0.1);
    assert!(shifted.direction.distance(original.direction) < 1e-6);
    assert!(shifted.direction.dot((chest - shifted.eye).normalize()) < 0.999);
    step(
        &mut g,
        0.,
        0.,
        0.,
        MenuActions {
            pause: true,
            photo: PhotoInput {
                reset: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let centered = g.view();
    assert!(centered.direction.dot((chest - centered.eye).normalize()) > 0.99999);
    // Space also sends confirm. In orbit it should only zoom.
    for i in 0..150 {
        step(
            &mut g,
            0.,
            0.,
            1.,
            MenuActions {
                confirm: i == 0,
                ..Default::default()
            },
        );
    }
    assert!(g.view().eye.distance(chest) < 1.);
    for _ in 0..260 {
        step(&mut g, 0., 0., -1., Default::default());
    }
    assert!(g.view().eye.distance(chest) > 100.);
}

#[test]
fn photo_lens_taps_are_fine_and_holds_accelerate() {
    let mut g = carve();
    g.frame_photo(Open);
    let turn = |g: &mut GameSession, lens, dt| {
        g.step_photo(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions {
                photo: PhotoInput {
                    lens,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    };
    for hz in [30, 60, 240] {
        let dt = 1. / f64::from(hz);
        g.frame_photo(Reset);
        g.frame_photo(FocusTools);
        assert_eq!(g.view().shot.focus.aperture, 4.);
        g.step_photo(
            dt,
            Default::default(),
            DVec2::ZERO,
            MenuActions {
                tab_next: true,
                ..Default::default()
            },
        );
        assert_eq!(g.view().shot.focus.aperture, 4.5);
        g.frame_photo(Distance(2.71));
        for _ in 0..hz / 10 {
            turn(&mut g, 1, dt);
        }
        let tap = g.photo.as_ref().unwrap().distance();
        assert!((2.72..2.74).contains(&tap), "{hz} Hz tap reached {tap} m");
        for _ in hz / 10..hz {
            turn(&mut g, 1, dt);
        }
        let held = g.photo.as_ref().unwrap().distance();
        assert!((8.0..11.).contains(&held), "{hz} Hz hold reached {held} m");
        for _ in 0..hz / 10 {
            turn(&mut g, -1, dt);
        }
        assert!((g.photo.as_ref().unwrap().distance() / held - (-0.008f64).exp()).abs() < 1e-5);
        g.frame_photo(FocusTools);
        let fov = g.view().fov;
        for _ in 0..hz / 10 {
            turn(&mut g, -1, dt);
        }
        assert!((fov - g.view().fov - 0.16).abs() < 1e-5);
        turn(&mut g, 0, dt);
    }
}

#[test]
fn photo_lenses_keep_the_composition_and_tilt_around_the_chosen_spot() {
    let mut game = carve();
    game.frame_photo(Open);
    let original = game.view();
    for lens in LensChoice::ALL {
        game.frame_photo(FitLens(lens));
        let view = game.view();
        assert_eq!(
            (view.eye, view.direction),
            (original.eye, original.direction)
        );
        assert!(view.fov >= FOV[0] && view.fov <= FOV[1]);
        if lens == LensChoice::Long {
            assert!((12. / (view.fov.to_radians() * 0.5).tan() - 400.).abs() < 0.001);
        }
    }
    game.frame_photo(FitLens(LensChoice::Tilt));
    let photo = game.photo.as_mut().unwrap();
    let spot = original.eye + original.direction * 10. + DVec3::Y;
    photo.focus.set(Plane::Spot(Some(spot)));
    let tilted = photo.view();
    let (_, y) = tilted.project_uv(spot, 1.7).unwrap();
    let focus = tilted.shot.focus;
    assert!(focus.finish[3].abs() > 0.);
    let depth = focus.distance / (1. + focus.finish[3] * (y - 0.5));
    assert!((depth - photo.distance() as f32).abs() < 1e-4);
    game.frame_photo(Reset);
    assert_eq!(view(game.view()), view(original));
}
