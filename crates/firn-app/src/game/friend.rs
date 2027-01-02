//! The other skier as seen here, on the local replay clock. This history
//! never becomes part of a recording, a ReplayClip or the movie renderer.
use std::collections::VecDeque;

use super::{CamMode, Camera, GameSession, Screen, SkierMode, Snapshot, View, playback::Moment};
use crate::{
    character::{
        Animator, Look,
        draw::{Fitting, Shown},
    },
    replay::buffer::{SnapshotSlot, interpolate_pair},
};
use firn_sim::terrain::Terrain;
use glam::DVec2;

// The one-to-one link sends twenty poses per second. Don't extend its
// glides or interpolate over a lost connection, respawn or change of guest.
const STEP: f64 = 0.05;
const GAP: f64 = 0.15;

#[derive(Default)]
pub(super) struct Track {
    poses: VecDeque<(SnapshotSlot, Look)>,
    cut: bool,
}

impl Track {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn record(&mut self, now: f64, history: f64, pose: Option<(&Snapshot, Look)>) {
        while self
            .poses
            .front()
            .is_some_and(|(p, _)| p.record_time < now - history)
        {
            self.poses.pop_front();
        }
        let Some((s, look)) = pose else {
            self.cut = true;
            return;
        };
        // Only a session that sees a peer needs the extra ring. Keep its
        // maximum capacity to one replay window, even on a high-refresh display.
        if self.poses.capacity() == 0 {
            self.poses
                .reserve_exact((history / STEP).ceil() as usize + 1);
        }
        let mut segment = 0;
        if let Some((last, _)) = self.poses.back() {
            let dt = now - last.record_time;
            if dt < STEP - 1e-9 {
                return;
            }
            let cut = self.cut
                || dt > GAP
                || s.time < last.snapshot.time
                || s.com.distance(last.snapshot.com) > 2. + 80. * dt;
            segment = last.segment_id.wrapping_add(u32::from(cut));
        }
        self.cut = false;
        let mut slot = SnapshotSlot::default();
        slot.write_from(now, segment, s);
        self.poses.push_back((slot, look));
    }

    // The peer sends poses, not an event log. Mark only jumps whose
    // takeoff and landing are both visible within one uninterrupted run.
    fn jumps(&self) -> Vec<Moment> {
        let mut jumps = vec![];
        let mut air = None;
        for ((a, _), (b, _)) in self.poses.iter().zip(self.poses.iter().skip(1)) {
            if a.segment_id != b.segment_id {
                air = None;
                continue;
            }
            match (a.snapshot.mode, b.snapshot.mode) {
                (SkierMode::Skiing, SkierMode::Airborne) => air = Some(b.record_time),
                (SkierMode::Airborne, SkierMode::Skiing) => {
                    if let Some(takeoff) = air.take()
                        && b.record_time - takeoff >= super::playback::JUMP_SECONDS
                    {
                        jumps.push(Moment::Jump {
                            takeoff,
                            landing: b.record_time,
                        });
                    }
                }
                (_, SkierMode::Crashed) => air = None,
                _ => {}
            }
        }
        jumps
    }

    fn sample(&self, now: f64) -> Option<(u32, Snapshot, Look)> {
        let end = self.poses.partition_point(|(p, _)| p.record_time <= now);
        let (a, look) = self.poses.get(end.checked_sub(1)?)?;
        if let Some((b, _)) = self.poses.get(end)
            && a.segment_id == b.segment_id
        {
            let frame = interpolate_pair(a, b, now);
            return Some((a.segment_id, frame.snapshot, *look));
        }
        // The run may end between two captures. Never freeze a departed
        // skier for the rest of the clip.
        (now - a.record_time < STEP).then(|| (a.segment_id, a.snapshot.clone(), *look))
    }
}

struct Picture {
    time: f64,
    segment: u32,
    snapshot: Snapshot,
    view: View,
    dt: f64,
    skier: Option<Shown>,
}

pub(super) struct Follow {
    jumps: Vec<Moment>,
    camera: Camera,
    animator: Animator,
    picture: Option<Picture>,
}

impl Follow {
    pub(super) fn new(mut camera: Camera, track: &Track) -> Self {
        camera.set_mode(CamMode::Chase);
        Self {
            jumps: track.jumps(),
            camera,
            animator: Animator::new(&Default::default()),
            picture: None,
        }
    }

    /// Return true for a cut. The player's own director keeps running
    /// underneath this lens so gaps and free orbit always have a subject.
    pub(super) fn step(
        &mut self,
        track: &Track,
        now: f64,
        orbit: bool,
        hill: &dyn Terrain,
    ) -> bool {
        if !orbit && self.picture.as_ref().is_some_and(|p| p.time == now) {
            return false;
        }
        let Some((segment, snapshot, look)) = (!orbit).then(|| track.sample(now)).flatten() else {
            return self.picture.take().is_some();
        };
        let elapsed = self
            .picture
            .as_ref()
            .filter(|p| p.segment == segment)
            .map(|p| now - p.time)
            .filter(|dt| (0.0..0.25).contains(dt));
        if elapsed.is_none() {
            self.camera.reset_cut();
            self.animator = Animator::new(&Default::default());
        }
        let dt = elapsed.unwrap_or(0.);
        let view = self
            .camera
            .update(&snapshot, hill, dt, Default::default(), DVec2::ZERO);
        self.animator.requested = look;
        self.picture = Some(Picture {
            time: now,
            segment,
            snapshot,
            view,
            dt,
            skier: None,
        });
        elapsed.is_none()
    }
}

impl GameSession {
    pub(crate) fn record_friend(&mut self, pose: Option<(&Snapshot, Look)>) {
        self.friend_track.record(
            self.replay_buffer.record_time(),
            self.replay_buffer.history_seconds(),
            pose,
        );
    }

    pub(super) fn offer_friend(&self) -> bool {
        // The local partner track belongs only to the current ride.
        !self.replay.previous
            && !self.on_ridge()
            && !self.lobby.shared
            && self.replay.camera.is_none()
            && self.replay.playback.friend.is_none()
            && self.replay.player.as_ref().is_some_and(|player| {
                let clip = player.clip();
                self.friend_track.poses.back().is_some_and(|(p, _)| {
                    (clip.start_time()..=clip.end_time()).contains(&p.record_time)
                })
            })
    }

    /// Whether a friend can be in the picture of a replay.
    pub(crate) fn replays_friend(&self) -> bool {
        self.screen == Screen::Replay && self.replay.playback.friend.is_some()
    }

    pub(crate) fn friend_picture(&self) -> Option<(View, &Snapshot)> {
        if self.screen != Screen::Replay || self.replay.playback.exporting() {
            return None;
        }
        let p = self.replay.playback.friend.as_ref()?.picture.as_ref()?;
        Some((p.view, &p.snapshot))
    }

    pub(crate) fn friend_status(&self) -> Option<(&'static str, &'static str)> {
        if self.replay.player.as_ref()?.is_free_orbit() {
            return None;
        }
        let follow = self.replay.playback.friend.as_ref()?;
        Some(match &follow.picture {
            Some(p) if p.snapshot.mode == SkierMode::Airborne => ("Friend", "Jump"),
            Some(_) => ("Friend", "Chase"),
            None => ("Your skier", "Friend out of view"),
        })
    }

    pub(crate) fn timeline_moments(&self) -> &[Moment] {
        if let Some(follow) = &self.replay.playback.friend
            && self.friend_status().is_some()
        {
            return &follow.jumps;
        }
        &self.replay.playback.moments
    }

    pub(crate) fn replay_friend(&mut self, fitting: Fitting) -> Option<Shown> {
        if self.screen != Screen::Replay || self.replay.playback.exporting() {
            return None;
        }
        let follow = self.replay.playback.friend.as_mut()?;
        let p = follow.picture.as_mut()?;
        let animator = &mut follow.animator;
        // Keep a paused or photographed pose still, including hair and cloth.
        if p.skier.is_none() || animator.fitting != fitting {
            animator.fitting = fitting;
            animator.air = self.ride.air();
            let pose = animator.on_hill(&p.snapshot, &*self.ride.hill, std::mem::take(&mut p.dt));
            p.skier = Some(animator.shown(pose, 1., false));
        }
        p.skier.clone()
    }
}

#[test]
fn the_friend_track_expires_and_never_joins_two_skiers() {
    let mut track = Track::default();
    track.record(0., 60., None);
    assert_eq!(track.poses.capacity(), 0);
    let look = Look::default();
    let mut s = Snapshot::default();
    for i in 0..=7200 {
        s.time = f64::from(i) / 120.;
        s.com.x = s.time;
        track.record(s.time, 60., Some((&s, look)));
    }
    assert_eq!(track.poses.len(), 1201);
    assert!((track.sample(59.975).unwrap().1.com.x - 59.975).abs() < 1e-6);
    track.record(60.03, 60., None);
    s.com.x = 61.;
    track.record(60.1, 60., Some((&s, look)));
    assert!(track.sample(60.08).is_none());
    assert_eq!(track.sample(60.1).unwrap().1.com.x, 61.);
    s.com.x = -40.;
    track.record(60.2, 60., Some((&s, look)));
    assert!(track.sample(60.17).is_none());
    track.record(121., 60., None);
    assert!(track.poses.is_empty());
}
