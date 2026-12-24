//! Environmental and menu sounds, airborne envelope and distance-delayed contacts.
use super::config::{AmbienceConfig, UiConfig};
use super::dsp::{AttackRelease, NoiseRng, OnePoleLp, PinkFilter, Smoother, Svf, pan_gains};
use super::impacts::Kind;
use super::params::{Ambience, UiSound};
use std::f32::consts::TAU;

pub const CONTROL_BLOCK: usize = 32;
/// Quiet environmental mountain soundscape driven by altitude, weather murk,
/// ambient wind, and tree proximity.
pub struct AmbienceVoice {
    sample_rate: f32,
    rng_l: NoiseRng,
    rng_r: NoiseRng,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    bed_l: Svf,
    bed_r: Svf,
    ridge_bp: Svf,
    rumble_lp: OnePoleLp,
    lfo_a: f32,
    lfo_b: f32,
    sway_l: f32,
    sway_r: f32,
    bed_gain: Smoother,
    ridge_gain: Smoother,
    rumble_gain: Smoother,
    t_bed: f32,
    t_ridge: f32,
    t_rumble: f32,
    // Sparse tree creak state.
    creak_timer: f32,
    creak_env: f32,
    creak_age: f32,
    creak_dur: f32,
    creak_freq: f32,
    creak_phase: f32,
    creak_amp: f32,
    creak_pan: f32,
    creak_bp: Svf,
}

impl AmbienceVoice {
    pub fn new(sample_rate: f32, smooth_s: f32) -> Self {
        Self {
            sample_rate,
            rng_l: NoiseRng::new(0x8088, 61),
            rng_r: NoiseRng::new(0x9099, 67),
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            bed_l: Svf::new(320.0, 0.75, sample_rate),
            bed_r: Svf::new(340.0, 0.75, sample_rate),
            ridge_bp: Svf::new(520.0, 3.8, sample_rate),
            rumble_lp: OnePoleLp::new(72.0, sample_rate),
            lfo_a: 0.0,
            lfo_b: 0.29,
            sway_l: 0.75,
            sway_r: 0.75,
            bed_gain: Smoother::new(0.0, smooth_s * 3.0, sample_rate),
            ridge_gain: Smoother::new(0.0, smooth_s * 3.0, sample_rate),
            rumble_gain: Smoother::new(0.0, smooth_s * 3.0, sample_rate),
            t_bed: 0.0,
            t_ridge: 0.0,
            t_rumble: 0.0,
            creak_timer: 2.5,
            creak_env: 0.0,
            creak_age: 0.0,
            creak_dur: 0.8,
            creak_freq: 210.0,
            creak_phase: 0.0,
            creak_amp: 0.0,
            creak_pan: 0.0,
            creak_bp: Svf::new(240.0, 5.0, sample_rate),
        }
    }

    pub fn update_control(&mut self, amb: &Ambience, cfg: &AmbienceConfig, smooth_s: f32) {
        self.bed_gain
            .set_time_constant(smooth_s * 3.0, self.sample_rate);
        self.ridge_gain
            .set_time_constant(smooth_s * 3.0, self.sample_rate);
        self.rumble_gain
            .set_time_constant(smooth_s * 3.0, self.sample_rate);

        let wind_n = (amb.wind_speed / 16.0).clamp(0.0, 1.5);
        let energy = (wind_n * 0.55 + amb.murk * 0.45 + amb.altitude * 0.35).clamp(0.0, 1.6);

        self.t_bed = cfg.wind_bed_gain * energy;
        self.t_ridge = cfg.wind_bed_gain * 0.38 * amb.altitude * (0.25 + 0.75 * wind_n);
        self.t_rumble = cfg.rumble_gain
            * (0.35 * amb.altitude + 0.65 * amb.murk + 0.25 * wind_n).clamp(0.0, 1.3);

        let bed_fc =
            (200.0 + 260.0 * wind_n + 140.0 * amb.altitude - 70.0 * amb.murk).clamp(140.0, 950.0);
        self.bed_l.set_params(bed_fc, 0.75, self.sample_rate);
        self.bed_r.set_params(bed_fc * 1.08, 0.75, self.sample_rate);

        let ridge_fc = (cfg.altitude_whistle_hz * (0.85 + 0.35 * amb.altitude + 0.2 * wind_n))
            .clamp(280.0, 1200.0);
        self.ridge_bp.set_params(ridge_fc, 4.2, self.sample_rate);

        let dt_block = CONTROL_BLOCK as f32 / self.sample_rate;
        self.lfo_a = (self.lfo_a + 0.11 * dt_block).fract();
        self.lfo_b = (self.lfo_b + 0.073 * dt_block).fract();
        self.sway_l = 0.75 + 0.25 * (self.lfo_a * TAU).sin();
        self.sway_r = 0.75 + 0.25 * (self.lfo_b * TAU).cos();

        // Sparse wooden tree creaks when trees are nearby and wind moves them.
        if amb.trees_nearby > 0.05 && cfg.tree_creak_gain > 0.0 && self.creak_env == 0.0 {
            let rate = cfg.creak_rate_hz * amb.trees_nearby * (0.35 + 0.85 * wind_n);
            self.creak_timer -= dt_block * rate;
            if self.creak_timer <= 0.0 {
                self.creak_timer = 0.7 + 1.4 * self.rng_l.unit();
                self.creak_env = 1.0;
                self.creak_age = 0.0;
                self.creak_dur = 0.45 + 0.65 * self.rng_l.unit();
                self.creak_freq = 145.0 + 130.0 * self.rng_l.unit();
                self.creak_phase = 0.0;
                self.creak_amp =
                    cfg.tree_creak_gain * amb.trees_nearby * (0.5 + 0.5 * self.rng_l.unit());
                self.creak_pan = (self.rng_r.unit() * 2.0 - 1.0) * 0.8;
                self.creak_bp
                    .set_params(self.creak_freq * 1.4, 5.5, self.sample_rate);
            }
        }
    }

    #[inline]
    pub fn render_sample(&mut self) -> (f32, f32) {
        let gb = self.bed_gain.step(self.t_bed);
        let gr = self.ridge_gain.step(self.t_ridge);
        let grm = self.rumble_gain.step(self.t_rumble);

        if gb == 0.0 && gr == 0.0 && grm == 0.0 && self.creak_env == 0.0 {
            return (0.0, 0.0);
        }

        let pl = self.pink_l.process(self.rng_l.white());
        let pr = self.pink_r.process(self.rng_r.white());

        let mut l = 0.0;
        let mut r = 0.0;

        if gb > 0.0 {
            l += self.bed_l.process_lp(pl) * gb * self.sway_l;
            r += self.bed_r.process_lp(pr) * gb * self.sway_r;
        }
        if gr > 0.0 {
            let whistle = self.ridge_bp.process_bp((pl + pr) * 0.5) * gr * self.sway_l;
            l += whistle * 0.85;
            r += whistle * 0.95;
        }
        if grm > 0.0 {
            let rmb = self.rumble_lp.process((pl + pr) * 0.5) * grm * 1.4;
            l += rmb;
            r += rmb;
        }

        if self.creak_env > 0.0 {
            self.creak_age += 1.0 / self.sample_rate;
            let u = (self.creak_age / self.creak_dur).clamp(0.0, 1.0);
            if u >= 1.0 {
                self.creak_env = 0.0;
            } else {
                // Slow organic bow-like wood groan with pitch sag.
                let env = (u * std::f32::consts::PI).sin().powf(1.5);
                let pitch = self.creak_freq * (1.0 - 0.22 * u + 0.04 * (u * 19.0).sin());
                self.creak_phase += pitch / self.sample_rate;
                if self.creak_phase >= 1.0 {
                    self.creak_phase -= 1.0;
                }
                // Soft saw-pulse filtered through resonant wood body.
                let saw = self.creak_phase * 2.0 - 1.0;
                let wood = self.creak_bp.process_bp(saw * 0.6 + pl * 0.25);
                let s = wood * env * self.creak_amp;
                let (cl, cr) = pan_gains(self.creak_pan);
                l += s * cl;
                r += s * cr;
            }
        }

        (l, r)
    }
}

// ============================================================================
const MAX_UI_VOICES: usize = 8;

#[derive(Clone, Copy, Debug)]
struct UiSlot {
    sound: Option<UiSound>,
    age: f32,
    duration: f32,
    amp: f32,
    phase_a: f32,
    phase_b: f32,
    phase_c: f32,
}

impl Default for UiSlot {
    fn default() -> Self {
        Self {
            sound: None,
            age: 0.0,
            duration: 0.05,
            amp: 0.0,
            phase_a: 0.0,
            phase_b: 0.0,
            phase_c: 0.0,
        }
    }
}

/// Polyphonic synthesizer for snappy early-2000s console menu cues.
pub struct UiVoiceBank {
    sample_rate: f32,
    slots: [UiSlot; MAX_UI_VOICES],
    cursor: usize,
}

impl UiVoiceBank {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            slots: [UiSlot::default(); MAX_UI_VOICES],
            cursor: 0,
        }
    }

    pub fn trigger(&mut self, sound: UiSound, cfg: &UiConfig) {
        let idx = self
            .slots
            .iter()
            .position(|s| s.sound.is_none())
            .unwrap_or_else(|| {
                let c = self.cursor;
                self.cursor = (self.cursor + 1) % MAX_UI_VOICES;
                c
            });

        let (duration, amp) = match sound {
            UiSound::Move => (0.042, cfg.move_gain),
            UiSound::Select => (0.125, cfg.select_gain),
            UiSound::Back => (0.095, cfg.back_gain),
            UiSound::Drop => (0.320, cfg.drop_gain),
        };

        self.slots[idx] = UiSlot {
            sound: Some(sound),
            age: 0.0,
            duration,
            amp,
            phase_a: 0.0,
            phase_b: 0.0,
            phase_c: 0.0,
        };
    }

    #[inline]
    pub fn render_sample(&mut self) -> (f32, f32) {
        let mut l = 0.0;
        let mut r = 0.0;
        let dt = 1.0 / self.sample_rate;

        for slot in &mut self.slots {
            let Some(sound) = slot.sound else {
                continue;
            };
            slot.age += dt;
            if slot.age >= slot.duration {
                slot.sound = None;
                continue;
            }
            let t = slot.age;
            let atk = (t / 0.002).min(1.0);
            let rel = ((slot.duration - t) / 0.008).min(1.0);

            match sound {
                UiSound::Move => {
                    // Crisp glassy tick-blip: rapid upward pitch flick.
                    let freq = 740.0 + 360.0 * (1.0 - (-t * 90.0).exp());
                    slot.phase_a += freq * dt;
                    slot.phase_b += (freq * 2.0) * dt;
                    let env = (-t * 72.0).exp() * atk * rel;
                    let s = ((slot.phase_a * TAU).sin() * 0.78 + (slot.phase_b * TAU).sin() * 0.22)
                        * env
                        * slot.amp;
                    l += s;
                    r += s;
                }
                UiSound::Select => {
                    // Clean two-step ascending fifth chime with subtle stereo shimmer.
                    let freq = if t < 0.038 { 659.25 } else { 987.77 };
                    slot.phase_a += freq * dt;
                    slot.phase_b += (freq * 2.003) * dt;
                    let step_t = if t < 0.038 { t } else { t - 0.038 };
                    let env = (-step_t * 28.0).exp() * atk * rel;
                    let base = (slot.phase_a * TAU).sin() * 0.75;
                    let shimmer = (slot.phase_b * TAU).sin() * 0.25 * (-step_t * 45.0).exp();
                    l += (base + shimmer) * env * slot.amp;
                    r += (base - shimmer * 0.6) * env * slot.amp;
                }
                UiSound::Back => {
                    // Crisp descending double-blip.
                    let freq = if t < 0.036 { 587.33 } else { 392.0 };
                    slot.phase_a += freq * dt;
                    slot.phase_b += (freq * 1.5) * dt;
                    let step_t = if t < 0.036 { t } else { t - 0.036 };
                    let env = (-step_t * 36.0).exp() * atk * rel;
                    let s = ((slot.phase_a * TAU).sin() * 0.8 + (slot.phase_b * TAU).sin() * 0.2)
                        * env
                        * slot.amp;
                    l += s;
                    r += s;
                }
                UiSound::Drop => {
                    // Resonant confirm sub-bloom + rising crystalline triad (A4 -> E5 -> A5).
                    let sub_freq = 165.0 * (1.0 - 0.15 * (t / slot.duration));
                    slot.phase_c += sub_freq * dt;
                    let sub = (slot.phase_c * TAU).sin() * (-t * 9.0).exp() * 0.5;

                    let (note_f, nt) = if t < 0.055 {
                        (440.0, t)
                    } else if t < 0.115 {
                        (659.25, t - 0.055)
                    } else {
                        (880.0, t - 0.115)
                    };
                    slot.phase_a += note_f * dt;
                    slot.phase_b += (note_f * 2.005) * dt;
                    let n_env = (-nt * 16.0).exp();
                    let chime = (slot.phase_a * TAU).sin() * 0.72
                        + (slot.phase_b * TAU).sin() * 0.28 * (-nt * 30.0).exp();
                    let sl = (sub + chime * n_env * 0.65) * atk * rel * slot.amp;
                    let sr = (sub + chime * n_env * 0.60) * atk * rel * slot.amp;
                    l += sl;
                    r += sr;
                }
            }
        }

        (l, r)
    }
}

/// Gate envelope that cuts all snow voices within ~60 ms on takeoff and
/// smoothly restores them on landing.
pub struct AirborneGate {
    env: AttackRelease,
}

impl AirborneGate {
    pub fn new(sample_rate: f32, cut_ms: f32, recover_ms: f32) -> Self {
        // An exponential decay reaches -30 dB (~0.0316) in 3.45 * tau.
        // Setting tau = cut_ms / 4.2 guarantees >36 dB attenuation within `cut_ms`
        // and >60 dB within 100 ms.
        let cut_tau = (cut_ms * 1e-3 / 4.2).max(0.002);
        let rec_tau = (recover_ms * 1e-3 / 3.0).max(0.002);
        Self {
            env: AttackRelease::new(1.0, rec_tau, cut_tau, sample_rate),
        }
    }

    pub fn configure(&mut self, sample_rate: f32, cut_ms: f32, recover_ms: f32) {
        let cut_tau = (cut_ms * 1e-3 / 4.2).max(0.002);
        let rec_tau = (recover_ms * 1e-3 / 3.0).max(0.002);
        self.env.set_times(rec_tau, cut_tau, sample_rate);
    }

    #[inline]
    pub fn step(&mut self, airborne: bool) -> f32 {
        self.env.step(if airborne { 0.0 } else { 1.0 })
    }
}

// ============================================================================
// 9. TailEchoQueue (distance-delayed ski-tail texture echoes ~1.0 m behind shovel)
// ============================================================================

const MAX_TAIL_ECHOES: usize = 24;

#[derive(Clone, Copy, Debug)]
pub struct PendingTailEcho {
    pub active: bool,
    pub(super) kind: Kind,
    pub ski: u8,
    pub trigger_dist_m: f64,
    pub age_s: f32,
    pub amp: f32,

    pub pan: f32,
}

impl Default for PendingTailEcho {
    fn default() -> Self {
        Self {
            active: false,
            kind: Kind::Rut,
            ski: 0,
            trigger_dist_m: 0.0,
            age_s: 0.0,
            amp: 0.0,

            pan: 0.0,
        }
    }
}

/// Fixed-capacity spatial delay queue that fires quieter, darker tail echoes
/// when a ski has travelled `offset_m` (~1.0 m) past a shovel texture event.
pub struct TailEchoQueue {
    slots: [PendingTailEcho; MAX_TAIL_ECHOES],
    cursor: usize,
}

impl Default for TailEchoQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl TailEchoQueue {
    pub const fn new() -> Self {
        Self {
            slots: [PendingTailEcho {
                active: false,
                kind: Kind::Rut,
                ski: 0,
                trigger_dist_m: 0.0,
                age_s: 0.0,
                amp: 0.0,

                pan: 0.0,
            }; MAX_TAIL_ECHOES],
            cursor: 0,
        }
    }

    pub(super) fn schedule(
        &mut self,
        kind: Kind,
        ski: u8,
        current_dist_m: f64,
        offset_m: f32,
        amp: f32,

        pan: f32,
    ) {
        if offset_m <= 0.01 || amp <= 1.0e-4 {
            return;
        }
        let idx = self
            .slots
            .iter()
            .position(|s| !s.active)
            .unwrap_or_else(|| {
                let c = self.cursor;
                self.cursor = (self.cursor + 1) % MAX_TAIL_ECHOES;
                c
            });
        self.slots[idx] = PendingTailEcho {
            active: true,
            kind,
            ski: ski.min(1),
            trigger_dist_m: current_dist_m + f64::from(offset_m),
            age_s: 0.0,
            amp,

            pan,
        };
    }

    /// Advances ages, expires stale echoes, and invokes `on_ready` for every
    /// tail echo whose ski has covered its scheduled distance while on snow.
    pub fn poll(
        &mut self,
        ski_dist_m: [f64; 2],
        ski_loads: [f32; 2],
        airborne: bool,
        dt_s: f32,
        max_age_s: f32,
        mut on_ready: impl FnMut(PendingTailEcho),
    ) {
        let max_age = max_age_s.max(0.2);
        for slot in &mut self.slots {
            if !slot.active {
                continue;
            }
            slot.age_s += dt_s;
            if slot.age_s > max_age {
                slot.active = false;
                continue;
            }
            let idx = usize::from(slot.ski.min(1));
            if !airborne && ski_loads[idx] > 5.0 && ski_dist_m[idx] >= slot.trigger_dist_m {
                let ready = *slot;
                slot.active = false;
                on_ready(ready);
            }
        }
    }
}
