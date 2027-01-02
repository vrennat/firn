//! Fixed-rate, hard-capped ring buffer for recording a ski run for replay.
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
    /// Overwrites everything but the events, which keep their capacity.
    #[inline]
    pub(crate) fn write_from(&mut self, record_time: f64, segment_id: u32, src: &Snapshot) {
        self.record_time = record_time;
        self.segment_id = segment_id;
        // By name and without `..`, so that a new field cannot be forgotten here.
        let &Snapshot {
            tick,
            time,
            mode,
            pelvis,
            upper,
            boots,
            skis,
            ragdoll,
            com,
            velocity,
            control,
            grind,
            trick,
            rise,
            events: _,
        } = src;
        let mut events = std::mem::take(&mut self.snapshot.events);
        events.clear();
        self.snapshot = Snapshot {
            tick,
            time,
            mode,
            pelvis,
            upper,
            boots,
            skis,
            ragdoll,
            com,
            velocity,
            control,
            grind,
            trick,
            rise,
            events,
        };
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

/// Fixed-limit ring buffer with zero allocation once its storage has filled.
#[derive(Clone, Debug)]
struct FixedRing<T> {
    slots: Vec<T>,
    #[cfg(not(target_arch = "wasm32"))]
    limit: usize,
    /// Index of the oldest element.
    head: usize,
    /// Number of valid elements (`0..=slots.len()`).
    len: usize,
}

impl<T: Default + Clone> FixedRing<T> {
    fn new(limit: usize, lazy: bool) -> Self {
        Self {
            slots: vec![T::default(); if lazy { 0 } else { limit }],
            #[cfg(not(target_arch = "wasm32"))]
            limit,
            head: 0,
            len: 0,
        }
    }

    #[inline]
    fn capacity(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.limit
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.slots.len()
        }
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

    /// Returns the next write slot, growing storage only on first use.
    #[inline]
    fn push_slot(&mut self) -> &mut T {
        #[cfg(not(target_arch = "wasm32"))]
        if self.len == self.slots.len() && self.len < self.limit {
            self.slots.rotate_left(self.head);
            self.head = 0;
            let size = self.len.saturating_mul(2).max(128).min(self.limit);
            self.slots.reserve_exact(size - self.len);
            self.slots.resize(size, T::default());
        }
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

    #[cfg(test)]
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
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferMemory {
    pub snapshot_bytes: usize,
    pub event_bytes: usize,
    pub spray_bytes: usize,
    pub mark_bytes: usize,
    pub total_bytes: usize,
    pub allocated_bytes: usize,
    pub snapshot_capacity: usize,
    pub event_capacity: usize,
    pub spray_capacity: usize,
    pub mark_capacity: usize,
}

/// Result of sampling a recorded timeline at an arbitrary time.
#[derive(Clone, Debug)]
pub struct SampledFrame {
    pub segment_id: u32,
    pub snapshot: Snapshot,
}

/// Rolling fixed-rate recorder with a hard memory cap and zero steady-state allocations.
#[derive(Clone, Debug)]
pub struct ReplayBuffer {
    duration_s: f64,
    sample_dt: f64,
    teleport_margin_m: f64,
    max_plausible_speed_ms: f64,

    snapshots: FixedRing<SnapshotSlot>,
    /// Latest skipped tick. A takeoff or landing needs both sides of the transition.
    skipped: SnapshotSlot,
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
    #[cfg(any(test, target_arch = "wasm32"))]
    pub fn new(config: &ReplayConfig) -> Self {
        Self::with_config(config, false)
    }

    /// Live skiing can grow into a minute of native history at the usual pose rate.
    /// The browser keeps the existing recorder and budget.
    pub(crate) fn for_skiing(config: &ReplayConfig) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::with_config(
                &ReplayConfig {
                    duration_s: 60.,
                    // Room for 120 Hz poses, mode transitions and a minute of
                    // tracks at the ordinary rate of about 1,300 marks per second.
                    hard_memory_cap_bytes: 36 * 1024 * 1024,
                    max_marks: 98_304,
                    ..config.clone()
                },
                true,
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self::new(config)
        }
    }

    fn with_config(config: &ReplayConfig, lazy: bool) -> Self {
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
        remaining -= mark_cap * mark_sz;
        // The sim needs 120 ms off the snow to register a jump. Allow one
        // extra tick before each takeoff and landing, using only space left
        // after the original pose, event, spray and track budgets.
        let edges = (duration_s * 2. / 0.12).ceil() as usize;
        let snap_cap = snap_cap + edges.min(remaining / snap_sz);

        Self {
            duration_s,
            sample_dt,
            teleport_margin_m: config.teleport_margin_m.max(0.5),
            max_plausible_speed_ms: config.max_plausible_speed_ms.max(20.0),
            snapshots: FixedRing::new(snap_cap, lazy),
            skipped: SnapshotSlot::default(),
            events: FixedRing::new(event_cap, lazy),
            spray: FixedRing::new(spray_cap, lazy),
            marks: FixedRing::new(mark_cap, lazy),
            record_time: 0.0,
            last_sim_time: None,
            next_sample_record_time: None,
            last_pos: None,
            last_mode: None,
            segment_id: 0,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn history_seconds(&self) -> f64 {
        self.duration_s
    }

    #[cfg(test)]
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
            allocated_bytes: self.snapshots.slots.capacity() * size_of::<SnapshotSlot>()
                + self.events.slots.capacity() * size_of::<TimedEvent>()
                + self.spray.slots.capacity() * size_of::<TimedThrown>()
                + self.marks.slots.capacity() * size_of::<TimedMark>(),
            snapshot_capacity: self.snapshots.capacity(),
            event_capacity: self.events.capacity(),
            spray_capacity: self.spray.capacity(),
            mark_capacity: self.marks.capacity(),
        }
    }

    pub fn clear(&mut self) {
        self.snapshots.clear();
        self.skipped.record_time = f64::NEG_INFINITY;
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

    #[cfg(test)]
    pub fn spray_count(&self) -> usize {
        self.spray.len()
    }

    #[cfg(test)]
    pub fn mark_count(&self) -> usize {
        self.marks.len()
    }

    /// Covered `[start, end]` interval on the monotonic recording timeline.
    #[cfg(test)]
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
            // There is no interpolation between modes. Keep the last tick of
            // the old mode too, so the skier and camera don't stop for a full
            // recording interval before takeoff or touchdown.
            if mode_changed
                && !is_cut
                && let Some(last) = self.snapshots.back()
                && last.record_time < self.skipped.record_time
                && self.skipped.record_time < t
            {
                std::mem::swap(self.snapshots.push_slot(), &mut self.skipped);
            }
            // A swapped-out slot can belong to a previous run. Only a new
            // skipped tick may supply a pose for the next transition.
            self.skipped.record_time = f64::NEG_INFINITY;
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
        } else {
            self.skipped.write_from(t, seg, snap);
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

    /// Stamp the frame's batches with the same relative times as live skiing.
    pub(crate) fn record_spray(&mut self, items: &[(f64, Thrown)]) {
        let Some(now) = self.last_sim_time else {
            return;
        };
        for &(time, thrown) in items {
            let record_time = (self.record_time - (now - time)).max(0.);
            // A frame may span a crash. Every cut has an exact snapshot,
            // so the last sample at or before the release identifies its shot.
            let segment_id = (0..self.snapshots.len())
                .rev()
                .filter_map(|i| self.snapshots.get(i))
                .find(|s| s.record_time <= record_time + 1e-9)
                .map_or(self.segment_id, |s| s.segment_id);
            self.spray.push_copy(TimedThrown {
                record_time,
                segment_id,
                thrown,
            });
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

    /// Freezes the entire currently buffered window into an immutable [`ReplayClip`].
    #[cfg(test)]
    pub fn freeze_clip(&self) -> ReplayClip {
        self.freeze(None)
    }

    pub(crate) fn recorded_seconds(&self) -> f64 {
        self.snapshots
            .get(0)
            .map_or(0., |first| self.record_time - first.record_time)
    }

    /// When the last tick wasn't due for sampling, it is still in the spare slot.
    pub(crate) fn freeze_recorded(&self) -> ReplayClip {
        self.freeze_through(&self.skipped.snapshot)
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
        #[cfg(not(target_arch = "wasm32"))]
        let (spray, marks) = {
            let (mut spray, mut marks) = (spray, marks);
            // Batches can be timestamped after the tick that released them.
            // Keep same-time items in recording order when arranging the tape.
            if !spray.is_sorted_by(|a, b| a.record_time <= b.record_time) {
                spray.sort_by(|a, b| a.record_time.total_cmp(&b.record_time));
            }
            if !marks.is_sorted_by(|a, b| a.record_time <= b.record_time) {
                marks.sort_by(|a, b| a.record_time.total_cmp(&b.record_time));
            }
            (spray, marks)
        };
        ReplayClip {
            snapshots,
            events,
            spray,
            marks,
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

    /// Samples an interpolated snapshot at `record_time` without smearing across segment cuts.
    pub fn sample_snapshot(&self, record_time: f64) -> Option<SampledFrame> {
        let len = self.snapshots.len();
        if len == 0 {
            return None;
        }
        if len == 1 || record_time <= self.snapshots[0].record_time {
            let s = &self.snapshots[0];
            return Some(SampledFrame {
                segment_id: s.segment_id,
                snapshot: s.snapshot.clone(),
            });
        }
        let last = &self.snapshots[len - 1];
        if record_time >= last.record_time {
            return Some(SampledFrame {
                segment_id: last.segment_id,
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

    /// Returns thrown spray parcels in `(t_start, t_end]` matching `segment_id`.
    pub fn spray_in(&self, t_start: f64, t_end: f64, segment_id: u32) -> Vec<TimedThrown> {
        #[cfg(not(target_arch = "wasm32"))]
        let items = time_slice(&self.spray, t_start, t_end, |s| s.record_time);
        #[cfg(target_arch = "wasm32")]
        let items = &self.spray;
        items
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
        #[cfg(not(target_arch = "wasm32"))]
        let items = time_slice(&self.marks, t_start, t_end, |m| m.record_time);
        #[cfg(target_arch = "wasm32")]
        let items = &self.marks;
        items
            .iter()
            .filter(|m| {
                m.segment_id == segment_id && m.record_time > t_start && m.record_time <= t_end
            })
            .map(|m| m.mark)
            .collect()
    }
}

/// Limit each playback tick to the records it actually crosses, even at slow speed.
#[cfg(not(target_arch = "wasm32"))]
fn time_slice<T>(items: &[T], start: f64, end: f64, time: impl Fn(&T) -> f64) -> &[T] {
    let lo = items.partition_point(|item| time(item) <= start);
    let hi = items.partition_point(|item| time(item) <= end);
    items.get(lo..hi).unwrap_or_default()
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
pub(crate) fn interpolate_pair(
    a: &SnapshotSlot,
    b: &SnapshotSlot,
    record_time: f64,
) -> SampledFrame {
    let dt = b.record_time - a.record_time;
    let alpha = if dt > 1e-9 {
        ((record_time - a.record_time) / dt).clamp(0.0, 1.0)
    } else {
        1.0
    };

    // Never smear across a restart, teleport, or crash/ragdoll transition.
    if record_time >= b.record_time
        || a.segment_id != b.segment_id
        || a.snapshot.mode != b.snapshot.mode
    {
        let chosen = if record_time >= b.record_time { b } else { a };
        return SampledFrame {
            segment_id: chosen.segment_id,
            snapshot: chosen.snapshot.clone(),
        };
    }

    let mut mixed = a.snapshot.mix(&b.snapshot, alpha);
    // At 0.3× a 120 Hz recording supplies only 36 balance samples a second.
    // Blend the solved posture with the body. Leave raw right-stick inputs,
    // pole contact and the wrapping push phase on their recorded samples.
    let (from, to) = (&a.snapshot.control, &b.snapshot.control);
    let control = &mut mixed.control;
    control.edge_target = lerp(from.edge_target, to.edge_target, alpha);
    control.stance = lerp(from.stance, to.stance, alpha);
    control.effort = lerp(from.effort, to.effort, alpha);
    control.tuck = lerp(from.tuck, to.tuck, alpha);
    control.stick = lerp(from.stick, to.stick, alpha);
    for i in 0..2 {
        control.leg_extension[i] = lerp(from.leg_extension[i], to.leg_extension[i], alpha);
    }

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
        segment_id: a.segment_id,
        snapshot: mixed,
    }
}
