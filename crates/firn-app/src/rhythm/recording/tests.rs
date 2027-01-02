use super::*;
use crate::{
    controls::{MenuActions, PhotoInput},
    game::{UiCommand, movie::Bookmark, photo::Command, playback::ClipState},
    rhythm::{Chart, Rhythm, Show, Stage, decode::Song, player::LEAD},
    ride::Hill,
};
use firn_sim::input::{Buttons, InputFrame};
use glam::DVec2;

// No player, file, audio device, GPU or window. Feed the same timestamps
// as the presentation clock and tap the marks as the renderer would.
fn run() -> (GameSession, Rhythm) {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let mut frames = vec![[0; 2]; 8_000 * 5];
    frames[2000..2012].fill([24_000; 2]);
    let (mut stage, mut line) = Stage::course(Chart::read(&Song { rate: 8000, frames }), 5.);
    let mut show = Show::default();
    for i in 0..=120 {
        let time = i as f64 / 60. - LEAD;
        stage.advance(&mut line, time, InputFrame::default(), false);
        show.stage(&stage, &line, false);
        show.record(&mut stage.recording);
        stage.ride.marks();
        stage.recording.marks(&stage.ride.take_replay_marks());
    }
    assert!((line.time - 0.5).abs() < 0.002);
    let rhythm = Rhythm {
        stage: Some(Box::new(stage)),
        ..Default::default()
    };
    (game, rhythm)
}

#[test]
fn photo_uses_the_displayed_ridge_and_restores_both_runs() {
    let (mut g, mut r) = run();
    let original = (
        g.ride.ground(),
        g.last_snapshot.clone(),
        g.last_view.eye,
        g.replay_buffer.record_time(),
    );
    let stage = r.stage(&g).unwrap();
    let (ground, snap, camera, clock) = (
        stage.ride.ground(),
        stage.snap.clone(),
        stage.view,
        stage.clock,
    );
    assert_ne!(original.0, ground);
    assert_ne!(original.1.com, snap.com);
    assert!(r.drive(&mut g, InputFrame::default(), true, 0.01));
    g.step_frame(
        0.01,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            photo: PhotoInput {
                open: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    assert_eq!(g.view().eye, camera.eye);
    assert_eq!(g.view().direction, camera.direction);
    assert_eq!(g.view().shot.shutter, 0.);
    assert!(!crate::rhythm::live(&g));
    assert_eq!(g.take_pending_spray(), (false, vec![]));
    g.apply_command(UiCommand::Photo(Command::Orbit));
    let held = InputFrame::from_axes(1., 0., 0., 0., Buttons::default());
    for _ in 0..12 {
        assert!(!r.drive(&mut g, held, false, 0.05));
        g.step_frame(0.05, held, DVec2::X, MenuActions::default());
        r.frame(&mut g, true, true);
    }
    assert_ne!(g.view().eye, camera.eye);
    g.apply_command(UiCommand::Photo(Command::Save));
    let photo = g.photo.as_ref().unwrap();
    assert!(photo.shutter && photo.camera.orbit);
    // These are the exact inputs consumed by Photos::update.
    assert_eq!(g.ride.ground(), ground);
    assert_eq!(g.last_snapshot, snap);
    assert_eq!(photo.camera.view.eye, g.view().eye);
    assert!(g.replay.tiles.is_none());
    g.apply_command(UiCommand::Back);
    assert_eq!(g.screen, Screen::Pause);
    assert_eq!(
        (
            g.ride.ground(),
            g.last_snapshot.clone(),
            g.last_view.eye,
            g.replay_buffer.record_time()
        ),
        original
    );
    let stage = r.stage(&g).unwrap();
    assert_eq!(stage.snap, snap);
    assert_eq!(stage.view.eye, camera.eye);
    assert_eq!(stage.clock, clock);
    g.apply_command(UiCommand::Resume);
    assert!(r.drive(&mut g, InputFrame::default(), false, 0.01));
    assert_eq!(r.stage(&g).unwrap().ride.ground(), ground);
}

#[test]
fn scrub_photo_and_movie_use_one_ridge_clock_and_return_to_pause() {
    let (mut g, mut r) = run();
    let mountain = g.ride.ground();
    let stage = r.stage(&g).unwrap();
    let (ridge, clock, snap) = (stage.ride.ground(), stage.clock, stage.snap.clone());
    g.focus_lost();
    assert!(!r.drive(&mut g, InputFrame::default(), false, 0.01));
    g.apply_command(UiCommand::EnterReplay);
    assert_eq!(g.screen, Screen::Replay);
    assert!(matches!(g.ride.hill, Hill::Descent(_)));
    assert_eq!(g.ride.ground(), ridge);
    let clip = g.replay.player.as_ref().unwrap().clip();
    assert!(!clip.marks.is_empty());
    assert_eq!(
        clip.snapshots.last().unwrap().snapshot.com,
        g.ride.snapshot().com
    );
    assert!(clip.end_time() > 1.9);
    g.step_frame(
        0.04,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    assert!(g.last_snapshot.time > 0.);
    let mut show = Show::default();
    let mut lights = |game: &GameSession| {
        r.light(game, &mut show);
        show.exposure().unwrap().to_vec()
    };
    g.apply_command(UiCommand::ReplayScrub(1.75));
    let expected = (g.last_snapshot.com, lights(&g));
    g.apply_command(UiCommand::ReplayScrub(0.4));
    assert_ne!(expected.0, g.last_snapshot.com);
    assert_ne!(expected.1, lights(&g));
    g.apply_command(UiCommand::ReplayScrub(1.75));
    assert_eq!(expected, (g.last_snapshot.com, lights(&g)));
    g.apply_command(UiCommand::ReplayToggleOrbit);
    let eye = g.last_view.eye;
    g.apply_command(UiCommand::Photo(Command::Open));
    assert_eq!(g.view().eye, eye);
    assert!(g.photo.as_ref().unwrap().camera.orbit);
    assert!(g.replay.tiles.is_some());
    g.apply_command(UiCommand::Photo(Command::Save));
    g.apply_command(UiCommand::Back);
    assert_eq!(g.screen, Screen::Replay);
    assert_eq!(g.last_view.eye, eye);
    assert_eq!(lights(&g), expected.1);
    assert!(g.replay.player.as_ref().unwrap().is_paused());
    g.apply_command(UiCommand::ReplaySaveClip);
    assert_eq!(g.replay.playback.clip, ClipState::Requested);
    let (start, _) = g
        .replay
        .player
        .as_ref()
        .unwrap()
        .run_movie_range(60)
        .unwrap();
    let saved = Bookmark::start(&mut g, start).unwrap();
    g.step_movie(1. / 60.);
    assert_eq!(g.ride.ground(), ridge);
    assert_ne!(lights(&g), expected.1);
    saved.restore(&mut g);
    g.replay.playback.clip = ClipState::Idle;
    assert_eq!(g.last_view.eye, eye);
    assert_eq!(expected, (g.last_snapshot.com, lights(&g)));
    g.apply_command(UiCommand::ExitReplay);
    assert_eq!(g.screen, Screen::Pause);
    assert_eq!(g.ride.ground(), mountain);
    assert_eq!(g.replay_buffer.record_time(), 0.);
    assert_eq!(r.stage(&g).unwrap().clock, clock);
    assert_eq!(r.stage(&g).unwrap().snap, snap);

    // A stage has no lifts or routes. A map shortcut cannot abandon it.
    g.apply_command(UiCommand::EnterMountainMap);
    assert_eq!(g.screen, Screen::Pause);
    assert_eq!(r.stage(&g).unwrap().clock, clock);
    g.apply_command(UiCommand::EnterReplay);
    assert_eq!(g.ride.ground(), ridge);
    g.apply_command(UiCommand::Back);
    assert_eq!(g.screen, Screen::Pause);
    assert_eq!(g.ride.ground(), mountain);
}

#[test]
fn mountain_lighting_begins_at_import_and_follows_the_replay_clock() {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::DropTestHill);
    for _ in 0..24 {
        g.step_frame(0.025, Default::default(), DVec2::ZERO, Default::default());
    }
    g.apply_command(UiCommand::RestartRun);
    g.settings.ui.reduced_motion = false;
    let mut frames = Exposures::new(g.replay_buffer.history_seconds());
    let mut show = Show::default();
    let chart = Chart::read(&Song {
        rate: 8000,
        frames: vec![[0; 2]; 8000],
    });
    let mut line = crate::rhythm::Line::new(chart, 1.);
    for i in 0..20 {
        g.step_frame(
            0.025,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        if i >= 10 {
            line.step(f64::from(i - 10) * 0.025, &g.last_snapshot);
            show.mountain(&g, &line, &mut frames);
        }
    }
    let last = show.exposure().unwrap().to_vec();
    let end = g.replay_buffer.record_time();
    g.apply_command(UiCommand::Pause);
    g.apply_command(UiCommand::Photo(Command::Open));
    show.mountain(&g, &line, &mut frames);
    assert_eq!(show.exposure(), Some(last.as_slice()));
    g.apply_command(UiCommand::Back);
    g.apply_command(UiCommand::ChooseReplay);
    g.apply_command(UiCommand::PreviousRide(0));
    assert!(g.replay.previous);
    g.apply_command(UiCommand::ReplayScrub(end));
    show.mountain(&g, &line, &mut frames);
    assert!(
        show.exposure().is_none(),
        "current lights on a previous ride"
    );
    g.apply_command(UiCommand::ExitReplay);
    show.mountain(&g, &line, &mut frames);
    assert_eq!(show.exposure(), Some(last.as_slice()));
    g.apply_command(UiCommand::EnterReplay);
    g.apply_command(UiCommand::ReplayScrub(0.1));
    show.mountain(&g, &line, &mut frames);
    assert!(show.exposure().is_none());
    g.apply_command(UiCommand::ReplayScrub(end));
    show.mountain(&g, &line, &mut frames);
    assert_eq!(show.exposure(), Some(last.as_slice()));
    g.settings.ui.reduced_motion = true;
    show.mountain(&g, &line, &mut frames);
    assert!(show.exposure().is_none());
}

#[test]
fn the_oldest_pose_of_a_full_minute_still_has_its_lighting() {
    let mut pose = Snapshot::default();
    let (_, rhythm) = run();
    let stage = rhythm.stage.as_ref().unwrap();
    let mut recording = Recording::new(&pose, stage.recording.still_sky);
    let lights = stage.recording.lights.earliest().unwrap();
    for i in 1..=3720 {
        pose.time = f64::from(i) / 60.;
        pose.tick = (pose.time * 1000.).round() as u64;
        recording.buffer.record(&pose, &[], &[]);
        recording.lights.expose(pose.time, lights);
    }
    let (first, last) = recording.buffer.time_range().unwrap();
    assert!((last - first - 60.).abs() < 0.04, "{first}..{last}");
    assert!(recording.lights.at(first).is_some());
    assert!(recording.lights.at(1.).is_none());
}
