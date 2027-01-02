//! Asking for a clip, waiting for it and cancelling it, through the session.
use super::*;
use crate::{
    controls::{MenuActions, PhotoInput},
    game::{Confirm, GameSession, Screen, UiCommand, photo::Command},
};
use firn_sim::input::InputFrame;
use glam::{DVec2, DVec3};

fn step(g: &mut GameSession, actions: MenuActions) {
    g.step_frame(1. / 60., InputFrame::default(), DVec2::ZERO, actions);
}

fn idle(g: &mut GameSession, frames: usize) {
    for _ in 0..frames {
        step(g, Default::default());
    }
}

fn save() -> MenuActions {
    MenuActions {
        action_g: true,
        ..Default::default()
    }
}

fn back() -> MenuActions {
    MenuActions {
        back: true,
        ..Default::default()
    }
}

fn replay() -> GameSession {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::DropTestHill);
    idle(&mut g, 90);
    g.apply_command(UiCommand::EnterReplay);
    assert_eq!(g.screen, Screen::Replay);
    idle(&mut g, 12);
    g
}

fn pose(g: &GameSession) -> (f64, [bool; 3], f64, DVec3) {
    let p = g.replay.player.as_ref().unwrap();
    (
        p.replay_time(),
        [p.is_paused(), p.is_free_orbit(), p.manual_slow_motion()],
        g.last_snapshot.time,
        g.last_view.eye,
    )
}

#[test]
fn save_holds_the_replay_until_the_export_ends_and_back_only_cancels_it() {
    let mut g = replay();
    let held = pose(&g);
    step(&mut g, save());
    assert_eq!(g.replay.playback.clip, ClipState::Requested);
    assert_eq!(pose(&g), held, "asking for a clip moved the replay");
    for state in [ClipState::Requested, ClipState::Saving(0.4)] {
        g.replay.playback.clip = state.clone();
        step(
            &mut g,
            MenuActions {
                confirm: true,
                left: true,
                slow_mo: true,
                free_orbit: true,
                replay_view: true,
                tab_next: true,
                frame_step: 1,
                action_g: true,
                ..Default::default()
            },
        );
        // Pointer commands arrive separately from the button edges.
        for command in [
            UiCommand::ReplayTogglePause,
            UiCommand::ReplayScrub(0.),
            UiCommand::ReplayNextView,
            UiCommand::Photo(Command::Open),
            UiCommand::ReplaySaveClip,
        ] {
            g.apply_command(command);
        }
        idle(&mut g, 240);
        assert_eq!(g.replay.playback.clip, state);
        assert_eq!(pose(&g), held);
        assert!(g.photo.is_none());
        assert_eq!(g.replay.playback.opacity(false), 1.);
        assert_eq!(g.replay.playback.opacity(true), 1.);
    }
    for _ in 0..2 {
        step(&mut g, back());
        assert_eq!(g.replay.playback.clip, ClipState::Cancel);
        assert_eq!(g.screen, Screen::Replay);
    }
    g.replay.playback.clip = ClipState::Idle;
    idle(&mut g, 1);
    assert!(g.replay.player.as_ref().unwrap().replay_time() > held.0);
    step(&mut g, back());
    assert_eq!(g.screen, Screen::Skiing);
}

#[test]
fn the_full_replay_shortcut_offers_normal_speed_and_back_cancels_it() {
    let mut g = replay();
    let full = MenuActions {
        map_skier: true,
        ..Default::default()
    };
    assert_eq!(g.full_replay_duration(), None);
    g.step_clip_shortcuts(full);
    assert_eq!(g.replay.playback.clip, ClipState::Idle);

    let mut sample = g.last_snapshot.clone();
    sample.events.clear();
    g.replay_buffer.clear();
    for i in 0..=1_680 {
        sample.time = f64::from(i) / 120.;
        g.replay_buffer.record(&sample, &[], &[]);
    }
    g.enter_replay();
    g.apply_command(UiCommand::ReplayScrub(8.25));
    g.apply_command(UiCommand::ReplayToggleSlowMo);
    assert_eq!(g.full_replay_duration(), Some(14.));
    let held = pose(&g);

    g.note_open = true;
    g.step_clip_shortcuts(full);
    assert_eq!(g.replay.playback.clip, ClipState::Idle);
    g.note_open = false;
    g.step_clip_shortcuts(MenuActions { back: true, ..full });
    assert_eq!(g.replay.playback.clip, ClipState::Idle);
    g.step_clip_shortcuts(full);
    assert_eq!(g.replay.playback.clip, ClipState::RequestedFull);
    assert_eq!(pose(&g), held);
    step(&mut g, back());
    assert_eq!(g.replay.playback.clip, ClipState::Cancel);
    assert_eq!(pose(&g), held);
    assert_eq!(g.screen, Screen::Replay);

    g.replay.playback.clip = ClipState::Idle;
    g.step_clip_shortcuts(full);
    let (start, _) = g
        .replay
        .player
        .as_ref()
        .unwrap()
        .full_movie_range(crate::clips::FPS)
        .unwrap();
    let bookmark = crate::game::movie::Bookmark::start(&mut g, start).unwrap();
    g.replay.player.as_mut().unwrap().use_full_movie_clock();
    g.replay.playback.clip = ClipState::Saving(0.4);
    g.step_movie(1. / 60.);
    assert_ne!(pose(&g), held);
    step(&mut g, back());
    assert_eq!(g.replay.playback.clip, ClipState::Cancel);
    bookmark.restore(&mut g);
    assert_eq!(pose(&g), held);
}

#[test]
fn save_needs_an_open_replay_with_nothing_over_it() {
    let mut g = replay();
    let refused = |g: &mut GameSession| {
        g.apply_command(UiCommand::ReplaySaveClip);
        assert_eq!(g.replay.playback.clip, ClipState::Idle);
    };
    g.confirm = Some(Confirm::ClearTracks);
    refused(&mut g);
    g.confirm = None;
    g.note_open = true;
    refused(&mut g);
    g.note_open = false;
    g.apply_command(UiCommand::ReplayCancelClip);
    assert_eq!(g.replay.playback.clip, ClipState::Idle);
    // G draws the grid in photo mode, and must not start an export there.
    g.apply_command(UiCommand::Photo(Command::Open));
    step(
        &mut g,
        MenuActions {
            photo: PhotoInput {
                grid: true,
                ..Default::default()
            },
            ..save()
        },
    );
    assert!(g.photo.as_ref().unwrap().grid);
    refused(&mut g);
    g.apply_command(UiCommand::Back);
    g.apply_command(UiCommand::ExitReplay);
    assert_eq!(g.screen, Screen::Skiing);
    refused(&mut g);
}

#[test]
fn a_result_outlasts_the_controls_then_clears_and_allows_another_clip() {
    let mut g = replay();
    let done = "Saved to Pictures/Firn/Firn-123.mp4";
    for reduced in [false, true] {
        g.apply_command(UiCommand::ReplaySaveClip);
        assert_eq!(g.replay.playback.clip, ClipState::Requested);
        g.replay.playback.clip = ClipState::Saved(done.into());
        idle(&mut g, 200);
        assert_eq!(g.replay.playback.opacity(reduced), 0.);
        assert_eq!(g.replay.playback.notice(reduced), Some((done, false, 1.)));
        idle(&mut g, 240);
        assert_eq!(g.replay.playback.notice(reduced), None);
    }
    // Also while paused, where the controls stay.
    g.apply_command(UiCommand::ReplayTogglePause);
    g.apply_command(UiCommand::ReplaySaveClip);
    g.replay.playback.clip = ClipState::Failed("Disk full".into());
    assert_eq!(
        g.replay.playback.notice(false),
        Some(("Disk full", true, 1.))
    );
    idle(&mut g, 680);
    assert_eq!(g.replay.playback.notice(false), None);
    assert_eq!(g.replay.playback.opacity(false), 1.);
}

#[test]
fn a_paused_replay_still_reports_the_slow_motion_it_will_play_at() {
    let mut g = replay();
    assert!(g.replay_rate().is_some());
    g.apply_command(UiCommand::ReplayTogglePause);
    idle(&mut g, 1);
    assert_eq!(g.replay_rate(), None);
    g.apply_command(UiCommand::ReplayToggleSlowMo);
    let slow = g.replay_rate();
    assert!(slow.is_some_and(|rate| rate < 0.85));
    g.apply_command(UiCommand::ReplayTogglePause);
    idle(&mut g, 1);
    let shown = g.replay.frame.as_ref().map(|f| f.playback_speed);
    assert_eq!(shown, slow);
}

#[test]
fn export_holds_the_camera_on_photo_shortcuts() {
    let mut g = replay();
    g.apply_command(UiCommand::ReplaySaveClip);
    let held = pose(&g);
    for open in [true, false] {
        step(
            &mut g,
            MenuActions {
                photo: PhotoInput {
                    open,
                    pad_down: !open,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        assert!(g.photo.is_none());
        assert_eq!(pose(&g), held);
    }
}

#[test]
fn slow_jump_export_covers_takeoff_and_landing_and_restores_the_view() {
    use crate::{clips::FPS, game::movie::Bookmark};
    let mut g = replay();
    let mut sample = g.last_snapshot.clone();
    sample.events.clear();
    g.replay_buffer.clear();
    for i in 0..=1_440 {
        sample.time = f64::from(i) / 120.;
        g.replay_buffer.record(&sample, &[], &[]);
    }
    g.enter_replay();
    g.replay.playback.moments = vec![Moment::Jump {
        takeoff: 6.8,
        landing: 10.6,
    }];
    g.apply_command(UiCommand::ReplayToggleSlowMo);
    g.apply_command(UiCommand::ReplayScrub(8.9));
    let held = pose(&g);
    let p = g.replay.player.as_ref().unwrap();
    let (first, frames) = p.run_movie_range(FPS).unwrap();
    assert!(first < 0.01 && frames.abs_diff(2_400) <= 2);
    g.apply_command(UiCommand::ReplaySaveClip);
    let (start, count) = g.jump_clip().unwrap();
    assert!((start - 5.3).abs() < 1e-8 && count < frames);
    let before = Bookmark::start(&mut g, start).unwrap();
    for _ in 1..count {
        g.step_movie(1. / f64::from(FPS));
    }
    let end = g.replay.player.as_ref().unwrap().replay_time();
    assert!(end > 10.6 && end <= 12.00001);
    before.restore(&mut g);
    assert_eq!(pose(&g), held);
    g.replay.playback.clip = ClipState::Idle;
    g.apply_command(UiCommand::ReplayScrub(3.));
    assert!(g.jump_clip().is_none());
}

#[test]
fn long_flight_and_selected_range_include_both_ends_at_normal_speed() {
    use crate::clips::FPS;
    let mut g = replay();
    let mut sample = g.last_snapshot.clone();
    sample.events.clear();
    g.replay_buffer.clear();
    for i in 0..=2_640 {
        sample.time = f64::from(i) / 120.;
        g.replay_buffer.record(&sample, &[], &[]);
    }
    g.enter_replay();
    g.replay.playback.moments = vec![Moment::Jump {
        takeoff: 2.,
        landing: 18.,
    }];
    g.apply_command(UiCommand::ReplayScrub(8.));
    let (first, count) = g.marked_clip().unwrap();
    assert_eq!(first, 0.5);
    assert_eq!(count, 19 * FPS as usize + 1);
    assert_eq!(g.full_replay_duration(), Some(22.));
    for t in [20., 1.] {
        g.apply_command(UiCommand::ReplayScrub(t));
        g.apply_command(UiCommand::ReplayTrim);
    }
    assert_eq!(g.marked_clip(), Some((1., 19 * FPS as usize + 1)));
}

#[test]
fn trim_marks_survive_zoom_and_pause_and_do_not_save_an_unfinished_range() {
    let mut g = replay();
    let first = MenuActions {
        outfit_prev: true,
        ..Default::default()
    };
    let second = MenuActions {
        outfit_next: true,
        ..Default::default()
    };
    g.apply_command(UiCommand::ReplayScrub(1.));
    step(&mut g, first);
    assert_eq!(g.replay.playback.trim, Trim::From(1.));
    step(&mut g, save());
    assert_eq!(g.replay.playback.clip, ClipState::Idle);
    assert_eq!(g.replay.playback.trim, Trim::From(1.));
    g.apply_command(UiCommand::ReplayToggleOrbit);
    step(&mut g, second);
    step(&mut g, first);
    assert_eq!(g.replay.playback.trim, Trim::From(1.));
    g.apply_command(UiCommand::ReplayToggleOrbit);
    g.apply_command(UiCommand::ReplayScrub(0.25));
    step(&mut g, second);
    assert_eq!(g.marked_clip(), Some((0.25, 46)));
    step(&mut g, first);
    assert_eq!(g.replay.playback.trim, Trim::Off);
    assert_eq!(g.marked_clip(), None);
    g.apply_command(UiCommand::ReplayTogglePause);
    step(&mut g, first);
    assert!(g.replay.player.as_ref().unwrap().is_paused());
    g.apply_command(UiCommand::ReplayScrub(1.25));
    step(&mut g, save());
    assert_eq!(g.replay.playback.clip, ClipState::Idle);
    assert_eq!(g.marked_clip(), Some((0.25, 61)));
    step(&mut g, save());
    assert_eq!(g.replay.playback.clip, ClipState::Requested);
    step(&mut g, first);
    assert_eq!(g.marked_clip(), Some((0.25, 61)));
}
