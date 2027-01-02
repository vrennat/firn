//! Run the ordinary replay cameras and snow reconstruction on an export
//! clock. Restore the original player, including its orbit and pause state.
use super::{Camera, GameSession, ReplayFrame, ReplayPlayer, Snapshot, View, scrub};

pub(crate) struct Bookmark {
    player: ReplayPlayer,
    camera: Option<Camera>,
    friend: Option<Box<super::friend::Follow>>,
    frame: Option<ReplayFrame>,
    snapshot: Snapshot,
    view: View,
}

impl Bookmark {
    pub fn start(session: &mut GameSession, start: f64) -> Option<Self> {
        let real_time = session.replay.playback.clip == super::playback::ClipState::RequestedFull
            || session.marked_clip().is_some();
        let player = session.replay.player.as_mut()?;
        let saved = Self {
            player: player.clone(),
            camera: session.replay.camera.clone(),
            // Movies always follow the local skier.
            friend: session.replay.playback.friend.take(),
            frame: session.replay.frame.take(),
            snapshot: session.last_snapshot.clone(),
            view: session.last_view,
        };
        if real_time {
            player.use_full_movie_clock();
        }
        scrub(player, start);
        if player.is_paused() {
            super::replay_toggle_pause(player);
        }
        if let Some(camera) = &mut session.replay.camera {
            camera.reset_cut();
        }
        session.replay.forget_snow();
        session.queued.start_over();
        session.present_replay(0.);
        Some(saved)
    }

    pub fn restore(self, session: &mut GameSession) {
        session.replay.player = Some(self.player);
        session.replay.camera = self.camera;
        session.replay.playback.friend = self.friend;
        session.last_snapshot = self.snapshot;
        session.ride.hill.replay_surface(session.last_snapshot.time);
        session.last_view = self.view;
        session.replay.forget_snow();
        session.queued.start_over();
        session.camera_cut_needed = true;
        if let Some(frame) = &self.frame {
            session.queue_replay_marks(frame);
            session.queue_replay_spray(frame);
        }
        session.replay.frame = self.frame;
    }
}

impl GameSession {
    pub(crate) fn step_movie(&mut self, step: f64) {
        self.present_replay(step);
    }

    pub(crate) fn marked_clip(&self) -> Option<(f64, usize)> {
        use super::playback::Trim;
        match self.replay.playback.trim {
            Trim::Off => self.jump_clip(),
            Trim::From(_) => None,
            Trim::Selected { start, end } => {
                let ticks = (end - start) * f64::from(crate::clips::FPS);
                // Include both endpoints when the marks lie on output frames.
                Some((start, (ticks + 1e-8).floor() as usize + 1))
            }
        }
    }

    /// Include the whole flight in real time, even if the viewer is paused or slowed.
    pub(crate) fn jump_clip(&self) -> Option<(f64, usize)> {
        use super::playback::Moment;
        use crate::clips::FPS;
        let player = self.replay.player.as_ref()?;
        let now = player.replay_time();
        let (takeoff, landing) =
            self.replay
                .playback
                .moments
                .iter()
                .find_map(|moment| match *moment {
                    Moment::Jump { takeoff, landing } if (takeoff..=landing).contains(&now) => {
                        Some((takeoff, landing))
                    }
                    _ => None,
                })?;
        // Keep the run-in and ride-out on the same side of any restart.
        let tape = player.clip();
        let frames = &tape.snapshots;
        let begin = frames.partition_point(|s| s.record_time < takeoff);
        let segment = frames.get(begin)?.segment_id;
        let first = frames.partition_point(|s| s.segment_id < segment);
        let end = frames.partition_point(|s| s.segment_id <= segment);
        let from = frames[first].record_time;
        let to = frames[end - 1].record_time;
        let fps = f64::from(FPS);
        if from > takeoff || to < landing {
            return None;
        }
        let start = (takeoff - 1.5).max(from);
        let last = (landing + 1.5).min(to);
        let count = ((last - start) * fps).floor() as usize + 1;
        // If the tape ends on touchdown, align the last exposure with it.
        let start = start.max(landing - (count - 1) as f64 / fps);
        (start <= takeoff).then_some((start, count))
    }
}
