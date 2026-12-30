//! Run the ordinary replay cameras and snow reconstruction on an export
//! clock. Restore the original player, including its orbit and pause state.
use super::{Camera, GameSession, ReplayFrame, ReplayPlayer, Snapshot, View, scrub};

pub(crate) struct Bookmark {
    player: ReplayPlayer,
    camera: Option<Camera>,
    frame: Option<ReplayFrame>,
    snapshot: Snapshot,
    view: View,
}

impl Bookmark {
    pub fn start(session: &mut GameSession, start: f64) -> Option<Self> {
        let player = session.replay_player.as_mut()?;
        let saved = Self {
            player: player.clone(),
            camera: session.replay_camera.clone(),
            frame: session.last_replay_frame.take(),
            snapshot: session.last_snapshot.clone(),
            view: session.last_view,
        };
        if session.playback.clip == super::playback::ClipState::RequestedFull {
            player.use_full_movie_clock();
        }
        scrub(player, start);
        if player.is_paused() {
            super::replay_toggle_pause(player);
        }
        if let Some(camera) = &mut session.replay_camera {
            camera.reset_cut();
        }
        session.reset_replay_snow_state();
        session.replay_spray_cursor = None;
        session.pending_spray.clear();
        session.clear_spray_needed = true;
        session.present_replay(0.);
        Some(saved)
    }

    pub fn restore(self, session: &mut GameSession) {
        session.replay_player = Some(self.player);
        session.replay_camera = self.camera;
        session.last_snapshot = self.snapshot;
        session.ride.hill.replay_surface(session.last_snapshot.time);
        session.last_view = self.view;
        session.reset_replay_snow_state();
        session.replay_spray_cursor = None;
        session.pending_spray.clear();
        session.clear_spray_needed = true;
        session.camera_cut_needed = true;
        if let Some(frame) = &self.frame {
            session.queue_replay_marks(frame);
            session.queue_replay_spray(frame);
        }
        session.last_replay_frame = self.frame;
    }
}

impl GameSession {
    pub(crate) fn step_movie(&mut self, step: f64) {
        self.present_replay(step);
    }
}
