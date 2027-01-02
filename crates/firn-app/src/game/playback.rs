//! The replay controls use viewing time, never the clip clock. Seeking or
//! looping a short run must not bring the controls back by itself.
use super::{
    Camera, GameSession, ReplayFrame, ReplayPlayer, UiSound, exit_free_orbit, replay_toggle_pause,
    scrub, toggle_slow_motion,
};
use crate::replay::buffer::TimedEvent;
use firn_sim::snapshot::SimEvent;

pub(super) const JUMP_SECONDS: f64 = 0.32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moment {
    Jump { takeoff: f64, landing: f64 },
    Fall(f64),
}

/// The transport asks for a clip or cancels one. The shell takes the request,
/// renders it and reports back here with text that is ready to show.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum ClipState {
    #[default]
    Idle,
    Requested,
    RequestedFull,
    /// Progress from 0 to 1.
    Saving(f32),
    Cancel,
    Saved(String),
    Failed(String),
}

/// Manual trim marks use recorded seconds, independent of viewing speed.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) enum Trim {
    #[default]
    Off,
    From(f64),
    Selected {
        start: f64,
        end: f64,
    },
}

/// What is being watched: the clip, the controls over it and the snow of that moment.
/// Leaving the replay drops all of it.
#[derive(Default)]
pub(crate) struct Watching {
    pub player: Option<ReplayPlayer>,
    pub(crate) previous: bool,
    pub playback: Playback,
    /// The skier's own camera. None shows the director's shots.
    pub camera: Option<Camera>,
    /// The frame on screen.
    pub frame: Option<ReplayFrame>,
    /// Snow with only the tracks made so far.
    pub tiles: Option<firn_sim::snow::SnowTiles>,
    /// Segment and time up to which `tiles` has the tracks.
    pub(super) marks_cursor: Option<(u32, f64)>,
    /// The same for the spray that was thrown.
    pub(super) spray_cursor: Option<(u32, f64)>,
}

impl Watching {
    /// The next frame works out its snow and spray from the start of the clip.
    pub(super) fn forget_snow(&mut self) {
        self.tiles = None;
        self.marks_cursor = None;
        self.spray_cursor = None;
    }
}

/// Spray and tracks that the renderer has yet to pick up, from skiing or from a replay.
#[derive(Default)]
pub(crate) struct Queued {
    /// Each with the time of the simulation it was thrown at.
    pub spray: Vec<(f64, firn_sim::snow::Thrown)>,
    /// Spray that is in the air already goes first.
    pub clear: bool,
    pub marks: Vec<firn_sim::snow::SkiMark>,
}

impl Queued {
    pub(super) fn clear_spray(&mut self) {
        self.spray.clear();
        self.clear = true;
    }

    /// Nothing of the ride before is drawn.
    pub(super) fn start_over(&mut self) {
        self.clear_spray();
        self.marks.clear();
    }
}

#[derive(Default)]
pub(crate) struct Playback {
    idle: f32,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) friend: Option<Box<super::friend::Follow>>,
    pub moments: Vec<Moment>,
    #[cfg(not(target_arch = "wasm32"))]
    pub clip: ClipState,
    #[cfg(not(target_arch = "wasm32"))]
    pub trim: Trim,
    #[cfg(not(target_arch = "wasm32"))]
    pub show_clip: bool,
    /// The transport draws after the frame. Pick up a click before the next step.
    #[cfg(not(target_arch = "wasm32"))]
    pub note_requested: bool,
    /// How long the result of the last export has been on screen, s.
    #[cfg(not(target_arch = "wasm32"))]
    notice_age: f32,
}

impl Playback {
    /// The event stream also contains small hops over uneven snow. Show
    /// only sustained airtime, and never connect events across a restart.
    pub(super) fn new(events: &[TimedEvent]) -> Self {
        let mut moments = Vec::new();
        let mut air = None;
        for e in events {
            let now = e.record_time;
            match e.event {
                SimEvent::Takeoff => air = Some((now, e.segment_id)),
                SimEvent::Landing { .. } | SimEvent::Crash { .. } | SimEvent::RailOn { .. } => {
                    if let Some((takeoff, segment)) = air.take()
                        && segment == e.segment_id
                        && now - takeoff >= JUMP_SECONDS
                    {
                        moments.push(Moment::Jump {
                            takeoff,
                            landing: now,
                        });
                    }
                    if matches!(e.event, SimEvent::Crash { .. }) {
                        moments.push(Moment::Fall(now));
                    }
                }
                SimEvent::Restart | SimEvent::BackUp => air = None,
                _ => {}
            }
        }
        Self {
            moments,
            ..Default::default()
        }
    }

    pub fn wake(&mut self) {
        self.idle = 0.;
    }

    // A pad has no hover tooltip. Name the same markers during playback
    // and when the player steps through a paused clip.
    pub fn caption(&self, now: f64) -> &'static str {
        for moment in &self.moments {
            match *moment {
                Moment::Jump { takeoff, landing } if (takeoff..landing).contains(&now) => {
                    return "Jump";
                }
                Moment::Fall(t) if (t..t + 0.6).contains(&now) => return "Fall",
                _ => {}
            }
        }
        "Replay"
    }

    pub(super) fn advance(&mut self, dt: f32) {
        self.idle += dt;
    }

    pub fn opacity(&self, reduced_motion: bool) -> f32 {
        // Progress and Cancel must not fade away during a long export.
        if self.exporting() {
            return 1.;
        }
        if reduced_motion {
            return if self.idle < 2.5 { 1. } else { 0. };
        }
        super::hints::ease((2.5 - self.idle) / 0.38)
    }

    /// From the request until the shell reports a result or takes the cancel.
    /// Always false in the browser, which has no export.
    pub fn exporting(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            matches!(
                self.clip,
                ClipState::Requested
                    | ClipState::RequestedFull
                    | ClipState::Saving(_)
                    | ClipState::Cancel
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Playback {
    pub(super) fn request_clip(&mut self) {
        self.clip = ClipState::Requested;
        self.notice_age = 0.;
        self.wake();
    }

    /// True if this was the press that cancelled the export.
    pub(super) fn cancel_clip(&mut self) -> bool {
        let running = self.exporting() && self.clip != ClipState::Cancel;
        if running {
            self.clip = ClipState::Cancel;
            self.wake();
        }
        running
    }

    pub(super) fn age_notice(&mut self, dt: f32) {
        if matches!(self.clip, ClipState::Saved(_) | ClipState::Failed(_)) {
            self.notice_age += dt;
        }
    }

    /// The result, whether it failed, and its opacity. A file name takes
    /// longer to read than the controls take to fade, so it keeps its own time.
    pub fn notice(&self, reduced_motion: bool) -> Option<(&str, bool, f32)> {
        let (text, failed, hold) = match &self.clip {
            ClipState::Saved(text) => (text, false, 7.),
            ClipState::Failed(text) => (text, true, 11.),
            _ => return None,
        };
        let left = hold - self.notice_age;
        let opacity = if reduced_motion {
            1.
        } else {
            super::hints::ease(left / 0.38)
        };
        (left > 0.).then_some((text.as_str(), failed, opacity))
    }
}

impl GameSession {
    pub(super) fn replay_pause(&mut self) {
        if let Some(p) = &mut self.replay.player {
            replay_toggle_pause(p);
            self.play_ui(UiSound::Select);
        }
    }

    pub(super) fn replay_slow_motion(&mut self) {
        if let Some(p) = &mut self.replay.player {
            toggle_slow_motion(p);
            self.play_ui(UiSound::Move);
        }
    }

    pub(super) fn replay_shot(&mut self, turn_to: fn(&mut ReplayPlayer)) {
        if let Some(p) = &mut self.replay.player {
            turn_to(p);
            self.refresh_replay();
            self.play_ui(UiSound::Move);
        }
    }

    pub(super) fn replay_orbit(&mut self) {
        if let Some(p) = &mut self.replay.player {
            if p.is_free_orbit() {
                exit_free_orbit(p);
            } else {
                p.orbit_from(self.last_view.eye, self.last_view.fov.to_radians());
            }
            self.camera_cut_needed = true;
            self.refresh_replay();
            self.play_ui(UiSound::Move);
        }
    }

    pub(super) fn replay_recenter(&mut self) {
        if let Some(p) = &mut self.replay.player
            && p.is_free_orbit()
        {
            p.recenter_orbit(&self.last_snapshot);
            self.camera_cut_needed = true;
            self.refresh_replay();
            self.play_ui(UiSound::Move);
        }
    }

    pub(super) fn replay_scrub(&mut self, time: f64) {
        if let Some(p) = &mut self.replay.player {
            if !p.is_paused() {
                replay_toggle_pause(p);
            }
            scrub(p, time);
            self.refresh_replay();
        }
    }
}

impl super::GameSession {
    /// The speed on screen, or the slow motion that Play returns to. None
    /// while paused at automatic speed, which depends on the moment.
    pub(crate) fn replay_rate(&self) -> Option<f64> {
        let player = self.replay.player.as_ref()?;
        if player.manual_slow_motion() {
            Some(self.replay_cfg.director.slow_mo_scale)
        } else if player.is_paused() {
            None
        } else {
            self.replay.frame.as_ref().map(|f| f.playback_speed)
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl super::GameSession {
    pub(crate) fn full_replay_duration(&self) -> Option<f64> {
        let player = self.replay.player.as_ref()?;
        if self.replay.playback.trim == Trim::Off
            && self.jump_clip().is_none()
            && !player.has_cuts_or_slow_motion()
        {
            return None;
        }
        let (_, frames) = player.full_movie_range(crate::clips::FPS)?;
        Some(frames as f64 / f64::from(crate::clips::FPS))
    }

    pub(crate) fn highlight_command(&self) -> super::UiCommand {
        if matches!(self.replay.playback.trim, Trim::From(_)) {
            super::UiCommand::ReplayTrim
        } else {
            super::UiCommand::ReplaySaveClip
        }
    }

    /// An export owns the clip, its camera and its clock. Leaving would
    /// drop all three under it, so Back cancels first.
    pub(super) fn export_command(&mut self, cmd: &super::UiCommand) {
        use super::UiCommand::{Back, ExitReplay, ReplayCancelClip};
        if matches!(cmd, Back | ExitReplay | ReplayCancelClip) && self.replay.playback.cancel_clip()
        {
            self.play_ui(UiSound::Back);
        }
    }

    pub(super) fn show_clip(&mut self) {
        let saved = (self.replay.playback.notice(false)).is_some_and(|(_, failed, _)| !failed);
        if self.screen == super::Screen::Replay
            && saved
            && self.photo.is_none()
            && !self.note_open
            && self.confirm.is_none()
        {
            self.replay.playback.show_clip = true;
        }
    }

    pub(super) fn save_clip(&mut self) {
        if self.screen == super::Screen::Replay
            && self.confirm.is_none()
            && !self.note_open
            && (self.replay.player.as_ref()).is_some_and(|p| !p.clip().is_empty())
        {
            self.replay.playback.request_clip();
            self.play_ui(UiSound::Select);
        }
    }

    pub(super) fn mark_trim(&mut self) {
        if self.screen != super::Screen::Replay
            || self.confirm.is_some()
            || self.note_open
            || self.photo.is_some()
            || self.replay.playback.exporting()
        {
            return;
        }
        let Some(player) = self.replay.player.as_ref() else {
            return;
        };
        let now = player.replay_time();
        let trim = match self.replay.playback.trim {
            Trim::Off => Trim::From(now),
            Trim::From(first) => {
                if (now - first).abs() * f64::from(crate::clips::FPS) < 1. - 1e-8 {
                    self.show_banner("Move to another frame to finish the trim", 2.);
                    return;
                }
                Trim::Selected {
                    start: first.min(now),
                    end: first.max(now),
                }
            }
            Trim::Selected { .. } => Trim::Off,
        };
        if trim != Trim::Off && !player.is_paused() {
            self.apply_command(super::UiCommand::ReplayTogglePause);
        }
        self.replay.playback.trim = trim;
        self.replay.playback.wake();
    }

    pub(super) fn step_clip_shortcuts(&mut self, actions: crate::controls::MenuActions) {
        if actions.back || self.replay.playback.exporting() {
            return;
        }
        if actions.action_g {
            self.apply_command(self.highlight_command());
        } else if actions.map_skier {
            self.request_full_replay();
        } else if self
            .replay
            .player
            .as_ref()
            .is_some_and(|p| !p.is_free_orbit())
        {
            // In orbit the triggers belong exclusively to camera zoom.
            match self.replay.playback.trim {
                Trim::From(_) if actions.outfit_prev => {
                    self.replay.playback.trim = Trim::Off;
                    self.replay.playback.wake();
                }
                Trim::From(_) if actions.outfit_next => {
                    self.apply_command(super::UiCommand::ReplayTrim)
                }
                Trim::Off | Trim::Selected { .. } if actions.outfit_prev => {
                    self.apply_command(super::UiCommand::ReplayTrim)
                }
                _ => {}
            }
        }
    }

    pub(super) fn request_full_replay(&mut self) {
        if self.replay.playback.exporting() || self.full_replay_duration().is_none() {
            return;
        }
        // Use the same screen, dialog and photo guards as Save run.
        self.apply_command(super::UiCommand::ReplaySaveClip);
        if self.replay.playback.clip == ClipState::Requested {
            self.replay.playback.clip = ClipState::RequestedFull;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod clip_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_airtime_and_falls_once_across_a_clip_with_restarts() {
        let event = |record_time, segment_id, event| TimedEvent {
            record_time,
            segment_id,
            event,
        };
        use SimEvent::*;
        let clip = Playback::new(&[
            event(10., 0, Landing { speed: 2. }),
            event(11., 0, Takeoff),
            event(11.1, 0, Landing { speed: 0.5 }),
            event(12., 0, Takeoff),
            event(13., 0, Landing { speed: 3. }),
            event(14., 0, Takeoff),
            event(15., 1, Landing { speed: 5. }),
            event(16., 1, Takeoff),
            event(17., 1, Crash { energy: 80. }),
            event(17.1, 1, BindingRelease { ski: 0 }),
            event(
                17.2,
                1,
                BodyImpact {
                    position: Default::default(),
                    speed: 4.,
                },
            ),
        ]);
        assert_eq!(clip.caption(11.05), "Replay");
        assert_eq!(clip.caption(12.5), "Jump");
        assert_eq!(clip.caption(17.), "Fall");
        assert_eq!(clip.caption(17.8), "Replay");
        assert_eq!(
            clip.moments,
            [
                Moment::Jump {
                    takeoff: 12.,
                    landing: 13.
                },
                Moment::Jump {
                    takeoff: 16.,
                    landing: 17.
                },
                Moment::Fall(17.),
            ]
        );
    }

    #[test]
    fn a_quiet_replay_fades_only_once_and_respects_reduced_motion() {
        let mut p = Playback::default();
        p.advance(2.);
        assert_eq!(p.opacity(false), 1.);
        p.advance(0.3);
        assert!((0.1..0.9).contains(&p.opacity(false)));
        assert_eq!(p.opacity(true), 1.);
        p.advance(0.3);
        assert_eq!(p.opacity(false), 0.);
        assert_eq!(p.opacity(true), 0.);
        p.wake();
        assert_eq!(p.opacity(false), 1.);
    }
}
