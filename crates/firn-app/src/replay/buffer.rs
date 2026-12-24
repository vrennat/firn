//! Fixed-rate, allocation-free ring buffer for recording a ski run for replay.
//!
//! Stores `Snapshot`s (without per-slot event heap allocations), `SimEvent`s,
//! `Thrown` spray records, and `SkiMark`s within a strict memory cap. Tracks
//! discontinuous segments (restarts, teleports, crash transitions) so playback
//! never smears across a cut.

use std::mem::size_of;

use firn_sim::math::lerp;
use firn_sim::snapshot::{SKI_NODES, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::{Parcel, SkiMark, Thrown};
use glam::DVec3;

use super::config::ReplayConfig;

/// One recorded snapshot entry inside the ring buffer.
///
/// `snapshot.events` is always kept empty so overwriting a slot performs zero
/// heap allocations; discrete events live in the companion event ring.
#[derive(Clone, Debug, Default)]
pub struct SnapshotSlot {
    /// Monotonic replay timeline timestamp, s.
    pub record_time: f64,
    /// Discontinuity segment id; interpolation never crosses segment boundaries.
    pub segment_id: u32,
    pub snapshot: Snapshot,
}

impl SnapshotSlot {
    /// Overwrites all fields in place without touching `self.snapshot.events` capacity.
    #[inline]
    fn write_from(&mut self, record_time: f64, segment_id: u32, src: &Snapshot) {
        self.record_time = record_time;
        self.segment_id = segment_id;
        let dst = &mut self.snapshot;
        dst.tick = src.tick;
        dst.time = src.time;
        dst.mode = src.mode;
        dst.pelvis = src.pelvis;
        dst.upper = src.upper;
        dst.boots = src.boots;
        dst.skis = src.skis;
        dst.ragdoll = src.ragdoll;
        dst.com = src.com;
        dst.velocity = src.velocity;
        dst.control = src.control;
        dst.events.clear();
    }
}

/// A discrete simulation event stamped onto the replay timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedEvent {
    pub record_time: f64,
    pub segment_id: u32,
    pub event: SimEvent,
}

impl Default for TimedEvent {
    fn default() -> Self {
        Self {
            record_time: 0.0,
            segment_id: 0,
            event: SimEvent::Takeoff,
        }
    }
}

/// A thrown spray parcel stamped onto the replay timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedThrown {
    pub record_time: f64,
    pub segment_id: u32,
    pub thrown: Thrown,
}

impl Default for TimedThrown {
    fn default() -> Self {
        Self {
            record_time: 0.0,
            segment_id: 0,
            thrown: Thrown {
                parcel: Parcel {
                    position: DVec3::ZERO,
                    velocity: DVec3::ZERO,
                    mass: 0.0,
                    density: 0.0,
                    age: 0.0,
                },
                edge: [DVec3::ZERO; 2],
                previous_edge: [DVec3::ZERO; 2],
                span: 0.0,
            },
        }
    }
}

/// A ski mark slice stamped onto the replay timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimedMark {
    pub record_time: f64,
    pub segment_id: u32,
    pub mark: SkiMark,
}

/// Fixed-capacity ring buffer with pre-allocated storage and zero steady-state allocation.
#[derive(Clone, Debug)]
struct FixedRing<T> {
    slots: Vec<T>,
    /// Index of the oldest element.
    head: usize,
    /// Number of valid elements (`0..=slots.len()`).
    len: usize,
}

impl<T: Default + Clone> FixedRing<T> {
    fn with_capacity(cap: usize) -> Self {
        Self {
            slots: vec![T::default(); cap],
            head: 0,
            len: 0,
        }
    }

    #[inline]
    fn capacity(&self) -> usize {
        self.slots.len()
    }

    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// Returns a mutable reference to the next write slot without allocating.
    #[inline]
    fn push_slot(&mut self) -> &mut T {
        let cap = self.slots.len();
        let idx = if self.len < cap {
            let i = (self.head + self.len) % cap;
            self.len += 1;
            i
        } else {
            let i = self.head;
            self.head = (self.head + 1) % cap;
            i
        };
        &mut self.slots[idx]
    }

    #[inline]
    fn push_copy(&mut self, value: T)
    where
        T: Copy,
    {
        if self.capacity() > 0 {
            *self.push_slot() = value;
        }
    }

    #[inline]
    fn get(&self, logical_idx: usize) -> Option<&T> {
        if logical_idx >= self.len {
            return None;
        }
        Some(&self.slots[(self.head + logical_idx) % self.slots.len()])
    }

    #[inline]
    fn back(&self) -> Option<&T> {
        if self.len == 0 {
            None
        } else {
            self.get(self.len - 1)
        }
    }

    #[inline]
    fn front(&self) -> Option<&T> {
        self.get(0)
    }

    /// Removes oldest entries while `predicate(oldest)` returns true.
    fn drop_oldest_while(&mut self, mut predicate: impl FnMut(&T) -> bool) {
        let cap = self.slots.len();
        while self.len > 0 && predicate(&self.slots[self.head]) {
            self.head = (self.head + 1) % cap;
            self.len -= 1;
        }
    }

    fn iter(&self) -> FixedRingIter<'_, T> {
        FixedRingIter { ring: self, pos: 0 }
    }
}

struct FixedRingIter<'a, T> {
    ring: &'a FixedRing<T>,
    pos: usize,
}

impl<'a, T: Default + Clone> Iterator for FixedRingIter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.ring.get(self.pos)?;
        self.pos += 1;
        Some(item)
    }
}

/// Memory layout breakdown reported by [`ReplayBuffer::memory_usage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferMemory {
    pub snapshot_bytes: usize,
    pub event_bytes: usize,
    pub spray_bytes: usize,
    pub mark_bytes: usize,
    pub total_bytes: usize,
    pub cap_bytes: usize,
    pub snapshot_capacity: usize,
    pub event_capacity: usize,
    pub spray_capacity: usize,
    pub mark_capacity: usize,
}

/// Result of sampling a recorded timeline at an arbitrary time.
#[derive(Clone, Debug)]
pub struct SampledFrame {
    pub record_time: f64,
    pub segment_id: u32,
    /// True if the queried time fell directly on a discontinuity boundary.
    pub crossed_cut: bool,
    pub snapshot: Snapshot,
}

/// Rolling fixed-rate recorder with a hard memory cap and zero steady-state allocations.
#[derive(Clone, Debug)]
pub struct ReplayBuffer {
    duration_s: f64,
    sample_dt: f64,
    hard_cap_bytes: usize,
    teleport_margin_m: f64,
    max_plausible_speed_ms: f64,

    snapshots: FixedRing<SnapshotSlot>,
    events: FixedRing<TimedEvent>,
    spray: FixedRing<TimedThrown>,
    marks: FixedRing<TimedMark>,

    /// Monotonic recording clock, s.
    record_time: f64,
    /// Last sim snapshot timestamp seen by [`Self::record`].
    last_sim_time: Option<f64>,
    /// Next sample deadline, independent of tick rounding.
    next_sample_record_time: Option<f64>,
    last_pos: Option<DVec3>,
    last_mode: Option<SkierMode>,
    segment_id: u32,
}

impl ReplayBuffer {
    /// Allocates all ring storage up front within `config.hard_memory_cap_bytes`.
    pub fn new(config: &ReplayConfig) -> Self {
        let duration_s = config.duration_s.max(1.0);
        let sample_hz = config.sample_hz.clamp(15, 240);
        let sample_dt = 1.0 / f64::from(sample_hz);
        let cap = config.hard_memory_cap_bytes;
        let snap_sz = size_of::<SnapshotSlot>();
        let event_sz = size_of::<TimedEvent>();
        let spray_sz = size_of::<TimedThrown>();
        let mark_sz = size_of::<TimedMark>();

        // Keep room for events and effects if at least two poses still fit.
        let reserve =
            (32 * event_sz + 64 * spray_sz + 64 * mark_sz).min(cap.saturating_sub(2 * snap_sz));
        let requested = (duration_s * f64::from(sample_hz)).ceil() as usize;
        let snap_cap = requested.saturating_add(4).min((cap - reserve) / snap_sz);
        let mut remaining = cap - snap_cap * snap_sz;
        let event_cap = config.max_events.min(remaining / event_sz);
        remaining -= event_cap * event_sz;
        let spray_bytes = config.max_spray.saturating_mul(spray_sz);
        let mark_bytes = config.max_marks.saturating_mul(mark_sz);
        let ratio = (remaining as f64 / (spray_bytes as f64 + mark_bytes as f64).max(1.0)).min(1.0);
        let spray_cap = ((config.max_spray as f64 * ratio) as usize).min(remaining / spray_sz);
        remaining -= spray_cap * spray_sz;
        let mark_cap = config.max_marks.min(remaining / mark_sz);

        Self {
            duration_s,
            sample_dt,
            hard_cap_bytes: cap,
            teleport_margin_m: config.teleport_margin_m.max(0.5),
            max_plausible_speed_ms: config.max_plausible_speed_ms.max(20.0),
            snapshots: FixedRing::with_capacity(snap_cap),
            events: FixedRing::with_capacity(event_cap),
            spray: FixedRing::with_capacity(spray_cap),
            marks: FixedRing::with_capacity(mark_cap),
            record_time: 0.0,
            last_sim_time: None,
            next_sample_record_time: None,
            last_pos: None,
            last_mode: None,
            segment_id: 0,
        }
    }

    pub fn memory_usage(&self) -> BufferMemory {
        let snapshot_bytes = self.snapshots.capacity() * size_of::<SnapshotSlot>();
        let event_bytes = self.events.capacity() * size_of::<TimedEvent>();
        let spray_bytes = self.spray.capacity() * size_of::<TimedThrown>();
        let mark_bytes = self.marks.capacity() * size_of::<TimedMark>();
        BufferMemory {
            snapshot_bytes,
            event_bytes,
            spray_bytes,
            mark_bytes,
            total_bytes: snapshot_bytes + event_bytes + spray_bytes + mark_bytes,
            cap_bytes: self.hard_cap_bytes,
            snapshot_capacity: self.snapshots.capacity(),
            event_capacity: self.events.capacity(),
            spray_capacity: self.spray.capacity(),
            mark_capacity: self.marks.capacity(),
        }
    }

    pub fn clear(&mut self) {
        self.snapshots.clear();
        self.events.clear();
        self.spray.clear();
        self.marks.clear();
        self.record_time = 0.0;
        self.last_sim_time = None;
        self.next_sample_record_time = None;
        self.last_pos = None;
        self.last_mode = None;
        self.segment_id = 0;
    }

    pub fn sample_dt(&self) -> f64 {
        self.sample_dt
    }

    pub fn duration_s(&self) -> f64 {
        self.duration_s
    }

    pub fn snapshot_count(&self) -> usize {
        self.snapshots.len()
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn spray_count(&self) -> usize {
        self.spray.len()
    }

    pub fn mark_count(&self) -> usize {
        self.marks.len()
    }

    pub fn current_segment_id(&self) -> u32 {
        self.segment_id
    }

    /// Covered `[start, end]` interval on the monotonic recording timeline.
    pub fn time_range(&self) -> Option<(f64, f64)> {
        let first = self.snapshots.front()?.record_time;
        let last = self.snapshots.back()?.record_time;
        Some((first, last))
    }

    /// Records a simulation snapshot together with newly drained spray and ski marks.
    ///
    /// Performs **zero heap allocations** in steady state.
    pub fn record(&mut self, snap: &Snapshot, thrown: &[Thrown], marks: &[SkiMark]) {
        if self.snapshots.capacity() == 0 {
            return;
        }
        let pos = snapshot_anchor(snap);
        let mut is_cut = false;
        let has_restart = snap.events.iter().any(|e| matches!(e, SimEvent::Restart));

        if let Some(prev_sim_t) = self.last_sim_time {
            let raw_dt = snap.time - prev_sim_t;
            if has_restart || raw_dt < -1e-9 {
                is_cut = true;
                // Advance monotonic timeline slightly so the new segment sorts strictly after the old one.
                self.record_time += self.sample_dt.min(1e-3);
            } else {
                let dt = raw_dt.min(0.25);
                self.record_time += dt;
                if let Some(prev_pos) = self.last_pos {
                    let jump = (pos - prev_pos).length();
                    let max_step = dt * self.max_plausible_speed_ms + self.teleport_margin_m;
                    if jump > max_step {
                        is_cut = true;
                    }
                }
            }
            if let Some(prev_mode) = self.last_mode
                && ((prev_mode == SkierMode::Crashed) != (snap.mode == SkierMode::Crashed))
            {
                is_cut = true;
            }
        } else {
            self.record_time = 0.0;
        }

        if is_cut {
            self.segment_id = self.segment_id.wrapping_add(1);
        }

        let t = self.record_time;
        let seg = self.segment_id;

        // Always capture discrete events, spray and marks regardless of snapshot rate decimation.
        for &event in &snap.events {
            self.events.push_copy(TimedEvent {
                record_time: t,
                segment_id: seg,
                event,
            });
        }
        for &item in thrown {
            self.spray.push_copy(TimedThrown {
                record_time: t,
                segment_id: seg,
                thrown: item,
            });
        }
        self.record_marks(marks);

        // Fixed-rate snapshot capture, always forcing an exact frame on a cut or mode change.
        let mode_changed = self.last_mode.is_some_and(|m| m != snap.mode);
        let due = match self.next_sample_record_time {
            None => true,
            Some(next) => is_cut || mode_changed || t >= next - 1e-9,
        };
        if due {
            self.snapshots.push_slot().write_from(t, seg, snap);
            let next = self.next_sample_record_time.unwrap_or(t);
            if is_cut || t >= next - 1e-9 {
                let base = if is_cut || t - next >= self.sample_dt {
                    t
                } else {
                    next
                };
                self.next_sample_record_time = Some(base + self.sample_dt);
            }
        }

        self.last_sim_time = Some(snap.time);
        self.last_pos = Some(pos);
        self.last_mode = Some(snap.mode);

        // Trim entries older than `duration_s` so the ring stays strictly bounded to the window.
        let cutoff = t - self.duration_s;
        if cutoff > 0.0 {
            if self.snapshots.len() > 2 {
                self.snapshots.drop_oldest_while(|s| s.record_time < cutoff);
            }
            self.events.drop_oldest_while(|e| e.record_time < cutoff);
            self.spray.drop_oldest_while(|s| s.record_time < cutoff);
            self.marks.drop_oldest_while(|m| m.record_time < cutoff);
        }
    }

    pub(crate) fn record_time(&self) -> f64 {
        self.record_time
    }

    /// Records spray parcels drained after a frame of physics ticks, spreading
    /// timestamps across `(start_time, self.record_time]` within the existing
    /// pre-allocated ring budget.
    pub(crate) fn record_spray_span(&mut self, start_time: f64, thrown: &[Thrown]) {
        if thrown.is_empty() || self.spray.capacity() == 0 {
            return;
        }
        let end_time = self.record_time;
        let seg = self.segment_id;
        let lo = start_time.min(end_time);
        let n = thrown.len();
        for (i, &item) in thrown.iter().enumerate() {
            let frac = (i + 1) as f64 / n as f64;
            let t = lo + (end_time - lo) * frac;
            self.spray.push_copy(TimedThrown {
                record_time: t,
                segment_id: seg,
                thrown: item,
            });
        }
        let cutoff = end_time - self.duration_s;
        if cutoff > 0.0 {
            self.spray.drop_oldest_while(|s| s.record_time < cutoff);
        }
    }

    /// Renderer drains marks once per draw, after the last physics tick.
    pub(crate) fn record_marks(&mut self, marks: &[SkiMark]) {
        for &mark in marks {
            self.marks.push_copy(TimedMark {
                record_time: self.record_time,
                segment_id: self.segment_id,
                mark,
            });
        }
    }

    /// Records marks drained after a frame of physics ticks, spreading
    /// timestamps across `(start_time, self.record_time]` so slow-mo replay
    /// lays grooves smoothly behind the skis.
    pub(crate) fn record_marks_span(&mut self, start_time: f64, marks: &[SkiMark]) {
        if marks.is_empty() || self.marks.capacity() == 0 {
            return;
        }
        let end_time = self.record_time;
        let seg = self.segment_id;
        let lo = start_time.min(end_time);
        let n = marks.len();
        for (i, &mark) in marks.iter().enumerate() {
            let frac = (i + 1) as f64 / n as f64;
            let t = lo + (end_time - lo) * frac;
            self.marks.push_copy(TimedMark {
                record_time: t,
                segment_id: seg,
                mark,
            });
        }
        let cutoff = end_time - self.duration_s;
        if cutoff > 0.0 {
            self.marks.drop_oldest_while(|m| m.record_time < cutoff);
        }
    }

    /// Returns marks from the latest continuous segment within `radius` m (XZ)
    /// of `center_xz`, preserving chronological order for groove backfill.
    pub(crate) fn recent_marks_near(&self, center_xz: glam::DVec2, radius: f64) -> Vec<SkiMark> {
        let r2 = radius * radius;
        let seg = self.segment_id;
        self.marks
            .iter()
            .filter(|m| {
                m.segment_id == seg
                    && (glam::DVec2::new(m.mark.position.x, m.mark.position.z) - center_xz)
                        .length_squared()
                        <= r2
            })
            .map(|m| m.mark)
            .collect()
    }

    /// Samples an interpolated snapshot at `record_time` using [`Snapshot::mix`].
    /// Never interpolates across a restart, teleport or crash boundary.
    pub fn sample_snapshot(&self, record_time: f64) -> Option<SampledFrame> {
        let len = self.snapshots.len();
        if len == 0 {
            return None;
        }
        if len == 1 {
            let s = self.snapshots.get(0)?;
            return Some(SampledFrame {
                record_time: s.record_time,
                segment_id: s.segment_id,
                crossed_cut: false,
                snapshot: s.snapshot.clone(),
            });
        }

        let first = self.snapshots.get(0)?;
        if record_time <= first.record_time {
            return Some(SampledFrame {
                record_time: first.record_time,
                segment_id: first.segment_id,
                crossed_cut: false,
                snapshot: first.snapshot.clone(),
            });
        }
        let last = self.snapshots.get(len - 1)?;
        if record_time >= last.record_time {
            return Some(SampledFrame {
                record_time: last.record_time,
                segment_id: last.segment_id,
                crossed_cut: false,
                snapshot: last.snapshot.clone(),
            });
        }

        // Binary search for the first slot with `slot.record_time >= record_time`.
        let mut lo = 0usize;
        let mut hi = len - 1;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.snapshots.get(mid)?.record_time < record_time {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let b = self.snapshots.get(lo)?;
        let a = self.snapshots.get(lo.saturating_sub(1))?;
        Some(interpolate_pair(a, b, record_time))
    }

    /// Freezes the entire currently buffered window into an immutable [`ReplayClip`].
    pub fn freeze_clip(&self) -> ReplayClip {
        self.freeze(None)
    }

    /// Include the terminal pose so events after the last sample remain reachable.
    pub(crate) fn freeze_through(&self, current: &Snapshot) -> ReplayClip {
        let tail = self
            .snapshots
            .back()
            .filter(|last| {
                last.record_time < self.record_time && self.last_sim_time == Some(current.time)
            })
            .map(|_| current);
        self.freeze(tail)
    }

    fn freeze(&self, tail: Option<&Snapshot>) -> ReplayClip {
        let mut snapshots = Vec::with_capacity(self.snapshots.len() + usize::from(tail.is_some()));
        snapshots.extend(self.snapshots.iter().cloned());
        if let Some(snapshot) = tail {
            let mut slot = SnapshotSlot::default();
            slot.write_from(self.record_time, self.segment_id, snapshot);
            snapshots.push(slot);
        }
        let events: Vec<TimedEvent> = self.events.iter().copied().collect();
        let spray: Vec<TimedThrown> = self.spray.iter().copied().collect();
        let marks: Vec<TimedMark> = self.marks.iter().copied().collect();
        ReplayClip {
            snapshots,
            events,
            spray,
            marks,
        }
    }

    /// Freezes only the latest continuous run segment (e.g. since the last Restart/teleport).
    pub fn freeze_latest_segment(&self) -> ReplayClip {
        let Some(last) = self.snapshots.back() else {
            return ReplayClip::default();
        };
        let seg = last.segment_id;
        ReplayClip {
            snapshots: self
                .snapshots
                .iter()
                .filter(|s| s.segment_id == seg)
                .cloned()
                .collect(),
            events: self
                .events
                .iter()
                .copied()
                .filter(|e| e.segment_id == seg)
                .collect(),
            spray: self
                .spray
                .iter()
                .copied()
                .filter(|s| s.segment_id == seg)
                .collect(),
            marks: self
                .marks
                .iter()
                .copied()
                .filter(|m| m.segment_id == seg)
                .collect(),
        }
    }
}

/// Immutable frozen clip used by [`crate::replay::Director`] and [`crate::replay::ReplayPlayer`].
#[derive(Clone, Debug, Default)]
pub struct ReplayClip {
    pub snapshots: Vec<SnapshotSlot>,
    pub events: Vec<TimedEvent>,
    pub spray: Vec<TimedThrown>,
    pub marks: Vec<TimedMark>,
}

impl ReplayClip {
    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    pub fn start_time(&self) -> f64 {
        self.snapshots.first().map_or(0.0, |s| s.record_time)
    }

    pub fn end_time(&self) -> f64 {
        self.snapshots.last().map_or(0.0, |s| s.record_time)
    }

    pub fn duration(&self) -> f64 {
        (self.end_time() - self.start_time()).max(0.0)
    }

    /// Samples an interpolated snapshot at `record_time` without smearing across segment cuts.
    pub fn sample_snapshot(&self, record_time: f64) -> Option<SampledFrame> {
        let len = self.snapshots.len();
        if len == 0 {
            return None;
        }
        if len == 1 || record_time <= self.snapshots[0].record_time {
            let s = &self.snapshots[0];
            return Some(SampledFrame {
                record_time: s.record_time,
                segment_id: s.segment_id,
                crossed_cut: false,
                snapshot: s.snapshot.clone(),
            });
        }
        let last = &self.snapshots[len - 1];
        if record_time >= last.record_time {
            return Some(SampledFrame {
                record_time: last.record_time,
                segment_id: last.segment_id,
                crossed_cut: false,
                snapshot: last.snapshot.clone(),
            });
        }
        let idx = self
            .snapshots
            .partition_point(|s| s.record_time < record_time)
            .clamp(1, len - 1);
        Some(interpolate_pair(
            &self.snapshots[idx - 1],
            &self.snapshots[idx],
            record_time,
        ))
    }

    /// Returns events in `(t_start, t_end]` matching `segment_id`.
    pub fn events_in(&self, t_start: f64, t_end: f64, segment_id: u32) -> Vec<TimedEvent> {
        self.events
            .iter()
            .copied()
            .filter(|e| {
                e.segment_id == segment_id && e.record_time > t_start && e.record_time <= t_end
            })
            .collect()
    }

    /// Returns thrown spray parcels in `(t_start, t_end]` matching `segment_id`.
    pub fn spray_in(&self, t_start: f64, t_end: f64, segment_id: u32) -> Vec<TimedThrown> {
        self.spray
            .iter()
            .copied()
            .filter(|s| {
                s.segment_id == segment_id && s.record_time > t_start && s.record_time <= t_end
            })
            .collect()
    }

    /// Returns ski marks laid down up to `record_time` in `segment_id`.
    pub fn marks_up_to(&self, record_time: f64, segment_id: u32) -> Vec<SkiMark> {
        self.marks
            .iter()
            .filter(|m| m.segment_id == segment_id && m.record_time <= record_time)
            .map(|m| m.mark)
            .collect()
    }

    /// Returns ski marks laid down in `(t_start, t_end]` in `segment_id`.
    pub fn marks_in(&self, t_start: f64, t_end: f64, segment_id: u32) -> Vec<SkiMark> {
        self.marks
            .iter()
            .filter(|m| {
                m.segment_id == segment_id && m.record_time > t_start && m.record_time <= t_end
            })
            .map(|m| m.mark)
            .collect()
    }
}

/// Primary world-space anchor used for teleport detection and camera targeting.
#[inline]
pub fn snapshot_anchor(snap: &Snapshot) -> DVec3 {
    if snap.mode == SkierMode::Crashed && snap.ragdoll[0].p.length_squared() > 1e-6 {
        snap.ragdoll[0].p
    } else if snap.com.length_squared() > 1e-6 {
        snap.com
    } else {
        snap.pelvis.p
    }
}

/// Interpolates between two adjacent slots using [`Snapshot::mix`], snapping cleanly across cuts.
fn interpolate_pair(a: &SnapshotSlot, b: &SnapshotSlot, record_time: f64) -> SampledFrame {
    let dt = b.record_time - a.record_time;
    let alpha = if dt > 1e-9 {
        ((record_time - a.record_time) / dt).clamp(0.0, 1.0)
    } else {
        1.0
    };

    // Never smear across a restart, teleport, or crash/ragdoll transition.
    if a.segment_id != b.segment_id || a.snapshot.mode != b.snapshot.mode {
        let chosen = if record_time >= b.record_time { b } else { a };
        return SampledFrame {
            record_time: chosen.record_time,
            segment_id: chosen.segment_id,
            crossed_cut: true,
            snapshot: chosen.snapshot.clone(),
        };
    }

    let mut mixed = a.snapshot.mix(&b.snapshot, alpha);
    // Smoothly interpolate ski bend nodes and telemetry so slow-motion flex stays fluid.
    for i in 0..2 {
        let sa = &a.snapshot.skis[i];
        let sb = &b.snapshot.skis[i];
        let out = &mut mixed.skis[i];
        for j in 0..SKI_NODES {
            out.nodes[j].s = lerp(sa.nodes[j].s, sb.nodes[j].s, alpha);
            out.nodes[j].height = lerp(sa.nodes[j].height, sb.nodes[j].height, alpha);
            out.nodes[j].twist = lerp(sa.nodes[j].twist, sb.nodes[j].twist, alpha);
        }
        out.edge_angle = lerp(sa.edge_angle, sb.edge_angle, alpha);
        out.load = lerp(sa.load, sb.load, alpha);
        out.side_force = lerp(sa.side_force, sb.side_force, alpha);
        out.slip_speed = lerp(sa.slip_speed, sb.slip_speed, alpha);
        out.slip_angle = lerp(sa.slip_angle, sb.slip_angle, alpha);
        out.sinkage = lerp(sa.sinkage, sb.sinkage, alpha);
        out.grip_used = lerp(sa.grip_used, sb.grip_used, alpha);
        out.spray_rate = lerp(sa.spray_rate, sb.spray_rate, alpha);
        out.hardness = lerp(sa.hardness, sb.hardness, alpha);
    }

    SampledFrame {
        record_time,
        segment_id: a.segment_id,
        crossed_cut: false,
        snapshot: mixed,
    }
}
