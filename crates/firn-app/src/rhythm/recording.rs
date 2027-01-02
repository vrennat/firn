//! The ordinary camera, shutter and movie path all read GameSession.
//! Lend them the ridge for one modal visit. The mountain stays parked even
//! when the director seeks, the photographer moves, or an export is cancelled.
use super::{GameSession, Screen, lights::Lights};
use crate::{
    camera::View,
    game::race::RaceDay,
    replay::{DEFAULT_REPLAY_RON, ReplayBuffer, ReplayConfig},
};
use firn_sim::{snapshot::Snapshot, snow::Thrown};
use std::{collections::VecDeque, mem};

struct Parked {
    snapshot: Snapshot,
    view: View,
    race: RaceDay,
}

pub(super) struct Recording {
    pub buffer: ReplayBuffer,
    marks_from: f64,
    pub restore_spray: Option<Vec<(f64, Thrown)>>,
    pub lights: Exposures,
    pub still_sky: [glam::Vec3; 2],
    pub pending_cut: bool,
    parked: Option<Box<Parked>>,
}

impl Recording {
    pub fn new(start: &Snapshot, still_sky: [glam::Vec3; 2]) -> Self {
        let config = ReplayConfig::from_ron(DEFAULT_REPLAY_RON).unwrap_or_default();
        let mut buffer = ReplayBuffer::for_skiing(&config);
        buffer.record(start, &[], &[]);
        Self {
            lights: Exposures::new(buffer.history_seconds()),
            still_sky,
            pending_cut: true,
            buffer,
            marks_from: 0.,
            restore_spray: None,
            parked: None,
        }
    }

    pub fn rejoin(&mut self, snap: &Snapshot) {
        // Record a cut even for a nearby rejoin. Sim::restart can retain
        // events from the preceding tick, which are already on the timeline.
        let mut cut = snap.clone();
        cut.events.clear();
        cut.events.push(firn_sim::snapshot::SimEvent::Restart);
        self.buffer.record(&cut, &[], &[]);
        self.pending_cut = true;
        self.marks_from = self.buffer.record_time();
    }

    pub fn marks(&mut self, marks: &[firn_sim::snow::SkiMark]) {
        self.buffer.record_marks_span(self.marks_from, marks);
        self.marks_from = self.buffer.record_time();
    }
}

// Keep the resolved gates, trails, flashes and chips. Replaying the score
// from the start of the rolling buffer would lose the chain and earlier hits.
pub(super) struct Exposures {
    frames: VecDeque<(f64, Box<Lights>)>,
    capacity: usize,
}

impl Exposures {
    pub fn new(duration: f64) -> Self {
        Self {
            frames: VecDeque::new(),
            capacity: (duration * 60.).ceil() as usize + 2,
        }
    }

    pub fn expose(&mut self, time: f64, lights: Lights) {
        // A mountain restart can clear the replay buffer without changing
        // the ride. Never mix the two timelines in the binary search.
        if self.frames.back().is_some_and(|(last, _)| time < *last) {
            self.frames.clear();
        }
        // Keep the final exposure in each 60 Hz interval, including the
        // exact frame at Pause. Bound independently of display refresh rate.
        if let Some((last, frame)) = self.frames.back_mut()
            && (*last * 60.).round() == (time * 60.).round()
        {
            *last = time;
            **frame = lights;
            return;
        }
        let frame = if self.frames.len() == self.capacity {
            let (_, mut frame) = self.frames.pop_front().unwrap();
            *frame = lights;
            frame
        } else {
            Box::new(lights)
        };
        self.frames.push_back((time, frame));
    }

    pub fn sample(&self, time: f64) -> Option<(f64, Lights)> {
        let end = self.frames.partition_point(|(t, _)| *t <= time + 1e-9);
        self.frames.get(end.checked_sub(1)?).map(|(t, f)| (*t, **f))
    }

    pub fn at(&self, time: f64) -> Option<Lights> {
        self.sample(time).map(|(_, f)| f)
    }

    pub fn earliest(&self) -> Option<Lights> {
        self.frames.front().map(|(_, frame)| **frame)
    }
}

impl GameSession {
    pub(crate) fn begin_ridge_capture(&mut self) {
        if !matches!(self.screen, Screen::Pause | Screen::MountainMap) {
            return; // Photo over Replay already has the director's subject and view.
        }
        let Some(stage) = self.paused_ridge.as_mut() else {
            return;
        };
        let recording = &mut stage.recording;
        if recording.parked.is_some() {
            return;
        }
        recording.parked = Some(Box::new(Parked {
            snapshot: mem::replace(&mut self.last_snapshot, stage.snap.clone()),
            view: mem::replace(&mut self.last_view, stage.view),
            race: mem::take(&mut self.race),
        }));
        mem::swap(&mut self.ride, &mut stage.ride);
        mem::swap(&mut self.replay_buffer, &mut recording.buffer);
        // A clear queued at drop-in belongs to the mountain. Applying it to
        // the first photo would erase the powder already around the skier.
        let _ = self.take_pending_spray();
        let _ = self.take_pending_marks();
    }

    pub(crate) fn end_ridge_capture(&mut self) {
        let Some(stage) = self.paused_ridge.as_mut() else {
            return;
        };
        let Some(parked) = stage.recording.parked.take() else {
            return;
        };
        if let Some(player) = &self.replay.player {
            // The director reused the GPU spray ring. Refill it at the
            // frozen live time, never at the last seek position.
            let clip = player.clip();
            if let Some(last) = clip.snapshots.last() {
                let end = last.record_time;
                stage.recording.restore_spray = Some(
                    clip.spray_in(end - 1.8, end, last.segment_id)
                        .into_iter()
                        .map(|p| (last.snapshot.time - (end - p.record_time), p.thrown))
                        .collect(),
                );
            }
        }
        stage.hill.seek(stage.snap.time);
        self.last_snapshot = parked.snapshot;
        self.last_view = parked.view;
        self.race = parked.race;
        mem::swap(&mut self.ride, &mut stage.ride);
        mem::swap(&mut self.replay_buffer, &mut stage.recording.buffer);
    }
}

impl super::Rhythm {
    // Notes borrow the session mutably, including its paused stage.
    pub(crate) fn subject(&self, game: &GameSession) -> Option<(Snapshot, f64)> {
        if matches!(game.ride.hill, crate::ride::Hill::Descent(_)) {
            let snap = &game.last_snapshot;
            let time = game
                .paused_ridge
                .as_ref()
                .filter(|_| game.screen == Screen::Pause)
                .map_or(snap.time - super::player::LEAD, |stage| stage.clock);
            return Some((snap.clone(), time));
        }
        self.stage(game).map(|s| (s.snap.clone(), s.clock))
    }

    // Both pointer and keyboard commands can open a camera. Hand the frozen
    // stage to the session before either command, including a focus-loss pause.
    pub(super) fn park(&mut self, game: &mut GameSession) {
        if matches!(
            game.screen,
            Screen::Pause | Screen::MountainMap | Screen::Replay
        ) && !game.ride.is_playing_back()
        {
            if let Some(stage) = self.stage.take() {
                game.paused_ridge = Some(stage);
            }
        } else if let Some(stage) = game.paused_ridge.take() {
            self.stage = Some(stage);
        }
    }
}

#[cfg(test)]
mod tests;
