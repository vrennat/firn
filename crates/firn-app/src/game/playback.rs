//! The replay controls use viewing time, never the clip clock. Seeking or
//! looping a short run must not bring the controls back by itself.
use crate::replay::buffer::TimedEvent;
use firn_sim::snapshot::SimEvent;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const HIGHLIGHT_SECONDS: u32 = 12;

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

#[derive(Default)]
pub(crate) struct Playback {
    idle: f32,
    pub moments: Vec<Moment>,
    #[cfg(not(target_arch = "wasm32"))]
    pub clip: ClipState,
    #[cfg(not(target_arch = "wasm32"))]
    pub show_clip: bool,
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
                        && now - takeoff >= 0.32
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

impl super::GameSession {
    /// The speed on screen, or the slow motion that Play returns to. None
    /// while paused at automatic speed, which depends on the moment.
    pub(crate) fn replay_rate(&self) -> Option<f64> {
        let player = self.replay_player.as_ref()?;
        if player.manual_slow_motion() {
            Some(self.replay_cfg.director.slow_mo_scale)
        } else if player.is_paused() {
            None
        } else {
            self.last_replay_frame.as_ref().map(|f| f.playback_speed)
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl super::GameSession {
    pub(crate) fn full_replay_duration(&self) -> Option<f64> {
        let (_, frames) = self
            .replay_player
            .as_ref()?
            .full_movie_range(crate::clips::FPS)?;
        (frames > (crate::clips::FPS * HIGHLIGHT_SECONDS) as usize)
            .then_some(frames as f64 / f64::from(crate::clips::FPS))
    }

    pub(super) fn step_clip_shortcuts(&mut self, actions: crate::controls::MenuActions) {
        if actions.back {
            return;
        }
        if actions.map_start {
            self.apply_command(super::UiCommand::ReplaySaveClip);
        } else if actions.map_skier {
            self.request_full_replay();
        }
    }

    pub(super) fn request_full_replay(&mut self) {
        if self.playback.exporting() || self.full_replay_duration().is_none() {
            return;
        }
        // Use the same screen, dialog and photo guards as Save clip.
        self.apply_command(super::UiCommand::ReplaySaveClip);
        if self.playback.clip == ClipState::Requested {
            self.playback.clip = ClipState::RequestedFull;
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
