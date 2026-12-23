//! Allocation-free, panic-free, denormal-safe DSP building blocks.

use std::f32::consts::{PI, TAU};

use crate::audio::config::MasterConfig;

/// Flushes subnormal/tiny values to true zero so filters never suffer denormal
/// CPU stalls and silence decays cleanly to `0.0`.
#[inline]
pub fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1.0e-20 || !x.is_finite() {
        0.0
    } else {
        x
    }
}

/// Fast deterministic PRNG (xoshiro/PCG-style splitmix step) for audio noise.
#[derive(Clone, Copy, Debug)]
pub struct NoiseRng {
    state: u64,
    inc: u64,
}

impl NoiseRng {
    pub const fn new(seed: u64, stream: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
            inc: (stream << 1) | 1,
        }
    }

    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        xorshifted.rotate_right((old >> 59) as u32)
    }

    /// Uniform in `[0.0, 1.0)`.
    #[inline]
    pub fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    /// White noise in `[-1.0, 1.0]`.
    #[inline]
    pub fn white(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// Paul Kellet 3-pole economy pink noise filter (~-3 dB/octave).
#[derive(Clone, Copy, Debug, Default)]
pub struct PinkFilter {
    b0: f32,
    b1: f32,
    b2: f32,
}

impl PinkFilter {
    #[inline]
    pub fn process(&mut self, white: f32) -> f32 {
        self.b0 = flush_denormal(0.99765 * self.b0 + white * 0.099_046_0);
        self.b1 = flush_denormal(0.96300 * self.b1 + white * 0.296_516_4);
        self.b2 = flush_denormal(0.57000 * self.b2 + white * 1.052_691_3);
        (self.b0 + self.b1 + self.b2 + white * 0.1848) * 0.24
    }
}

/// Exponential one-pole parameter smoother that snaps cleanly to true zero
/// when decaying toward zero.
#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    value: f32,
    coeff: f32,
}

impl Smoother {
    pub fn new(initial: f32, time_constant_s: f32, sample_rate: f32) -> Self {
        Self {
            value: initial,
            coeff: one_pole_coeff(time_constant_s, sample_rate),
        }
    }

    pub fn set_time_constant(&mut self, time_constant_s: f32, sample_rate: f32) {
        self.coeff = one_pole_coeff(time_constant_s, sample_rate);
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[inline]
    pub fn reset(&mut self, value: f32) {
        self.value = value;
    }

    #[inline]
    pub fn step(&mut self, target: f32) -> f32 {
        let t = if target.is_finite() { target } else { 0.0 };
        self.value += (t - self.value) * self.coeff;
        if t == 0.0 && self.value.abs() < 1.0e-6 {
            self.value = 0.0;
        } else {
            self.value = flush_denormal(self.value);
        }
        self.value
    }
}

/// Asymmetric attack/release envelope smoother.
#[derive(Clone, Copy, Debug)]
pub struct AttackRelease {
    value: f32,
    attack: f32,
    release: f32,
}

impl AttackRelease {
    pub fn new(initial: f32, attack_s: f32, release_s: f32, sample_rate: f32) -> Self {
        Self {
            value: initial,
            attack: one_pole_coeff(attack_s, sample_rate),
            release: one_pole_coeff(release_s, sample_rate),
        }
    }

    pub fn set_times(&mut self, attack_s: f32, release_s: f32, sample_rate: f32) {
        self.attack = one_pole_coeff(attack_s, sample_rate);
        self.release = one_pole_coeff(release_s, sample_rate);
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[inline]
    pub fn step(&mut self, target: f32) -> f32 {
        let t = if target.is_finite() { target } else { 0.0 };
        let c = if t > self.value {
            self.attack
        } else {
            self.release
        };
        self.value += (t - self.value) * c;
        if t == 0.0 && self.value.abs() < 1.0e-6 {
            self.value = 0.0;
        } else {
            self.value = flush_denormal(self.value);
        }
        self.value
    }
}

/// Computes `1 - exp(-1 / (tau * sr))`, safely clamped.
#[inline]
pub fn one_pole_coeff(time_constant_s: f32, sample_rate: f32) -> f32 {
    let tau = time_constant_s.max(1.0e-5);
    let sr = sample_rate.max(1000.0);
    1.0 - (-1.0 / (tau * sr)).exp()
}

/// Simple one-pole lowpass filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePoleLp {
    z: f32,
    coeff: f32,
}

impl OnePoleLp {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let mut f = Self::default();
        f.set_cutoff(cutoff_hz, sample_rate);
        f
    }

    pub fn set_cutoff(&mut self, cutoff_hz: f32, sample_rate: f32) {
        let fc = cutoff_hz.clamp(5.0, sample_rate * 0.45);
        self.coeff = 1.0 - (-TAU * fc / sample_rate.max(1000.0)).exp();
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.z += (x - self.z) * self.coeff;
        self.z = flush_denormal(self.z);
        if x == 0.0 && self.z.abs() < 1.0e-9 {
            self.z = 0.0;
        }
        self.z
    }
}

/// DC-blocking one-pole highpass filter (~18 Hz).
#[derive(Clone, Copy, Debug)]
pub struct DcBlocker {
    x1: f32,
    y1: f32,
    r: f32,
}

impl DcBlocker {
    pub fn new(sample_rate: f32) -> Self {
        let r = 1.0 - (TAU * 18.0 / sample_rate.max(1000.0)).min(0.1);
        Self {
            x1: 0.0,
            y1: 0.0,
            r,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = flush_denormal(y);
        if x == 0.0 && self.y1.abs() < 1.0e-9 {
            self.y1 = 0.0;
        }
        self.y1
    }
}

/// Cytomic / Andrew Simper TPT (topology-preserving transform) State Variable Filter.
///
/// Unconditionally stable under fast cutoff/Q modulation and yields simultaneous
/// lowpass, bandpass, and highpass outputs with minimal CPU cost.
#[derive(Clone, Copy, Debug)]
pub struct Svf {
    ic1eq: f32,
    ic2eq: f32,
    g: f32,
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SvfOut {
    pub low: f32,
    pub band: f32,
    pub high: f32,
}

impl Default for Svf {
    fn default() -> Self {
        Self::new(1000.0, 0.707, 48_000.0)
    }
}

impl Svf {
    pub fn new(cutoff_hz: f32, q: f32, sample_rate: f32) -> Self {
        let mut s = Self {
            ic1eq: 0.0,
            ic2eq: 0.0,
            g: 0.0,
            k: 1.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
        };
        s.set_params(cutoff_hz, q, sample_rate);
        s
    }

    /// Updates filter coefficients. Safe to call per control block (e.g. every 16 samples).
    #[inline]
    pub fn set_params(&mut self, cutoff_hz: f32, q: f32, sample_rate: f32) {
        let sr = sample_rate.max(1000.0);
        let fc = cutoff_hz.clamp(18.0, sr * 0.44);
        let q_clamped = q.clamp(0.35, 16.0);
        let g = (PI * fc / sr).tan();
        let k = 1.0 / q_clamped;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        self.g = g;
        self.k = k;
        self.a1 = a1;
        self.a2 = a2;
        self.a3 = a3;
    }

    #[inline]
    pub fn process(&mut self, v0: f32) -> SvfOut {
        let v3 = v0 - self.ic2eq;
        let v1 = self.a1 * self.ic1eq + self.a2 * v3;
        let v2 = self.ic2eq + self.a2 * self.ic1eq + self.a3 * v3;
        self.ic1eq = flush_denormal(2.0 * v1 - self.ic1eq);
        self.ic2eq = flush_denormal(2.0 * v2 - self.ic2eq);
        if v0 == 0.0 && self.ic1eq.abs() < 1.0e-8 && self.ic2eq.abs() < 1.0e-8 {
            self.ic1eq = 0.0;
            self.ic2eq = 0.0;
        }
        let high = v0 - self.k * v1 - v2;
        SvfOut {
            low: v2,
            // Unity-gain (0 dB peak) bandpass so raising Q never blows up output level.
            band: self.k * v1,
            high,
        }
    }

    #[inline]
    pub fn process_lp(&mut self, v0: f32) -> f32 {
        self.process(v0).low
    }

    #[inline]
    pub fn process_bp(&mut self, v0: f32) -> f32 {
        self.process(v0).band
    }

    #[inline]
    pub fn process_hp(&mut self, v0: f32) -> f32 {
        self.process(v0).high
    }
}

/// Equal-power stereo panning (`pan` in `-1.0..=1.0`).
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * (std::f32::consts::FRAC_PI_4);
    (angle.cos(), angle.sin())
}

/// Smooth Padé-approximated soft saturation (`tanh`) with exact unit slope near
/// zero and zero transcendental calls per sample.
#[inline]
pub fn soft_clip(x: f32, drive: f32) -> f32 {
    let d = drive.max(0.25);
    let u = (x * d).clamp(-3.0, 3.0);
    let u2 = u * u;
    let t = u * (27.0 + u2) / (27.0 + 9.0 * u2);
    let dc = d.min(3.0);
    let d2 = dc * dc;
    let norm = dc * (27.0 + d2) / (27.0 + 9.0 * d2);
    t / norm
}

/// Maximum lookahead buffer frames for the master limiter (128 frames = 2.66 ms @ 48 kHz).
const LIMITER_MAX_DELAY: usize = 128;

/// Stereo master dynamics chain: DC block -> bus compressor -> soft clip ->
/// lookahead true-peak-safe limiter (guaranteed `<= 0.98`).
pub struct MasterBus {
    sample_rate: f32,
    dc_l: DcBlocker,
    dc_r: DcBlocker,
    hf_l: OnePoleLp,
    hf_r: OnePoleLp,
    comp_env: f32,
    comp_attack: f32,
    comp_release: f32,
    delay_l: [f32; LIMITER_MAX_DELAY],
    delay_r: [f32; LIMITER_MAX_DELAY],
    delay_pos: usize,
    delay_len: usize,
    lim_gain: f32,
    lim_attack: f32,
    lim_release: f32,
    prev_l: f32,
    prev_r: f32,
}

impl MasterBus {
    pub fn new(sample_rate: f32, cfg: &MasterConfig) -> Self {
        let delay_len = ((sample_rate * 0.0015).round() as usize).clamp(8, LIMITER_MAX_DELAY - 1);
        let mut bus = Self {
            sample_rate,
            dc_l: DcBlocker::new(sample_rate),
            dc_r: DcBlocker::new(sample_rate),
            hf_l: OnePoleLp::new(9_500.0, sample_rate),
            hf_r: OnePoleLp::new(9_500.0, sample_rate),
            comp_env: 0.0,
            comp_attack: 0.0,
            comp_release: 0.0,
            delay_l: [0.0; LIMITER_MAX_DELAY],
            delay_r: [0.0; LIMITER_MAX_DELAY],
            delay_pos: 0,
            delay_len,
            lim_gain: 1.0,
            lim_attack: 0.0,
            lim_release: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
        };
        bus.configure(cfg);
        bus
    }

    pub fn configure(&mut self, cfg: &MasterConfig) {
        self.comp_attack = one_pole_coeff(cfg.comp_attack_ms * 1e-3, self.sample_rate);
        self.comp_release = one_pole_coeff(cfg.comp_release_ms * 1e-3, self.sample_rate);
        // Fast attack over ~1/3 of the lookahead window so peaks are caught smoothly.
        let lookahead_s = self.delay_len as f32 / self.sample_rate.max(1000.0);
        self.lim_attack = one_pole_coeff((lookahead_s * 0.25).max(1e-4), self.sample_rate);
        self.lim_release = one_pole_coeff(cfg.limiter_release_ms * 1e-3, self.sample_rate);
    }

    #[inline]
    pub fn process(&mut self, in_l: f32, in_r: f32, cfg: &MasterConfig) -> (f32, f32) {
        let mut l = if in_l.is_finite() { in_l } else { 0.0 };
        let mut r = if in_r.is_finite() { in_r } else { 0.0 };

        l = self.dc_l.process(l);
        r = self.dc_r.process(r);
        // Gentle ultrasonic rolloff keeps high-frequency snow hiss smooth and true-peak safe.
        l = self.hf_l.process(l);
        r = self.hf_r.process(r);

        // 1. Gentle stereo-linked bus compressor (soft knee).
        let level = l.abs().max(r.abs());
        let c = if level > self.comp_env {
            self.comp_attack
        } else {
            self.comp_release
        };
        self.comp_env += (level - self.comp_env) * c;
        if level == 0.0 && self.comp_env < 1.0e-7 {
            self.comp_env = 0.0;
        }

        let thresh = cfg.comp_threshold.clamp(0.1, 0.95);
        let ratio = cfg.comp_ratio.clamp(1.0, 12.0);
        let comp_gain = if self.comp_env > thresh {
            let compressed = thresh + (self.comp_env - thresh) / ratio;
            compressed / self.comp_env
        } else {
            1.0
        };
        l *= comp_gain;
        r *= comp_gain;

        // 2. Subtle harmonic soft-clipping before limiting.
        let drive = cfg.soft_clip_drive.clamp(0.5, 3.0);
        l = soft_clip(l, drive);
        r = soft_clip(r, drive);

        // 3. Lookahead true-peak-safe limiter.
        // Estimate inter-sample peak via 2x linear/parabolic overshoot guard.
        let mid_l = 0.5 * (l + self.prev_l) + 0.125 * (l - self.prev_l).abs();
        let mid_r = 0.5 * (r + self.prev_r) + 0.125 * (r - self.prev_r).abs();
        self.prev_l = l;
        self.prev_r = r;

        let peak = l.abs().max(r.abs()).max(mid_l.abs()).max(mid_r.abs());
        let ceiling = cfg.limiter_ceiling.clamp(0.5, 0.975);
        let target_gain = if peak > ceiling { ceiling / peak } else { 1.0 };

        let lc = if target_gain < self.lim_gain {
            self.lim_attack
        } else {
            self.lim_release
        };
        self.lim_gain += (target_gain - self.lim_gain) * lc;

        // Push current sample into delay line and read delayed sample.
        let read_pos = (self.delay_pos + LIMITER_MAX_DELAY - self.delay_len) % LIMITER_MAX_DELAY;
        let dl = self.delay_l[read_pos];
        let dr = self.delay_r[read_pos];
        self.delay_l[self.delay_pos] = l;
        self.delay_r[self.delay_pos] = r;
        self.delay_pos = (self.delay_pos + 1) % LIMITER_MAX_DELAY;

        let mut out_l = dl * self.lim_gain;
        let mut out_r = dr * self.lim_gain;

        // Final hard true-peak safety guard strictly below 0.98.
        let hard_ceil = ceiling.min(0.975);
        let post_peak = out_l.abs().max(out_r.abs());
        if post_peak > hard_ceil {
            let s = hard_ceil / post_peak;
            out_l *= s;
            out_r *= s;
        }

        // Clean flush to true zero when silent.
        out_l = flush_denormal(out_l);
        out_r = flush_denormal(out_r);
        if out_l.abs() < 1.0e-8 && level == 0.0 && dl == 0.0 {
            out_l = 0.0;
        }
        if out_r.abs() < 1.0e-8 && level == 0.0 && dr == 0.0 {
            out_r = 0.0;
        }

        (out_l, out_r)
    }
}
