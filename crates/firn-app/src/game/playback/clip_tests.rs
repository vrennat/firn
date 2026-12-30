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
        map_start: true,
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
    let p = g.replay_player.as_ref().unwrap();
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
    assert_eq!(g.playback.clip, ClipState::Requested);
    assert_eq!(pose(&g), held, "asking for a clip moved the replay");
    for state in [ClipState::Requested, ClipState::Saving(0.4)] {
        g.playback.clip = state.clone();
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
                map_start: true,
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
        assert_eq!(g.playback.clip, state);
        assert_eq!(pose(&g), held);
        assert!(g.photo.is_none());
        assert_eq!(g.playback.opacity(false), 1.);
        assert_eq!(g.playback.opacity(true), 1.);
    }
    for _ in 0..2 {
        step(&mut g, back());
        assert_eq!(g.playback.clip, ClipState::Cancel);
        assert_eq!(g.screen, Screen::Replay);
    }
    g.playback.clip = ClipState::Idle;
    idle(&mut g, 1);
    assert!(g.replay_player.as_ref().unwrap().replay_time() > held.0);
    step(&mut g, back());
    assert_eq!(g.screen, Screen::Skiing);
}

#[test]
fn the_full_replay_shortcut_offers_a_longer_movie_and_back_cancels_it() {
    let mut g = replay();
    let full = MenuActions {
        map_skier: true,
        ..Default::default()
    };
    assert_eq!(g.full_replay_duration(), None);
    g.step_clip_shortcuts(full);
    assert_eq!(g.playback.clip, ClipState::Idle);

    let mut sample = g.last_snapshot.clone();
    sample.events.clear();
    g.replay_buffer.clear();
    for i in 0..=1_680 {
        sample.time = f64::from(i) / 120.;
        g.replay_buffer.record(&sample, &[], &[]);
    }
    g.enter_replay();
    assert_eq!(g.full_replay_duration(), Some(14.));
    g.apply_command(UiCommand::ReplayScrub(8.25));
    g.apply_command(UiCommand::ReplayToggleSlowMo);
    let held = pose(&g);

    g.note_open = true;
    g.step_clip_shortcuts(full);
    assert_eq!(g.playback.clip, ClipState::Idle);
    g.note_open = false;
    g.step_clip_shortcuts(MenuActions { back: true, ..full });
    assert_eq!(g.playback.clip, ClipState::Idle);
    g.step_clip_shortcuts(full);
    assert_eq!(g.playback.clip, ClipState::RequestedFull);
    assert_eq!(pose(&g), held);
    step(&mut g, back());
    assert_eq!(g.playback.clip, ClipState::Cancel);
    assert_eq!(pose(&g), held);
    assert_eq!(g.screen, Screen::Replay);

    g.playback.clip = ClipState::Idle;
    g.step_clip_shortcuts(full);
    let (start, _) = g
        .replay_player
        .as_ref()
        .unwrap()
        .full_movie_range(crate::clips::FPS)
        .unwrap();
    let bookmark = crate::game::movie::Bookmark::start(&mut g, start).unwrap();
    g.replay_player.as_mut().unwrap().use_full_movie_clock();
    g.playback.clip = ClipState::Saving(0.4);
    g.step_movie(1. / 60.);
    assert_ne!(pose(&g), held);
    step(&mut g, back());
    assert_eq!(g.playback.clip, ClipState::Cancel);
    bookmark.restore(&mut g);
    assert_eq!(pose(&g), held);
}

#[test]
fn save_needs_an_open_replay_with_nothing_over_it() {
    let mut g = replay();
    let refused = |g: &mut GameSession| {
        g.apply_command(UiCommand::ReplaySaveClip);
        assert_eq!(g.playback.clip, ClipState::Idle);
    };
    g.confirm = Some(Confirm::ClearTracks);
    refused(&mut g);
    g.confirm = None;
    g.note_open = true;
    refused(&mut g);
    g.note_open = false;
    g.apply_command(UiCommand::ReplayCancelClip);
    assert_eq!(g.playback.clip, ClipState::Idle);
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
        assert_eq!(g.playback.clip, ClipState::Requested);
        g.playback.clip = ClipState::Saved(done.into());
        idle(&mut g, 200);
        assert_eq!(g.playback.opacity(reduced), 0.);
        assert_eq!(g.playback.notice(reduced), Some((done, false, 1.)));
        idle(&mut g, 240);
        assert_eq!(g.playback.notice(reduced), None);
    }
    // Also while paused, where the controls stay.
    g.apply_command(UiCommand::ReplayTogglePause);
    g.apply_command(UiCommand::ReplaySaveClip);
    g.playback.clip = ClipState::Failed("Disk full".into());
    assert_eq!(g.playback.notice(false), Some(("Disk full", true, 1.)));
    idle(&mut g, 680);
    assert_eq!(g.playback.notice(false), None);
    assert_eq!(g.playback.opacity(false), 1.);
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
    let shown = g.last_replay_frame.as_ref().map(|f| f.playback_speed);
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
