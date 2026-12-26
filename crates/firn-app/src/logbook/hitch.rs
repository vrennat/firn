//! Last-240-frame timing ring buffer, hitch detector (> 1.8x usual), slow-stretch
//! tracker (>= 0.5 s at >= 25% above usual), and real-time split between:
//! 1. waiting for the drawable (`drawable_wait_ms` in `get_current_texture`),
//! 2. waiting for the graphics chip (`gpu_ms`, `present_ms`, or external GPU load), and
//! 3. our own processor time (`own_cpu_ms` + `event_loop_ms`),
//! all measured in unclamped real wall milliseconds (never cut off at 50 ms).
//!
//! Pure logic and fixed-size arrays: zero heap allocations per frame on steady frames.

use std::fmt::Write as _;

use super::format::push_kv;
use crate::timing::NAMES as PASS_NAMES;

pub const RING_LEN: usize = 240;
pub const MAX_REPORTS_PER_SESSION: u32 = 200;
pub const MIN_REPORT_GAP_MS: u64 = 1000;

/// Bitflags recording discrete events that happened during a single frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameEvents(pub u8);

impl FrameEvents {
    pub const PLACE_LOADED: u8 = 1 << 0;
    pub const SHADER_MADE: u8 = 1 << 1;
    pub const TEXTURE_RESIZED: u8 = 1 << 2;
    pub const SCREEN_CHANGED: u8 = 1 << 3;

    pub fn add(&mut self, bits: u8) {
        self.0 |= bits;
    }

    pub fn has(self, bit: u8) -> bool {
        (self.0 & bit) != 0
    }

    pub fn format_list(self, snow_tiles: u16) -> String {
        let mut items = Vec::new();
        if snow_tiles > 0 {
            items.push(format!("snow_tiles:{snow_tiles}"));
        }
        if self.has(Self::PLACE_LOADED) {
            items.push("place_loaded".into());
        }
        if self.has(Self::SHADER_MADE) {
            items.push("shader_made".into());
        }
        if self.has(Self::TEXTURE_RESIZED) {
            items.push("texture_resized".into());
        }
        if self.has(Self::SCREEN_CHANGED) {
            items.push("screen_changed".into());
        }
        if items.is_empty() {
            "none".into()
        } else {
            items.join(",")
        }
    }
}

/// Complete real-time breakdown of one rendered frame (`Copy`, fixed size).
#[derive(Clone, Copy, Debug)]
pub struct FrameSample {
    pub frame_no: u64,
    pub at_ms: u64,
    pub run_tick: u64,
    /// Unclamped real elapsed milliseconds between two presented frames (e.g. 54.3 ms).
    pub real_ms: f32,
    /// Main-thread time spent in winit/macOS event loop outside `Game::draw`, ms.
    pub event_loop_ms: f32,
    /// Intentional frame-rate limiter sleep (`Pace::wait`), ms.
    pub pace_sleep_ms: f32,
    /// Time blocked inside `surface.get_current_texture()` waiting for a Metal drawable, ms.
    pub drawable_wait_ms: f32,
    /// 1,000 Hz physics ticks stepped in this frame.
    pub sim_ticks: u16,
    /// CPU time spent in `session.step_frame` (simulation + game logic), ms.
    pub sim_ms: f32,
    /// CPU time spent in `Renderer::animate` + poles (skeleton pose, IK, cloth springs), ms.
    pub skier_ms: f32,
    /// CPU time spent uploading snow tiles, clipmap strips, grooves, and scene uniforms, ms.
    pub upload_ms: f32,
    /// CPU time spent encoding 3D render/compute passes, ms.
    pub encode_ms: f32,
    /// CPU time spent in 3D `queue.submit` + timestamp poll, ms.
    pub submit_ms: f32,
    /// CPU time spent in UI overlay, audio, haptics, and runlog inside `Game::draw`, ms.
    pub other_cpu_ms: f32,
    /// CPU time spent in `pre_present_notify` + `queue.present`, ms.
    pub present_ms: f32,
    /// Outer GPU timestamp span when a query reading is available, or 0.0.
    pub gpu_ms: f32,
    /// Smoothed per-pass GPU durations when `Timer::sample()` is available.
    pub has_passes: bool,
    pub passes_ms: [f32; 20],
    /// Render resolution scale * 1000.
    pub scale_milli: u16,
    /// Number of snow/relief texture tiles uploaded to the GPU in this frame.
    pub snow_tiles: u16,
    pub events: FrameEvents,
}

impl Default for FrameSample {
    fn default() -> Self {
        Self {
            frame_no: 0,
            at_ms: 0,
            run_tick: 0,
            real_ms: 0.0,
            event_loop_ms: 0.0,
            pace_sleep_ms: 0.0,
            drawable_wait_ms: 0.0,
            sim_ticks: 0,
            sim_ms: 0.0,
            skier_ms: 0.0,
            upload_ms: 0.0,
            encode_ms: 0.0,
            submit_ms: 0.0,
            other_cpu_ms: 0.0,
            present_ms: 0.0,
            gpu_ms: 0.0,
            has_passes: false,
            passes_ms: [0.0; 20],
            scale_milli: 1000,
            snow_tiles: 0,
            events: FrameEvents::default(),
        }
    }
}

impl FrameSample {
    /// Our own game CPU work inside `Game::draw` (excluding intentional pace sleep,
    /// drawable wait, present, and OS event loop outside `Game::draw`).
    pub fn own_cpu_ms(&self) -> f32 {
        self.sim_ms
            + self.skier_ms
            + self.upload_ms
            + self.encode_ms
            + self.submit_ms
            + self.other_cpu_ms
    }

    /// Splits `"we_were_late"` from `"shown_late"` ("our work was done in time but the
    /// picture was shown late") and pinpoints whether drawable wait, GPU chip, OS event
    /// loop, or one of our own CPU stages caused the delay.
    pub fn classify(&self, usual_ms: f32) -> (&'static str, &'static str) {
        let own_cpu = self.own_cpu_ms();
        let own_work = own_cpu.max(self.gpu_ms);
        let budget = (usual_ms * 1.15).max(1.0);
        if own_work <= budget {
            if self.event_loop_ms > budget && self.event_loop_ms >= self.drawable_wait_ms {
                return ("we_were_late", "main_thread_event_loop");
            }
            let bottleneck = if self.drawable_wait_ms >= (self.real_ms - own_cpu) * 0.45
                && self.drawable_wait_ms > 1.5
            {
                "drawable_wait"
            } else if self.present_ms > 1.5 && self.present_ms >= self.drawable_wait_ms {
                "present_wait"
            } else {
                "display_or_external_gpu"
            };
            ("shown_late", bottleneck)
        } else if self.gpu_ms > own_cpu && self.gpu_ms > budget {
            ("we_were_late", "gpu_passes")
        } else {
            let stages = [
                (self.sim_ms, "sim"),
                (self.skier_ms, "skier"),
                (self.upload_ms, "upload"),
                (self.encode_ms, "encode"),
                (self.submit_ms, "submit"),
                (self.other_cpu_ms, "ui_or_audio"),
                (self.event_loop_ms, "main_thread_event_loop"),
            ];
            let top = stages
                .into_iter()
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map_or("cpu", |(_, name)| name);
            ("we_were_late", top)
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct SecBucket {
    sec: u64,
    total: u32,
    slow_25: u32,
    hitches: u32,
    max_ms: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct StretchState {
    active: bool,
    reported_begin: bool,
    start_ms: u64,
    last_slow_ms: u64,
    frames: u32,
    sum_ms: f64,
    max_ms: f32,
    sum_own_cpu: f64,
    sum_event_loop: f64,
    sum_gpu: f64,
    sum_drawable: f64,
    sum_present: f64,
    calm_streak: u8,
    combined_events: FrameEvents,
    snow_tiles: u32,
}

pub struct HitchTracker {
    ring: [FrameSample; RING_LEN],
    head: usize,
    filled: usize,
    baseline_window: [f32; 64],
    base_head: usize,
    base_filled: usize,
    usual_ms: f32,
    stretch: StretchState,
    buckets: [SecBucket; 12],
    last_report_ms: Option<u64>,
    last_anomaly_ms: Option<u64>,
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
            baseline_window: [0.0; 64],
            base_head: 0,
            base_filled: 0,
            usual_ms: initial_usual_ms.clamp(4.0, 33.4),
            stretch: StretchState::default(),
            buckets: [SecBucket::default(); 12],
            last_report_ms: None,
            last_anomaly_ms: None,
            reports_emitted: 0,
            omitted_total: 0,
            omitted_since_last: 0,
        }
    }

    pub fn omitted_total(&self) -> u64 {
        self.omitted_total
    }

    pub fn last_anomaly_ms(&self) -> Option<u64> {
        self.last_anomaly_ms
    }

    pub fn slow_10s_summary(&self, now_ms: u64) -> String {
        let now_sec = now_ms / 1000;
        let min_sec = now_sec.saturating_sub(10);
        let mut total = 0u32;
        let mut slow = 0u32;
        let mut hitches = 0u32;
        let mut max_ms = 0.0f32;
        for b in &self.buckets {
            if b.total > 0 && b.sec >= min_sec && b.sec <= now_sec {
                total += b.total;
                slow += b.slow_25;
                hitches += b.hitches;
                max_ms = max_ms.max(b.max_ms);
            }
        }
        format!(
            "slow={slow}/{total},hitches={hitches},usual_ms={:.2},max_ms={max_ms:.2}",
            self.usual_ms
        )
    }

    /// Records one frame into the 240-frame ring and returns formatted log lines
    /// ONLY when a hitch or >= 0.5 s slow stretch triggers (zero allocations otherwise).
    /// If `last_volume_ms` occurred within 2,000 ms, tags `near_volume_ms=<delta>`.
    pub fn observe(&mut self, sample: FrameSample, last_volume_ms: Option<u64>) -> Option<String> {
        let sample_idx = self.head;
        self.ring[sample_idx] = sample;
        self.head = (self.head + 1) % RING_LEN;
        self.filled = (self.filled + 1).min(RING_LEN);

        let usual = self.usual_ms;
        let real = sample.real_ms;
        let active_real = (real - sample.pace_sleep_ms).max(0.0);
        let is_hitch = self.base_filled >= 8 && active_real > usual * 1.8 && real < 10_000.0;
        let is_slow_frame = self.base_filled >= 8 && active_real >= usual * 1.25 && real < 10_000.0;

        if is_hitch || is_slow_frame {
            self.last_anomaly_ms = Some(sample.at_ms);
        }

        let sec = sample.at_ms / 1000;
        let slot = (sec % 12) as usize;
        if self.buckets[slot].sec != sec {
            self.buckets[slot] = SecBucket {
                sec,
                ..Default::default()
            };
        }
        let b = &mut self.buckets[slot];
        b.total += 1;
        if is_slow_frame {
            b.slow_25 += 1;
        }
        if is_hitch {
            b.hitches += 1;
        }
        b.max_ms = b.max_ms.max(real);

        let stretch_slow = is_slow_frame;

        let mut out: Option<String> = None;

        if stretch_slow {
            if !self.stretch.active {
                self.stretch = StretchState {
                    active: true,
                    reported_begin: false,
                    start_ms: sample.at_ms.saturating_sub(real.round() as u64),
                    last_slow_ms: sample.at_ms,
                    frames: 1,
                    sum_ms: f64::from(real),
                    max_ms: real,
                    sum_own_cpu: f64::from(sample.own_cpu_ms()),
                    sum_event_loop: f64::from(sample.event_loop_ms),
                    sum_gpu: f64::from(sample.gpu_ms),
                    sum_drawable: f64::from(sample.drawable_wait_ms),
                    sum_present: f64::from(sample.present_ms),
                    calm_streak: 0,
                    combined_events: sample.events,
                    snow_tiles: u32::from(sample.snow_tiles),
                };
            } else {
                self.stretch.last_slow_ms = sample.at_ms;
                self.stretch.frames += 1;
                self.stretch.sum_ms += f64::from(real);
                self.stretch.max_ms = self.stretch.max_ms.max(real);
                self.stretch.sum_own_cpu += f64::from(sample.own_cpu_ms());
                self.stretch.sum_event_loop += f64::from(sample.event_loop_ms);
                self.stretch.sum_gpu += f64::from(sample.gpu_ms);
                self.stretch.sum_drawable += f64::from(sample.drawable_wait_ms);
                self.stretch.sum_present += f64::from(sample.present_ms);
                self.stretch.calm_streak = 0;
                self.stretch.combined_events.add(sample.events.0);
                self.stretch.snow_tiles += u32::from(sample.snow_tiles);

                let dur_ms = sample.at_ms.saturating_sub(self.stretch.start_ms);
                if !self.stretch.reported_begin && dur_ms >= 500 {
                    self.stretch.reported_begin = true;
                    if self.allow_report(sample.at_ms) {
                        let line =
                            self.format_stretch_begin(&sample, dur_ms, usual, last_volume_ms);
                        append_out(&mut out, line);
                    }
                }
            }
        } else if self.stretch.active {
            self.stretch.calm_streak += 1;
            if self.stretch.calm_streak >= 4 {
                let st = std::mem::take(&mut self.stretch);
                let dur_ms = st.last_slow_ms.saturating_sub(st.start_ms);
                if st.reported_begin || dur_ms >= 500 {
                    if self.reports_emitted < MAX_REPORTS_PER_SESSION {
                        self.reports_emitted += 1;
                        self.last_report_ms = Some(sample.at_ms);
                        let omitted = std::mem::take(&mut self.omitted_since_last);
                        let line = Self::format_stretch_end(
                            &st,
                            sample.at_ms,
                            dur_ms,
                            usual,
                            omitted,
                            last_volume_ms,
                        );
                        append_out(&mut out, line);
                    } else {
                        self.omitted_total += 1;
                        self.omitted_since_last += 1;
                    }
                }
            }
        }

        if is_hitch && out.is_none() && self.allow_report(sample.at_ms) {
            let line = self.format_hitch(&sample, usual, last_volume_ms);
            append_out(&mut out, line);
        }

        if active_real > 1.0 && active_real < 200.0 && (!is_slow_frame || self.base_filled < 16) {
            self.baseline_window[self.base_head] = active_real;
            self.base_head = (self.base_head + 1) % self.baseline_window.len();
            self.base_filled = (self.base_filled + 1).min(self.baseline_window.len());
            if self.base_filled >= 8 {
                let mut tmp = [0.0f32; 64];
                tmp[..self.base_filled].copy_from_slice(&self.baseline_window[..self.base_filled]);
                let slice = &mut tmp[..self.base_filled];
                slice.sort_unstable_by(f32::total_cmp);
                self.usual_ms = slice[self.base_filled / 2].clamp(2.0, 50.0);
            }
        }

        out
    }

    pub fn finish(&mut self, at_ms: u64, last_volume_ms: Option<u64>) -> Option<String> {
        if !self.stretch.active {
            return None;
        }
        let st = std::mem::take(&mut self.stretch);
        let dur_ms = st.last_slow_ms.max(at_ms).saturating_sub(st.start_ms);
        if (st.reported_begin || dur_ms >= 500) && self.reports_emitted < MAX_REPORTS_PER_SESSION {
            self.reports_emitted += 1;
            let omitted = std::mem::take(&mut self.omitted_since_last);
            Some(Self::format_stretch_end(
                &st,
                at_ms,
                dur_ms,
                self.usual_ms,
                omitted,
                last_volume_ms,
            ))
        } else {
            None
        }
    }

    fn allow_report(&mut self, at_ms: u64) -> bool {
        if self.reports_emitted >= MAX_REPORTS_PER_SESSION {
            self.omitted_total += 1;
            self.omitted_since_last += 1;
            return false;
        }
        if let Some(prev) = self.last_report_ms
            && at_ms.saturating_sub(prev) < MIN_REPORT_GAP_MS
        {
            self.omitted_total += 1;
            self.omitted_since_last += 1;
            return false;
        }
        self.last_report_ms = Some(at_ms);
        self.reports_emitted += 1;
        true
    }

    fn neighbours_summary(&self, target_frame: u64) -> String {
        let mut parts = Vec::new();
        let start = self.filled.min(6);
        for back in (0..start).rev() {
            let idx = (self.head + RING_LEN - 1 - back) % RING_LEN;
            let f = &self.ring[idx];
            if f.frame_no.abs_diff(target_frame) <= 2 && f.frame_no != target_frame {
                parts.push(format!(
                    "#{}:{:.1}ms(cpu={:.1},wait={:.1},gpu={:.1})",
                    f.frame_no,
                    f.real_ms,
                    f.own_cpu_ms(),
                    f.drawable_wait_ms,
                    f.gpu_ms
                ));
            }
        }
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(";")
        }
    }

    fn top_passes(sample: &FrameSample) -> String {
        if !sample.has_passes {
            return "none".into();
        }
        let mut pairs: [(&str, f32); 20] =
            std::array::from_fn(|i| (PASS_NAMES[i], sample.passes_ms[i]));
        pairs.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        let mut out = String::new();
        for (name, ms) in pairs.into_iter().take(4) {
            if ms < 0.05 {
                break;
            }
            if !out.is_empty() {
                out.push(',');
            }
            let tag = name.replace(' ', "_").replace('+', "");
            let _ = write!(out, "{tag}:{ms:.2}");
        }
        if out.is_empty() { "none".into() } else { out }
    }

    fn push_near_volume(line: &mut String, anchor_ms: u64, last_volume_ms: Option<u64>) {
        if let Some(v_ms) = last_volume_ms {
            let delta = anchor_ms.abs_diff(v_ms);
            if delta <= 2000 {
                push_kv(line, "near_volume_ms", &delta.to_string());
            }
        }
    }

    fn format_hitch(
        &mut self,
        s: &FrameSample,
        usual_ms: f32,
        last_volume_ms: Option<u64>,
    ) -> String {
        let omitted = std::mem::take(&mut self.omitted_since_last);
        let (verdict, bottleneck) = s.classify(usual_ms);
        let mut line = String::with_capacity(304);
        let _ = write!(line, "{} hitch", s.at_ms);
        push_kv(&mut line, "frame", &s.frame_no.to_string());
        push_kv(&mut line, "tick", &s.run_tick.to_string());
        push_kv(&mut line, "frame_ms", &format!("{:.2}", s.real_ms));
        push_kv(&mut line, "usual_ms", &format!("{usual_ms:.2}"));
        push_kv(
            &mut line,
            "ratio",
            &format!("{:.2}", s.real_ms / usual_ms.max(0.1)),
        );
        push_kv(&mut line, "verdict", verdict);
        push_kv(&mut line, "bottleneck", bottleneck);
        Self::push_near_volume(&mut line, s.at_ms, last_volume_ms);
        push_kv(
            &mut line,
            "drawable_wait_ms",
            &format!("{:.2}", s.drawable_wait_ms),
        );
        push_kv(&mut line, "gpu_ms", &format!("{:.2}", s.gpu_ms));
        push_kv(&mut line, "own_cpu_ms", &format!("{:.2}", s.own_cpu_ms()));
        push_kv(
            &mut line,
            "event_loop_ms",
            &format!("{:.2}", s.event_loop_ms),
        );
        push_kv(&mut line, "sim_ticks", &s.sim_ticks.to_string());
        push_kv(&mut line, "sim_ms", &format!("{:.2}", s.sim_ms));
        push_kv(&mut line, "skier_ms", &format!("{:.2}", s.skier_ms));
        push_kv(&mut line, "upload_ms", &format!("{:.2}", s.upload_ms));
        push_kv(&mut line, "encode_ms", &format!("{:.2}", s.encode_ms));
        push_kv(&mut line, "submit_ms", &format!("{:.2}", s.submit_ms));
        push_kv(&mut line, "ui_ms", &format!("{:.2}", s.other_cpu_ms));
        push_kv(&mut line, "present_ms", &format!("{:.2}", s.present_ms));
        push_kv(
            &mut line,
            "scale",
            &format!("{:.3}", f64::from(s.scale_milli) / 1000.0),
        );
        push_kv(&mut line, "passes", &Self::top_passes(s));
        push_kv(&mut line, "happened", &s.events.format_list(s.snow_tiles));
        push_kv(&mut line, "neighbours", &self.neighbours_summary(s.frame_no));
        push_kv(&mut line, "omitted", &omitted.to_string());
        line.push('\n');
        line
    }

    fn stretch_verdict(st: &StretchState, usual_ms: f32) -> (&'static str, &'static str) {
        let n = st.frames.max(1) as f64;
        let mean_ms = st.sum_ms / n;
        let mean_cpu = st.sum_own_cpu / n;
        let mean_ev = st.sum_event_loop / n;
        let mean_gpu = st.sum_gpu / n;
        let mean_wait = st.sum_drawable / n;
        let mean_pres = st.sum_present / n;
        let budget = f64::from(usual_ms) * 1.15;
        if mean_cpu.max(mean_gpu) <= budget {
            if mean_ev > budget && mean_ev >= mean_wait {
                ("we_were_late", "main_thread_event_loop")
            } else if mean_wait >= (mean_ms - mean_cpu) * 0.45 && mean_wait > 1.5 {
                ("shown_late", "drawable_wait")
            } else if mean_pres > 1.5 && mean_pres >= mean_wait {
                ("shown_late", "present_wait")
            } else {
                ("shown_late", "display_or_external_gpu")
            }
        } else if mean_gpu > mean_cpu && mean_gpu > budget {
            ("we_were_late", "gpu_passes")
        } else {
            ("we_were_late", "own_cpu")
        }
    }

    fn format_stretch_begin(
        &mut self,
        s: &FrameSample,
        dur_ms: u64,
        usual_ms: f32,
        last_volume_ms: Option<u64>,
    ) -> String {
        let omitted = std::mem::take(&mut self.omitted_since_last);
        let n = self.stretch.frames.max(1) as f64;
        let (verdict, bottleneck) = Self::stretch_verdict(&self.stretch, usual_ms);
        let tiles = self.stretch.snow_tiles.min(u32::from(u16::MAX)) as u16;
        let mut line = String::with_capacity(288);
        let _ = write!(line, "{} slow_stretch", s.at_ms);
        push_kv(&mut line, "state", "begin");
        push_kv(&mut line, "start_ms", &self.stretch.start_ms.to_string());
        push_kv(&mut line, "duration_ms", &dur_ms.to_string());
        push_kv(&mut line, "frames", &self.stretch.frames.to_string());
        push_kv(
            &mut line,
            "mean_ms",
            &format!("{:.2}", self.stretch.sum_ms / n),
        );
        push_kv(&mut line, "max_ms", &format!("{:.2}", self.stretch.max_ms));
        push_kv(&mut line, "usual_ms", &format!("{usual_ms:.2}"));
        push_kv(&mut line, "verdict", verdict);
        push_kv(&mut line, "bottleneck", bottleneck);
        Self::push_near_volume(&mut line, self.stretch.start_ms, last_volume_ms);
        push_kv(
            &mut line,
            "drawable_wait_ms",
            &format!("{:.2}", self.stretch.sum_drawable / n),
        );
        push_kv(
            &mut line,
            "gpu_ms",
            &format!("{:.2}", self.stretch.sum_gpu / n),
        );
        push_kv(
            &mut line,
            "own_cpu_ms",
            &format!("{:.2}", self.stretch.sum_own_cpu / n),
        );
        push_kv(
            &mut line,
            "event_loop_ms",
            &format!("{:.2}", self.stretch.sum_event_loop / n),
        );
        push_kv(
            &mut line,
            "happened",
            &self.stretch.combined_events.format_list(tiles),
        );
        push_kv(&mut line, "neighbours", &self.neighbours_summary(s.frame_no));
        push_kv(&mut line, "omitted", &omitted.to_string());
        line.push('\n');
        line
    }

    fn format_stretch_end(
        st: &StretchState,
        at_ms: u64,
        dur_ms: u64,
        usual_ms: f32,
        omitted: u64,
        last_volume_ms: Option<u64>,
    ) -> String {
        let n = st.frames.max(1) as f64;
        let (verdict, bottleneck) = Self::stretch_verdict(st, usual_ms);
        let tiles = st.snow_tiles.min(u32::from(u16::MAX)) as u16;
        let mut line = String::with_capacity(288);
        let _ = write!(line, "{at_ms} slow_stretch");
        push_kv(&mut line, "state", "end");
        push_kv(&mut line, "start_ms", &st.start_ms.to_string());
        push_kv(&mut line, "duration_ms", &dur_ms.to_string());
        push_kv(&mut line, "frames", &st.frames.to_string());
        push_kv(&mut line, "mean_ms", &format!("{:.2}", st.sum_ms / n));
        push_kv(&mut line, "max_ms", &format!("{:.2}", st.max_ms));
        push_kv(&mut line, "usual_ms", &format!("{usual_ms:.2}"));
        push_kv(&mut line, "verdict", verdict);
        push_kv(&mut line, "bottleneck", bottleneck);
        Self::push_near_volume(&mut line, st.start_ms, last_volume_ms);
        push_kv(
            &mut line,
            "drawable_wait_ms",
            &format!("{:.2}", st.sum_drawable / n),
        );
        push_kv(&mut line, "gpu_ms", &format!("{:.2}", st.sum_gpu / n));
        push_kv(
            &mut line,
            "own_cpu_ms",
            &format!("{:.2}", st.sum_own_cpu / n),
        );
        push_kv(
            &mut line,
            "event_loop_ms",
            &format!("{:.2}", st.sum_event_loop / n),
        );
        push_kv(&mut line, "happened", &st.combined_events.format_list(tiles));
        push_kv(&mut line, "omitted", &omitted.to_string());
        line.push('\n');
        line
    }
}

fn append_out(slot: &mut Option<String>, line: String) {
    match slot {
        Some(existing) => existing.push_str(&line),
        None => *slot = Some(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_drawable_wait_from_own_work_without_50ms_clamp_and_rate_limits() {
        let mut h = HitchTracker::new(8.33);
        let mut t_ms = 0u64;
        let mut frame_no = 0u64;

        // 1. Warm up 32 steady 120 Hz frames (8.33 ms, GPU 6.8 ms, CPU 2.1 ms).
        for _ in 0..32 {
            frame_no += 1;
            t_ms += 8;
            let out = h.observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    run_tick: t_ms,
                    real_ms: 8.33,
                    sim_ms: 0.8,
                    skier_ms: 0.3,
                    upload_ms: 0.4,
                    encode_ms: 0.5,
                    submit_ms: 0.1,
                    gpu_ms: 6.8,
                    ..Default::default()
                },
                None,
            );
            assert!(out.is_none());
        }

        // 2. Unclamped 56.4 ms frame blocked in `get_current_texture` 80 ms after a volume change.
        let vol_ms = Some(t_ms);
        frame_no += 1;
        t_ms += 56;
        let spike = h
            .observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    run_tick: t_ms,
                    real_ms: 56.4,
                    drawable_wait_ms: 48.2,
                    sim_ms: 0.9,
                    encode_ms: 0.7,
                    gpu_ms: 6.9,
                    ..Default::default()
                },
                vol_ms,
            )
            .expect("56.4 ms spike must emit hitch");
        assert!(
            spike.contains("frame_ms=56.40")
                && spike.contains("verdict=shown_late")
                && spike.contains("bottleneck=drawable_wait")
                && spike.contains("near_volume_ms=56"),
            "{spike}"
        );

        // 3. Second hitch 200 ms later is rate-limited (< 1 s gap) and counted in `omitted`.
        frame_no += 1;
        t_ms += 200;
        assert!(
            h.observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    real_ms: 28.0,
                    upload_ms: 22.0,
                    snow_tiles: 9,
                    ..Default::default()
                },
                None,
            )
            .is_none()
        );
        assert_eq!(h.omitted_total(), 1);

        // 4. After > 1 s, an own-CPU snow upload hitch reports `we_were_late` + `omitted=1`.
        for _ in 0..8 {
            frame_no += 1;
            t_ms += 160;
            let _ = h.observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    real_ms: 8.33,
                    sim_ms: 0.8,
                    gpu_ms: 6.8,
                    ..Default::default()
                },
                None,
            );
        }
        frame_no += 1;
        t_ms += 25;
        let own = h
            .observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    real_ms: 24.5,
                    upload_ms: 19.2,
                    snow_tiles: 14,
                    events: FrameEvents(FrameEvents::SHADER_MADE),
                    ..Default::default()
                },
                None,
            )
            .expect("own upload hitch");
        assert!(
            own.contains("verdict=we_were_late")
                && own.contains("bottleneck=upload")
                && own.contains("happened=\"snow_tiles:14,shader_made\"")
                && own.contains("omitted=1"),
            "{own}"
        );

        // 5. A 2 s stretch at 16.7 ms while own GPU stays 6.9 ms reports `slow_stretch` + `shown_late`.
        t_ms += 1500;
        let vol2 = Some(t_ms);
        let mut saw_begin = false;
        let mut saw_end = false;
        for _ in 0..120 {
            frame_no += 1;
            t_ms += 17;
            if let Some(line) = h.observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    real_ms: 16.7,
                    drawable_wait_ms: 9.2,
                    sim_ms: 0.8,
                    encode_ms: 0.6,
                    gpu_ms: 6.9,
                    ..Default::default()
                },
                vol2,
            ) && line.contains("slow_stretch state=begin")
            {
                assert!(
                    line.contains("verdict=shown_late")
                        && line.contains("bottleneck=drawable_wait")
                        && line.contains("near_volume_ms="),
                    "{line}"
                );
                saw_begin = true;
            }
        }
        for _ in 0..5 {
            frame_no += 1;
            t_ms += 8;
            if let Some(line) = h.observe(
                FrameSample {
                    frame_no,
                    at_ms: t_ms,
                    real_ms: 8.33,
                    sim_ms: 0.8,
                    gpu_ms: 6.8,
                    ..Default::default()
                },
                vol2,
            ) && line.contains("slow_stretch state=end")
            {
                assert!(line.contains("verdict=shown_late"), "{line}");
                saw_end = true;
            }
        }
        assert!(saw_begin && saw_end);
    }
}
