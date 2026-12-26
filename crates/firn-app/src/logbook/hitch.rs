//! Last-240-frame timing ring buffer (`HitchTracker`): records unclamped real frame
//! times (never cut off at 50 ms) split across drawable wait (`get_current_texture`),
//! GPU work, OS event loop, and our own CPU stages.
//!
//! Emits one raw-numbers line for a slow frame (`hitch`, > 1.8x usual) and one for
//! the end of a slow stretch (`slow_stretch`, >= 0.5 s at >= 1.25x usual), at most
//! 1/s and 200/session. Interpretation lives in one place (`xtask/src/logs.rs`).

use std::fmt::Write as _;

use super::format::push_kv;
use crate::timing::NAMES as PASS_NAMES;

pub const RING_LEN: usize = 240;
pub const MAX_REPORTS_PER_SESSION: u32 = 200;
pub const MIN_REPORT_GAP_MS: u64 = 1000;

pub const EV_PLACE_LOADED: u8 = 1 << 0;
pub const EV_SHADER_MADE: u8 = 1 << 1;
pub const EV_TEXTURE_RESIZED: u8 = 1 << 2;
pub const EV_SCREEN_CHANGED: u8 = 1 << 3;

fn format_events(bits: u8, snow_tiles: u16) -> String {
    let mut out = String::new();
    if snow_tiles > 0 {
        let _ = write!(out, "snow_tiles:{snow_tiles}");
    }
    for (bit, name) in [
        (EV_PLACE_LOADED, "place_loaded"),
        (EV_SHADER_MADE, "shader_made"),
        (EV_TEXTURE_RESIZED, "texture_resized"),
        (EV_SCREEN_CHANGED, "screen_changed"),
    ] {
        if (bits & bit) != 0 {
            if !out.is_empty() {
                out.push(',');
            }
            out.push_str(name);
        }
    }
    if out.is_empty() { "none".into() } else { out }
}

/// Real-time breakdown of one rendered frame (`Copy`, fixed size, zero allocations).
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameSample {
    pub frame_no: u64,
    pub at_ms: u64,
    pub run_tick: u64,
    pub real_ms: f32,
    pub event_loop_ms: f32,
    pub pace_sleep_ms: f32,
    pub drawable_wait_ms: f32,
    pub sim_ticks: u16,
    pub sim_ms: f32,
    pub skier_ms: f32,
    pub upload_ms: f32,
    pub encode_ms: f32,
    pub submit_ms: f32,
    pub other_cpu_ms: f32,
    pub present_ms: f32,
    pub gpu_ms: f32,
    pub has_passes: bool,
    pub passes_ms: [f32; 20],
    pub scale_milli: u16,
    pub snow_tiles: u16,
    pub events: u8,
}

impl FrameSample {
    pub fn own_cpu_ms(&self) -> f32 {
        self.sim_ms + self.skier_ms + self.upload_ms + self.encode_ms + self.submit_ms + self.other_cpu_ms
    }
}

#[derive(Clone, Copy, Default)]
struct StretchState {
    active: bool,
    start_ms: u64,
    last_slow_ms: u64,
    frames: u32,
    sum_ms: f64,
    max_ms: f32,
    sum_cpu: f64,
    sum_event: f64,
    sum_gpu: f64,
    sum_wait: f64,
    calm_streak: u8,
    events: u8,
    snow_tiles: u32,
}

pub struct HitchTracker {
    ring: [FrameSample; RING_LEN],
    head: usize,
    filled: usize,
    baseline: [f32; 64],
    base_head: usize,
    base_filled: usize,
    usual_ms: f32,
    stretch: StretchState,
    last_report_ms: Option<u64>,
    reports_emitted: u32,
    omitted_total: u64,
    omitted_since_last: u64,
}

impl HitchTracker {
    pub fn new(initial_usual_ms: f32) -> Self {
        Self {
            ring: [FrameSample::default(); RING_LEN],
            head: 0,
            filled: 0,
            baseline: [0.0; 64],
            base_head: 0,
            base_filled: 0,
            usual_ms: initial_usual_ms.clamp(4.0, 33.4),
            stretch: StretchState::default(),
            last_report_ms: None,
            reports_emitted: 0,
            omitted_total: 0,
            omitted_since_last: 0,
        }
    }

    pub fn omitted_total(&self) -> u64 {
        self.omitted_total
    }

    /// Summarizes frames in the 240-frame ring from the 10 s preceding `now_ms`.
    pub fn slow_10s_summary(&self, now_ms: u64) -> String {
        let cutoff = now_ms.saturating_sub(10_000);
        let (mut total, mut slow, mut hitches, mut max_ms) = (0u32, 0u32, 0u32, 0.0f32);
        for f in &self.ring[..self.filled] {
            if f.at_ms >= cutoff {
                let active = (f.real_ms - f.pace_sleep_ms).max(0.0);
                total += 1;
                slow += u32::from(active >= self.usual_ms * 1.25);
                hitches += u32::from(active > self.usual_ms * 1.8);
                max_ms = max_ms.max(f.real_ms);
            }
        }
        format!(
            "slow={slow}/{total},hitches={hitches},usual_ms={:.2},max_ms={max_ms:.2}",
            self.usual_ms
        )
    }

    /// Records one frame into the 240-frame ring; returns a log line only when a hitch
    /// or >= 0.5 s slow stretch completes (zero heap allocations on steady frames).
    pub fn observe(&mut self, s: FrameSample) -> Option<String> {
        self.ring[self.head] = s;
        self.head = (self.head + 1) % RING_LEN;
        self.filled = (self.filled + 1).min(RING_LEN);

        let usual = self.usual_ms;
        let active_ms = (s.real_ms - s.pace_sleep_ms).max(0.0);
        let is_hitch = self.base_filled >= 8 && active_ms > usual * 1.8 && s.real_ms < 10_000.0;
        let is_slow = self.base_filled >= 8 && active_ms >= usual * 1.25 && s.real_ms < 10_000.0;
        let mut out: Option<String> = None;

        // `calm_streak < 4` bridges alternating fast/slow frames (e.g. 8.3/16.7 ms zigzag)
        // without smearing a single isolated spike across subsequent normal frames.
        if is_slow {
            if !self.stretch.active {
                self.stretch = StretchState {
                    active: true,
                    start_ms: s.at_ms.saturating_sub(s.real_ms.round() as u64),
                    last_slow_ms: s.at_ms,
                    frames: 1,
                    sum_ms: f64::from(s.real_ms),
                    max_ms: s.real_ms,
                    sum_cpu: f64::from(s.own_cpu_ms()),
                    sum_event: f64::from(s.event_loop_ms),
                    sum_gpu: f64::from(s.gpu_ms),
                    sum_wait: f64::from(s.drawable_wait_ms),
                    calm_streak: 0,
                    events: s.events,
                    snow_tiles: u32::from(s.snow_tiles),
                };
            } else {
                let st = &mut self.stretch;
                st.last_slow_ms = s.at_ms;
                st.frames += 1;
                st.sum_ms += f64::from(s.real_ms);
                st.max_ms = st.max_ms.max(s.real_ms);
                st.sum_cpu += f64::from(s.own_cpu_ms());
                st.sum_event += f64::from(s.event_loop_ms);
                st.sum_gpu += f64::from(s.gpu_ms);
                st.sum_wait += f64::from(s.drawable_wait_ms);
                st.calm_streak = 0;
                st.events |= s.events;
                st.snow_tiles += u32::from(s.snow_tiles);
            }
        } else if self.stretch.active {
            self.stretch.calm_streak += 1;
            if self.stretch.calm_streak >= 4 {
                out = self.close_stretch(s.at_ms, true);
            }
        }

        if is_hitch && out.is_none() && self.allow_report(s.at_ms) {
            out = Some(self.format_hitch(&s, usual));
        }

        if active_ms > 1.0 && active_ms < 200.0 && (!is_slow || self.base_filled < 16) {
            self.baseline[self.base_head] = active_ms;
            self.base_head = (self.base_head + 1) % self.baseline.len();
            self.base_filled = (self.base_filled + 1).min(self.baseline.len());
            if self.base_filled >= 8 {
                let mut tmp = [0.0f32; 64];
                tmp[..self.base_filled].copy_from_slice(&self.baseline[..self.base_filled]);
                let slice = &mut tmp[..self.base_filled];
                slice.sort_unstable_by(f32::total_cmp);
                self.usual_ms = slice[self.base_filled / 2].clamp(2.0, 50.0);
            }
        }
        out
    }

    pub fn finish(&mut self, at_ms: u64) -> Option<String> {
        self.stretch.active.then(|| self.close_stretch(at_ms, false)).flatten()
    }

    fn close_stretch(&mut self, at_ms: u64, enforce_gap: bool) -> Option<String> {
        let st = std::mem::take(&mut self.stretch);
        let dur_ms = st.last_slow_ms.max(u64::from(!enforce_gap) * at_ms).saturating_sub(st.start_ms);
        if dur_ms < 500 {
            return None;
        }
        let ok = if enforce_gap {
            self.allow_report(at_ms)
        } else if self.reports_emitted < MAX_REPORTS_PER_SESSION {
            self.reports_emitted += 1;
            true
        } else {
            false
        };
        if !ok {
            return None;
        }
        let omitted = std::mem::take(&mut self.omitted_since_last);
        let n = st.frames.max(1) as f64;
        let tiles = st.snow_tiles.min(u32::from(u16::MAX)) as u16;
        let mut line = format!(
            "{at_ms} slow_stretch start_ms={} duration_ms={dur_ms} frames={} mean_ms={:.2} max_ms={:.2} usual_ms={:.2} wait_ms={:.2} gpu_ms={:.2} cpu_ms={:.2} event_ms={:.2} omitted={omitted}",
            st.start_ms,
            st.frames,
            st.sum_ms / n,
            st.max_ms,
            self.usual_ms,
            st.sum_wait / n,
            st.sum_gpu / n,
            st.sum_cpu / n,
            st.sum_event / n,
        );
        push_kv(&mut line, "events", &format_events(st.events, tiles));
        line.push('\n');
        Some(line)
    }

    fn allow_report(&mut self, at_ms: u64) -> bool {
        if self.reports_emitted >= MAX_REPORTS_PER_SESSION
            || self
                .last_report_ms
                .is_some_and(|prev| at_ms.saturating_sub(prev) < MIN_REPORT_GAP_MS)
        {
            self.omitted_total += 1;
            self.omitted_since_last += 1;
            return false;
        }
        self.last_report_ms = Some(at_ms);
        self.reports_emitted += 1;
        true
    }

    fn format_hitch(&mut self, s: &FrameSample, usual_ms: f32) -> String {
        let omitted = std::mem::take(&mut self.omitted_since_last);
        let mut prev = String::new();
        for back in (1..self.filled.min(4)).rev() {
            let f = &self.ring[(self.head + RING_LEN - 1 - back) % RING_LEN];
            if f.frame_no < s.frame_no && s.frame_no - f.frame_no <= 2 {
                if !prev.is_empty() {
                    prev.push(',');
                }
                let _ = write!(prev, "{:.1}", f.real_ms);
            }
        }
        let mut passes = String::new();
        if s.has_passes {
            let mut pairs: [(&str, f32); 20] = std::array::from_fn(|i| (PASS_NAMES[i], s.passes_ms[i]));
            pairs.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
            for (name, ms) in pairs.into_iter().take(3).filter(|(_, ms)| *ms >= 0.05) {
                if !passes.is_empty() {
                    passes.push(',');
                }
                let _ = write!(passes, "{}:{ms:.2}", name.replace(' ', "_").replace('+', ""));
            }
        }
        let mut line = format!(
            "{} hitch frame={} tick={} frame_ms={:.2} usual_ms={usual_ms:.2} wait_ms={:.2} gpu_ms={:.2} cpu_ms={:.2} event_ms={:.2} sim_ticks={} sim_ms={:.2} skier_ms={:.2} upload_ms={:.2} encode_ms={:.2} submit_ms={:.2} present_ms={:.2} scale={:.3} omitted={omitted}",
            s.at_ms,
            s.frame_no,
            s.run_tick,
            s.real_ms,
            s.drawable_wait_ms,
            s.gpu_ms,
            s.own_cpu_ms(),
            s.event_loop_ms,
            s.sim_ticks,
            s.sim_ms,
            s.skier_ms,
            s.upload_ms,
            s.encode_ms,
            s.submit_ms,
            s.present_ms,
            f64::from(s.scale_milli) / 1000.0,
        );
        push_kv(&mut line, "passes", if passes.is_empty() { "none" } else { &passes });
        push_kv(&mut line, "events", &format_events(s.events, s.snow_tiles));
        push_kv(&mut line, "prev_ms", if prev.is_empty() { "none" } else { &prev });
        line.push('\n');
        line
    }
}
