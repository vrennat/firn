//! Procedural skiing, environment, impact, and UI voices.
//!
//! All voices run without heap allocation, locks, or panics. Filter coefficients
//! are refreshed once per control sub-block (`CONTROL_BLOCK` samples) while
//! envelopes and audio signals update every sample.

use std::f32::consts::TAU;

use firn_sim::snow::SurfaceKind;

use crate::audio::config::{
    AmbienceConfig, CrustWetConfig, EdgeConfig, GlideConfig, ImpactsConfig, PowderConfig, UiConfig,
    WindConfig,
};
use crate::audio::dsp::{
    AttackRelease, NoiseRng, OnePoleLp, PinkFilter, Smoother, Svf, flush_denormal, pan_gains,
};
use crate::audio::params::{Ambience, SkiSoundState, SoundEvent, UiSound};

/// Control sub-block length (16 samples ≈ 0.33 ms at 48 kHz).
pub const CONTROL_BLOCK: usize = 16;

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ============================================================================
// 1. EdgeVoice (one per ski, panned)
// ============================================================================

/// Firm-snow edge carve hiss, rough scrape, grip-loss warning flutter, hard-ice
/// stick-slip chatter (15–60 Hz), and rock grinding for one ski.
pub struct EdgeVoice {
    sample_rate: f32,
    rng: NoiseRng,
    pink: PinkFilter,
    carve_bp: Svf,
    carve_air: Svf,
    scrape_bp: Svf,
    flutter_bp: Svf,
    ice_res_a: Svf,
    ice_res_b: Svf,
    rock_bp: Svf,
    // Modulator phases & distance-driven scrape grain state.
    flutter_phase: f32,
    chatter_phase: f32,
    chatter_jitter: f32,
    chatter_spacing_m: f32,
    scrape_dist_m: f32,
    scrape_next_spacing_m: f32,
    scrape_grain_base_m: f32,
    scrape_grain_env: f32,
    scrape_grain_decay: f32,
    // Smoothed gains & pan.
    carve_gain: Smoother,
    scrape_gain: Smoother,
    flutter_gain: Smoother,
    ice_gain: Smoother,
    rock_gain: Smoother,
    pan: Smoother,
    // Smoothed rates & filter cutoffs (prevents filter pops on instant parameter steps).
    flutter_rate: f32,
    chatter_rate: f32,
    carve_bright: f32,
    carve_fc_sm: f32,
    scrape_fc_sm: f32,
    flutter_fc_sm: f32,
    ice_shift_sm: f32,
    rock_fc_sm: f32,
    // Target gains updated per control block.
    t_carve: f32,
    t_scrape: f32,
    t_flutter: f32,
    t_ice: f32,
    t_rock: f32,
    t_pan: f32,
}

impl EdgeVoice {
    pub fn new(sample_rate: f32, seed: u64, smooth_s: f32) -> Self {
        Self {
            sample_rate,
            rng: NoiseRng::new(seed, 11),
            pink: PinkFilter::default(),
            carve_bp: Svf::new(1800.0, 1.4, sample_rate),
            carve_air: Svf::new(3600.0, 0.9, sample_rate),
            scrape_bp: Svf::new(850.0, 1.1, sample_rate),
            flutter_bp: Svf::new(1450.0, 4.5, sample_rate),
            ice_res_a: Svf::new(1580.0, 5.2, sample_rate),
            ice_res_b: Svf::new(3150.0, 5.2, sample_rate),
            rock_bp: Svf::new(1400.0, 2.2, sample_rate),
            flutter_phase: 0.0,
            chatter_phase: 0.0,
            chatter_jitter: 1.0,
            chatter_spacing_m: 0.46,
            scrape_dist_m: 0.0,
            scrape_next_spacing_m: 0.065,
            scrape_grain_base_m: 0.065,
            scrape_grain_env: 0.0,
            scrape_grain_decay: (-1.0 / (0.008 * sample_rate)).exp(),
            carve_gain: Smoother::new(0.0, smooth_s, sample_rate),
            scrape_gain: Smoother::new(0.0, smooth_s, sample_rate),
            flutter_gain: Smoother::new(0.0, smooth_s * 0.6, sample_rate),
            ice_gain: Smoother::new(0.0, smooth_s, sample_rate),
            rock_gain: Smoother::new(0.0, smooth_s, sample_rate),
            pan: Smoother::new(0.0, smooth_s, sample_rate),
            flutter_rate: 28.0,
            chatter_rate: 26.0,
            carve_bright: 0.0,
            carve_fc_sm: 1800.0,
            scrape_fc_sm: 850.0,
            flutter_fc_sm: 1450.0,
            ice_shift_sm: 1.0,
            rock_fc_sm: 1400.0,
            t_carve: 0.0,
            t_scrape: 0.0,
            t_flutter: 0.0,
            t_ice: 0.0,
            t_rock: 0.0,
            t_pan: 0.0,
        }
    }

    pub fn update_control(
        &mut self,
        ski: &SkiSoundState,
        cfg: &EdgeConfig,
        muffle: f32,
        smooth_s: f32,
    ) {
        self.carve_gain
            .set_time_constant(smooth_s, self.sample_rate);
        self.scrape_gain
            .set_time_constant(smooth_s, self.sample_rate);
        self.flutter_gain
            .set_time_constant(smooth_s * 0.6, self.sample_rate);
        self.ice_gain.set_time_constant(smooth_s, self.sample_rate);
        self.rock_gain.set_time_constant(smooth_s, self.sample_rate);
        self.pan.set_time_constant(smooth_s, self.sample_rate);

        self.t_pan = ski.pan;

        // Moving and loaded on the snow?
        let speed_norm = (ski.speed / 24.0).clamp(0.0, 1.4);
        let speed_gate = smoothstep(0.4, 2.2, ski.speed);
        let load_norm = (ski.load / 900.0).clamp(0.0, 1.8);
        let force_norm = (ski.side_force / 750.0).clamp(0.0, 1.6);
        let edge_engage = smoothstep(0.05, 0.35, ski.edge_angle)
            .max(smoothstep(80.0, 350.0, ski.side_force))
            .max(smoothstep(0.4, 2.0, ski.slip_speed));
        let contact = smoothstep(15.0, 140.0, ski.load);

        // Firmness factor: edge bite belongs to firm/groomed/windpack/ice/crust, not deep powder.
        let powder_suppress = 1.0 - smoothstep(0.08, 0.24, ski.sinkage);
        let firmness = match ski.surface {
            SurfaceKind::Powder => (ski.hardness * 0.5).clamp(0.0, 0.35) * powder_suppress,
            SurfaceKind::Wet => 0.45 * powder_suppress,
            SurfaceKind::Rock => 0.25,
            SurfaceKind::Ice => 1.0,
            SurfaceKind::Groomed | SurfaceKind::WindPack | SurfaceKind::Crust => {
                (0.45 + 0.55 * ski.hardness) * powder_suppress.max(0.3)
            }
            SurfaceKind::Hoar => 0.35 * powder_suppress,
        };

        let active = speed_gate * contact * edge_engage * firmness;
        let slip_factor =
            smoothstep(0.5, 4.5, ski.slip_speed).max(smoothstep(0.45, 0.95, ski.grip_used) * 0.75);

        // Hard ice stick-slip chatter weight (hardness near 1 or SurfaceKind::Ice).
        let ice_weight = if ski.surface == SurfaceKind::Ice {
            1.0
        } else {
            smoothstep(0.72, 0.96, ski.hardness)
        };
        let ice_slide = (0.35
            + 0.65 * smoothstep(0.3, 3.0, ski.slip_speed)
            + 0.45 * smoothstep(0.35, 0.95, ski.grip_used))
        .clamp(0.0, 1.35);
        // Duck continuous smooth carve/scrape slightly on ice so stick-slip chatter dominates.
        let non_ice_share = 1.0 - 0.68 * ice_weight * ice_slide.min(1.0);

        // Clean carve hiss: dominant at low slip, brightens strongly with speed and edge force.
        let clean_share = (1.0 - 0.55 * slip_factor).max(0.22);
        self.t_carve = cfg.carve_gain
            * active
            * clean_share
            * non_ice_share
            * (0.35 + 0.65 * speed_norm)
            * (0.45 + 0.55 * (load_norm * 0.5 + force_norm * 0.5));

        // Rough scrape: rises with slip_speed and grip_used.
        let scrape_drive = smoothstep(0.35, 3.8, ski.slip_speed) * 0.7
            + smoothstep(0.45, 1.0, ski.grip_used) * 0.5;
        self.t_scrape = cfg.scrape_gain
            * speed_gate
            * contact
            * firmness
            * non_ice_share
            * scrape_drive.clamp(0.0, 1.25)
            * (0.4 + 0.6 * speed_norm);

        // Grip-loss warning flutter above grip_used ~0.75 (attenuated slightly on ice
        // where stick-slip chatter already dominates).
        let flutter_env = smoothstep(cfg.flutter_threshold, 0.98, ski.grip_used);
        self.t_flutter = cfg.flutter_gain
            * speed_gate
            * contact
            * firmness
            * (1.0 - 0.45 * ice_weight)
            * flutter_env
            * (0.5 + 0.5 * speed_norm);

        self.t_ice = cfg.ice_chatter_gain
            * speed_gate
            * contact
            * ice_weight
            * edge_engage.max(0.35)
            * ice_slide
            * (0.45 + 0.55 * speed_norm);

        // Rock grinding.
        let rock_w = if ski.surface == SurfaceKind::Rock {
            1.0
        } else {
            0.0
        };
        self.t_rock =
            cfg.rock_grind_gain * speed_gate * contact * rock_w * (0.4 + 0.6 * speed_norm);

        // Filter frequencies: smooth per control block so sudden parameter steps never pop.
        let dt_block = CONTROL_BLOCK as f32 / self.sample_rate;
        let fc_alpha = 1.0 - (-dt_block / smooth_s.max(0.004)).exp();

        let muffle_scale = 1.0 - 0.55 * muffle;
        let target_carve_fc = ((cfg.carve_base_hz
            + ski.speed * cfg.carve_speed_hz
            + force_norm * cfg.carve_force_hz)
            * muffle_scale)
            .clamp(500.0, 4200.0);
        self.carve_fc_sm += (target_carve_fc - self.carve_fc_sm) * fc_alpha;
        let carve_air_fc = (self.carve_fc_sm * 1.65).clamp(1100.0, 5800.0);
        let target_bright = smoothstep(4.0, 26.0, ski.speed) * (1.0 - 0.65 * muffle);
        self.carve_bright += (target_bright - self.carve_bright) * fc_alpha;
        self.carve_bp
            .set_params(self.carve_fc_sm, cfg.carve_q, self.sample_rate);
        self.carve_air
            .set_params(carve_air_fc, 1.25, self.sample_rate);

        let target_scrape_fc =
            ((cfg.scrape_base_hz + ski.speed * cfg.scrape_speed_hz + ski.hardness * 550.0)
                * muffle_scale)
                .clamp(300.0, 3400.0);
        self.scrape_fc_sm += (target_scrape_fc - self.scrape_fc_sm) * fc_alpha;
        self.scrape_bp
            .set_params(self.scrape_fc_sm, cfg.scrape_q, self.sample_rate);

        let target_flutter_fc =
            (cfg.flutter_tone_hz + ski.speed * 32.0 + ski.hardness * 320.0).clamp(700.0, 2600.0);
        self.flutter_fc_sm += (target_flutter_fc - self.flutter_fc_sm) * fc_alpha;
        self.flutter_bp
            .set_params(self.flutter_fc_sm, 4.2, self.sample_rate);
        self.flutter_rate = (cfg.flutter_rate_min_hz
            + (cfg.flutter_rate_max_hz - cfg.flutter_rate_min_hz)
                * ((ski.grip_used - cfg.flutter_threshold)
                    / (1.0 - cfg.flutter_threshold).max(0.05))
                .clamp(0.0, 1.0))
        .clamp(15.0, 58.0);

        // Distance-driven scrape grain spacing and stick-slip chatter spatial pitch.
        self.scrape_grain_base_m = cfg.scrape_grain_spacing_m.clamp(0.015, 0.35);

        // Stick-slip chatter locks to sliding distance while keeping active high-speed
        // chatter within the physical 15..60 Hz ski-torsion band.
        let slide_speed = ski.speed.hypot(ski.slip_speed * 1.6);
        let target_rate = (slide_speed / cfg.ice_chatter_spacing_m.max(0.1))
            .clamp(cfg.ice_chatter_min_hz, cfg.ice_chatter_max_hz);
        self.chatter_rate = target_rate.clamp(15.0, 60.0);
        // Effective spatial wavelength so d(phase)/dt = slide_speed / chatter_spacing_m,
        // freezing naturally when slide_speed -> 0 and clamping at extreme speeds.
        self.chatter_spacing_m = if slide_speed > 2.5 {
            (slide_speed / self.chatter_rate).max(0.12)
        } else {
            cfg.ice_chatter_spacing_m.max(0.12)
        };

        let target_ice_shift = 0.85 + 0.35 * speed_norm;
        self.ice_shift_sm += (target_ice_shift - self.ice_shift_sm) * fc_alpha;
        self.ice_res_a.set_params(
            cfg.ice_res_a_hz * self.ice_shift_sm,
            cfg.ice_res_q,
            self.sample_rate,
        );
        self.ice_res_b.set_params(
            cfg.ice_res_b_hz * self.ice_shift_sm,
            cfg.ice_res_q * 1.1,
            self.sample_rate,
        );

        let target_rock_fc = (950.0 + ski.speed * 65.0).clamp(500.0, 4800.0);
        self.rock_fc_sm += (target_rock_fc - self.rock_fc_sm) * fc_alpha;
        self.rock_bp
            .set_params(self.rock_fc_sm, 2.0, self.sample_rate);
    }

    #[inline]
    pub fn render_sample(&mut self, _ds_m: f32, dslip_m: f32) -> (f32, f32) {
        let g_carve = self.carve_gain.step(self.t_carve);
        let g_scrape = self.scrape_gain.step(self.t_scrape);
        let g_flutter = self.flutter_gain.step(self.t_flutter);
        let g_ice = self.ice_gain.step(self.t_ice);
        let g_rock = self.rock_gain.step(self.t_rock);
        let pan = self.pan.step(self.t_pan);

        if g_carve == 0.0 && g_scrape == 0.0 && g_flutter == 0.0 && g_ice == 0.0 && g_rock == 0.0 {
            return (0.0, 0.0);
        }

        let w = self.rng.white();
        let p = self.pink.process(w);
        let mut mono = 0.0;

        if g_carve > 0.0 {
            let core = self.carve_bp.process_bp(w * 0.78 + p * 0.48);
            // Band-limited upper presence keeps carve crisp without Nyquist fizz.
            let air = self.carve_air.process_bp(w) * (0.28 + 0.72 * self.carve_bright);
            mono += (core * 1.15 + air * 0.85) * g_carve;
        }

        if g_scrape > 0.0 {
            // Distance-driven scrape grain: impulses fire as the edge slides across snow grains.
            if dslip_m > 0.0 {
                self.scrape_dist_m += dslip_m;
                if self.scrape_dist_m >= self.scrape_next_spacing_m {
                    self.scrape_dist_m -= self.scrape_next_spacing_m;
                    if self.scrape_dist_m >= self.scrape_next_spacing_m {
                        self.scrape_dist_m = 0.0;
                    }
                    self.scrape_next_spacing_m =
                        self.scrape_grain_base_m * (0.55 + 0.90 * self.rng.unit());
                    self.scrape_grain_env = 1.0;
                }
            }
            let grain_mod = 0.58 + 0.52 * self.scrape_grain_env;
            self.scrape_grain_env *= self.scrape_grain_decay;
            if self.scrape_grain_env < 1.0e-4 {
                self.scrape_grain_env = 0.0;
            }
            let grit = (0.65 + 0.35 * (p * 3.0).clamp(-1.0, 1.0).abs()) * grain_mod;
            let s = self.scrape_bp.process_bp(w * 0.6 + p * 0.8) * grit;
            mono += s * g_scrape * 1.15;
        }

        if g_flutter > 0.0 {
            self.flutter_phase += self.flutter_rate / self.sample_rate;
            if self.flutter_phase >= 1.0 {
                self.flutter_phase -= 1.0;
            }
            // Crisp rhythmic edge-release flutter pulse (0.08..1.0).
            let pulse = 0.08 + 0.92 * (0.5 + 0.5 * (self.flutter_phase * TAU).sin()).powi(2);
            let tone = self.flutter_bp.process_bp(w);
            mono += tone * pulse * g_flutter * 2.4;
        }

        if g_ice > 0.0 {
            // Distance-locked stick-slip chatter: decelerates smoothly to zero as ski stops.
            if dslip_m > 0.0 {
                self.chatter_phase += (dslip_m / self.chatter_spacing_m) * self.chatter_jitter;
                if self.chatter_phase >= 1.0 {
                    self.chatter_phase = self.chatter_phase.fract();
                    // Small cycle-to-cycle jitter (±9%) keeps ice chatter natural, not robotic.
                    self.chatter_jitter = 0.91 + 0.18 * self.rng.unit();
                }
            }
            // Sharp asymmetric stick-slip envelope: rapid catch, fast decay (~15–60 Hz AM).
            let ph = self.chatter_phase;
            let stick_slip = if ph < 0.14 {
                ph * (1.0 / 0.14)
            } else {
                let d = (1.0 - ph) * (1.0 / 0.86);
                d * d * d
            };
            let mod_env = 0.03 + 0.97 * stick_slip;
            let exc = (w * 0.72 + p * 0.45) * mod_env;
            let res_a = self.ice_res_a.process_bp(exc);
            let res_b = self.ice_res_b.process_bp(exc);
            mono += (res_a * 1.85 + res_b * 1.15) * g_ice;
        }

        if g_rock > 0.0 {
            // Coarse mineral scrape with irregular stone ticks.
            let tick = if self.rng.unit() > 0.992 { 2.4 } else { 0.85 };
            let r = self.rock_bp.process_bp(w * tick + p * 0.4);
            mono += r * g_rock * 1.35;
        }

        let (gl, gr) = pan_gains(pan);
        (mono * gl, mono * gr)
    }
}

// ============================================================================
// 2. GlideVoice (broadband base glide + musical corduroy purr)
// ============================================================================

/// Broadband ski-base glide noise plus distance-locked snow micro-grain and
/// band-limited corduroy purr (`distance / 0.025 m`).
pub struct GlideVoice {
    sample_rate: f32,
    rng_l: NoiseRng,
    rng_r: NoiseRng,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    lp_l: Svf,
    lp_r: Svf,
    cord_bp: Svf,
    cord_phase: f32,
    cord_spacing_m: f32,
    cord_freq: f32,
    grain_phase_a: f32,
    grain_phase_b: f32,
    grain_spacing_m: f32,
    cutoff_sm: f32,
    base_gain: Smoother,
    cord_gain: Smoother,
    t_base: f32,
    t_cord: f32,
}

impl GlideVoice {
    pub fn new(sample_rate: f32, smooth_s: f32) -> Self {
        Self {
            sample_rate,
            rng_l: NoiseRng::new(0x1011, 21),
            rng_r: NoiseRng::new(0x2022, 23),
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            lp_l: Svf::new(900.0, 0.72, sample_rate),
            lp_r: Svf::new(900.0, 0.72, sample_rate),
            cord_bp: Svf::new(320.0, 2.8, sample_rate),
            cord_phase: 0.0,
            cord_spacing_m: 0.025,
            cord_freq: 200.0,
            grain_phase_a: 0.0,
            grain_phase_b: 0.31,
            grain_spacing_m: 0.032,
            cutoff_sm: 900.0,
            base_gain: Smoother::new(0.0, smooth_s, sample_rate),
            cord_gain: Smoother::new(0.0, smooth_s, sample_rate),
            t_base: 0.0,
            t_cord: 0.0,
        }
    }

    pub fn update_control(
        &mut self,
        skis: &[SkiSoundState; 2],
        cfg: &GlideConfig,
        muffle: f32,
        smooth_s: f32,
    ) {
        self.base_gain.set_time_constant(smooth_s, self.sample_rate);
        self.cord_gain.set_time_constant(smooth_s, self.sample_rate);

        let speed = 0.5 * (skis[0].speed + skis[1].speed);
        let load = skis[0].load + skis[1].load;
        let speed_gate = smoothstep(0.3, 2.5, speed);
        let contact = smoothstep(20.0, 220.0, load);
        let speed_norm = (speed / 22.0).clamp(0.0, 1.4);

        // Surface brightness and level scaling.
        let mut surface_scale = 0.0;
        let mut surface_bright = 0.0;
        let mut groomed_w = 0.0;
        for s in skis {
            let (sc, br, gr) = match s.surface {
                SurfaceKind::Groomed => (1.0, 1.15, 1.0),
                SurfaceKind::WindPack => (0.95, 1.05, 0.15),
                SurfaceKind::Ice => (0.85, 1.45, 0.0),
                SurfaceKind::Crust => (0.85, 1.25, 0.0),
                SurfaceKind::Powder => (0.55, 0.55, 0.0),
                SurfaceKind::Wet => (0.75, 0.90, 0.0),
                SurfaceKind::Hoar => (0.80, 0.95, 0.0),
                SurfaceKind::Rock => (0.50, 1.35, 0.0),
            };
            surface_scale += sc * 0.5;
            surface_bright += br * 0.5;
            groomed_w += gr * 0.5;
        }

        self.t_base =
            cfg.base_gain * speed_gate * contact * surface_scale * (0.28 + 0.72 * speed_norm);

        let dt_block = CONTROL_BLOCK as f32 / self.sample_rate;
        let fc_alpha = 1.0 - (-dt_block / smooth_s.max(0.004)).exp();
        let muffle_scale = 1.0 - 0.55 * muffle;
        let target_cutoff =
            ((cfg.base_cutoff_hz + speed * cfg.speed_cutoff_hz) * surface_bright * muffle_scale)
                .clamp(220.0, 4400.0);
        self.cutoff_sm += (target_cutoff - self.cutoff_sm) * fc_alpha;
        self.lp_l.set_params(self.cutoff_sm, 0.72, self.sample_rate);
        self.lp_r
            .set_params(self.cutoff_sm * 1.04, 0.72, self.sample_rate);

        // Corduroy purr: rib phase advances directly from distance travelled / 0.025 m.
        // Band-limited so it stays warm and musical (fades gently below 50 Hz and above max_hz).
        let spacing = cfg.corduroy_spacing_m.max(0.005);
        self.cord_spacing_m = spacing;
        self.grain_spacing_m = cfg.grain_spacing_m.clamp(0.008, 0.25);
        let raw_freq = speed / spacing;
        let band_env = smoothstep(45.0, 110.0, raw_freq)
            * (1.0
                - smoothstep(
                    cfg.corduroy_max_hz * 0.75,
                    cfg.corduroy_max_hz * 1.25,
                    raw_freq,
                ));
        self.cord_freq = raw_freq.clamp(40.0, cfg.corduroy_max_hz);
        self.cord_bp.set_params(
            self.cord_freq.clamp(80.0, cfg.corduroy_max_hz),
            2.6,
            self.sample_rate,
        );
        self.t_cord = cfg.corduroy_gain * groomed_w * contact * band_env * (1.0 - 0.7 * muffle);
    }

    #[inline]
    pub fn render_sample(&mut self, ds_m: f32) -> (f32, f32) {
        let gb = self.base_gain.step(self.t_base);
        let gc = self.cord_gain.step(self.t_cord);
        if gb == 0.0 && gc == 0.0 {
            return (0.0, 0.0);
        }

        // Advance snow micro-grain texture strictly by distance travelled.
        let grain_mod = if ds_m > 0.0 {
            self.grain_phase_a = (self.grain_phase_a + ds_m / self.grain_spacing_m).fract();
            self.grain_phase_b =
                (self.grain_phase_b + ds_m / (self.grain_spacing_m * 2.37)).fract();
            0.80 + 0.12 * (self.grain_phase_a * TAU).sin() + 0.08 * (self.grain_phase_b * TAU).cos()
        } else {
            0.80
        };

        let wl = self.rng_l.white();
        let wr = self.rng_r.white();
        let pl = self.pink_l.process(wl);
        let pr = self.pink_r.process(wr);

        let mut l = self.lp_l.process_lp(pl * 0.78 + wl * 0.22) * gb * grain_mod;
        let mut r = self.lp_r.process_lp(pr * 0.78 + wr * 0.22) * gb * grain_mod;

        if gc > 0.0 {
            // Advance corduroy rib phase directly from accumulated travel distance / 0.025 m.
            if ds_m > 0.0 {
                self.cord_phase = (self.cord_phase + ds_m / self.cord_spacing_m).fract();
            }
            let ph = self.cord_phase * TAU;
            // Band-limited soft ribbed purr: fundamental + subtle 2nd harmonic only below ceiling.
            let h2 = if self.cord_freq * 2.0 < 950.0 {
                0.22 * (2.0 * ph).sin()
            } else {
                0.0
            };
            let rib = ph.sin() + h2;
            // Combine gentle tonal hum with rib-modulated filtered noise.
            let noise_rib = self.cord_bp.process_bp((pl + pr) * 0.5) * (0.65 + 0.35 * rib);
            let purr = (rib * 0.28 + noise_rib * 0.85) * gc;
            l += purr;
            r += purr;
        }

        (l, r)
    }
}

// ============================================================================
// 3. PowderVoice (deep billowing rush, muffle factor, load-peak whumps)
// ============================================================================

/// Deep, soft low powder rush driven by sinkage and speed, exporting a muffle
/// factor for the deep-powder hush and firing soft low-end whumps on load peaks.
pub struct PowderVoice {
    sample_rate: f32,
    rng_l: NoiseRng,
    rng_r: NoiseRng,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    lp_l: Svf,
    lp_r: Svf,
    billow_phase_a: f32,
    billow_phase_b: f32,
    billow_rate: f32,
    billow_l: f32,
    billow_r: f32,
    rush_gain: Smoother,
    muffle_smooth: Smoother,
    t_rush: f32,
    t_muffle: f32,
    // Load-peak whump generator.
    prev_load: f32,
    whump_cooldown: f32,
    whump_env: f32,
    whump_decay: f32,
    whump_phase: f32,
    whump_freq: f32,
    whump_amp: f32,
    whump_lp: OnePoleLp,
}

impl PowderVoice {
    pub fn new(sample_rate: f32, smooth_s: f32) -> Self {
        Self {
            sample_rate,
            rng_l: NoiseRng::new(0x3033, 31),
            rng_r: NoiseRng::new(0x4044, 37),
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            lp_l: Svf::new(260.0, 0.65, sample_rate),
            lp_r: Svf::new(280.0, 0.65, sample_rate),
            billow_phase_a: 0.0,
            billow_phase_b: 0.37,
            billow_rate: 0.85,
            billow_l: 0.72,
            billow_r: 0.72,
            rush_gain: Smoother::new(0.0, smooth_s * 1.4, sample_rate),
            muffle_smooth: Smoother::new(0.0, 0.055, sample_rate),
            t_rush: 0.0,
            t_muffle: 0.0,
            prev_load: 0.0,
            whump_cooldown: 0.0,
            whump_env: 0.0,
            whump_decay: (-1.0 / (0.14 * sample_rate)).exp(),
            whump_phase: 0.0,
            whump_freq: 64.0,
            whump_amp: 0.0,
            whump_lp: OnePoleLp::new(150.0, sample_rate),
        }
    }

    /// Updates powder voice and returns the current `muffle` amount (`0..1`)
    /// so other voices hush naturally when buried in deep snow.
    pub fn update_control(
        &mut self,
        skis: &[SkiSoundState; 2],
        cfg: &PowderConfig,
        airborne: bool,
        smooth_s: f32,
    ) -> f32 {
        self.rush_gain
            .set_time_constant(smooth_s * 1.4, self.sample_rate);

        let avg_sink = 0.5 * (skis[0].sinkage + skis[1].sinkage);
        let avg_speed = 0.5 * (skis[0].speed + skis[1].speed);
        let total_load = skis[0].load + skis[1].load;
        let powder_surface = 0.5
            * (if skis[0].surface == SurfaceKind::Powder {
                1.0
            } else {
                1.0 - skis[0].hardness
            } + if skis[1].surface == SurfaceKind::Powder {
                1.0
            } else {
                1.0 - skis[1].hardness
            });

        let depth_factor = smoothstep(0.025, 0.24, avg_sink);
        let speed_factor =
            smoothstep(0.6, 4.0, avg_speed) * (0.35 + 0.65 * (avg_speed / 18.0).clamp(0.0, 1.3));
        let contact = if airborne {
            0.0
        } else {
            smoothstep(20.0, 200.0, total_load)
        };

        self.t_rush =
            cfg.rush_gain * depth_factor * speed_factor * contact * (0.4 + 0.6 * powder_surface);
        self.t_muffle = if airborne {
            0.0
        } else {
            cfg.muffle_strength * smoothstep(0.07, 0.28, avg_sink) * powder_surface
        };

        let cutoff = (cfg.rush_base_hz + avg_speed * cfg.rush_speed_hz + avg_sink * 180.0)
            .clamp(110.0, 620.0);
        self.lp_l.set_params(cutoff, 0.68, self.sample_rate);
        self.lp_r.set_params(cutoff * 1.07, 0.68, self.sample_rate);
        self.billow_rate = (cfg.billow_rate_hz * (0.7 + 0.04 * avg_speed)).clamp(0.35, 2.2);

        // Detect positive load peaks in deep powder to trigger soft compression whumps.
        let dt_block = CONTROL_BLOCK as f32 / self.sample_rate;
        self.billow_phase_a = (self.billow_phase_a + self.billow_rate * dt_block).fract();
        self.billow_phase_b = (self.billow_phase_b + self.billow_rate * 0.63 * dt_block).fract();
        self.billow_l = 0.72 + 0.28 * (self.billow_phase_a * TAU).sin();
        self.billow_r = 0.72 + 0.28 * (self.billow_phase_b * TAU).sin();

        self.whump_cooldown = (self.whump_cooldown - dt_block).max(0.0);
        let load_rise = total_load - self.prev_load;
        self.prev_load = total_load;
        if !airborne
            && depth_factor > 0.35
            && self.whump_cooldown <= 0.0
            && total_load > cfg.whump_load_threshold
            && load_rise > 45.0
        {
            let strength = ((load_rise / 400.0) * depth_factor).clamp(0.25, 1.0);
            self.whump_env = 1.0;
            self.whump_phase = 0.0;
            self.whump_freq = cfg.whump_freq_hz * (0.85 + 0.25 * strength);
            self.whump_amp = cfg.whump_gain * strength;
            self.whump_cooldown = 0.28;
        }

        self.muffle_smooth.value()
    }

    #[inline]
    pub fn render_sample(&mut self) -> (f32, f32) {
        let g = self.rush_gain.step(self.t_rush);
        let _ = self.muffle_smooth.step(self.t_muffle);

        if g == 0.0 && self.whump_env == 0.0 {
            return (0.0, 0.0);
        }

        let mut l = 0.0;
        let mut r = 0.0;

        if g > 0.0 {
            let pl = self.pink_l.process(self.rng_l.white());
            let pr = self.pink_r.process(self.rng_r.white());
            l += self.lp_l.process_lp(pl) * self.billow_l * g * 1.45;
            r += self.lp_r.process_lp(pr) * self.billow_r * g * 1.45;
        }

        if self.whump_env > 0.0 {
            self.whump_phase +=
                (self.whump_freq * (0.65 + 0.35 * self.whump_env)) / self.sample_rate;
            let body = (self.whump_phase * TAU).sin();
            let puff = self.whump_lp.process(self.rng_l.white()) * 0.55;
            let env_shaped = self.whump_env * (1.0 - self.whump_env).min(0.15) * 6.66;
            let s = (body * 0.75 + puff) * env_shaped * self.whump_amp;
            l += s;
            r += s;
            self.whump_env *= self.whump_decay;
            if self.whump_env < 1.0e-4 {
                self.whump_env = 0.0;
            }
        }

        (l, r)
    }
}

// ============================================================================
// 4. CrustWetVoice (crust grain crunching + wet slushy hiss)
// ============================================================================

const CRUST_GRAINS: usize = 12;

#[derive(Clone, Copy, Debug, Default)]
struct CrustGrain {
    env: f32,
    decay: f32,
    freq: f32,
    phase: f32,
    amp: f32,
    pan: f32,
    /// True for quieter, darker tail-pass echoes (~1 ski length behind the shovel).
    is_tail: bool,
}

/// Granular brittle crunching on crust snow (driven by travel distance) plus
/// darker tail-pass echoes and slushy hiss on wet snow.
pub struct CrustWetVoice {
    sample_rate: f32,
    rng: NoiseRng,
    pink: PinkFilter,
    grains: [CrustGrain; CRUST_GRAINS],
    crust_bp: Svf,
    crust_tail_bp: Svf,
    next_grain: usize,
    crust_dist_m: [f32; 2],
    next_spacing_m: [f32; 2],
    crust_drive: f32,
    crust_gain: Smoother,
    t_crust: f32,
    // Wet slushy hiss.
    wet_bp_l: Svf,
    wet_bp_r: Svf,
    wet_lfo_phase: f32,
    wet_gain: Smoother,
    t_wet: f32,
}

impl CrustWetVoice {
    pub fn new(sample_rate: f32, smooth_s: f32) -> Self {
        Self {
            sample_rate,
            rng: NoiseRng::new(0x5055, 41),
            pink: PinkFilter::default(),
            grains: [CrustGrain::default(); CRUST_GRAINS],
            crust_bp: Svf::new(2350.0, 1.35, sample_rate),
            crust_tail_bp: Svf::new(1120.0, 1.25, sample_rate),
            next_grain: 0,
            crust_dist_m: [0.0; 2],
            next_spacing_m: [0.35, 0.55],
            crust_drive: 0.0,
            crust_gain: Smoother::new(0.0, smooth_s, sample_rate),
            t_crust: 0.0,
            wet_bp_l: Svf::new(1420.0, 1.3, sample_rate),
            wet_bp_r: Svf::new(1580.0, 1.3, sample_rate),
            wet_lfo_phase: 0.0,
            wet_gain: Smoother::new(0.0, smooth_s, sample_rate),
            t_wet: 0.0,
        }
    }

    /// Triggers a sharp shovel cluster of brittle fracture grains on `SimEvent::CrustBreak`,
    /// returning the shovel strength so the caller can schedule a tail echo ~1.0 m later.
    pub fn trigger_crust_break(&mut self, ski: u8, load: f32, cfg: &CrustWetConfig) -> f32 {
        let base_pan = if ski == 0 { -0.45 } else { 0.45 };
        let strength = (0.45 + (load / 1000.0).clamp(0.0, 1.0) * 0.75) * cfg.crust_break_gain;
        for _ in 0..5 {
            let jitter_pan = base_pan + (self.rng.unit() - 0.5) * 0.25;
            self.spawn_grain(strength, jitter_pan, true, false, 1.0);
        }
        strength
    }

    /// Triggers the quieter, darker tail pass over a crust break (~1.0 m of ski travel later).
    pub fn trigger_crust_break_tail(&mut self, ski: u8, amp: f32, darkness: f32) {
        let dark = darkness.clamp(0.25, 0.9);
        self.crust_tail_bp
            .set_params((2350.0 * dark).clamp(450.0, 1800.0), 1.2, self.sample_rate);
        let base_pan = if ski == 0 { -0.45 } else { 0.45 };
        for _ in 0..4 {
            let jitter_pan = base_pan + (self.rng.unit() - 0.5) * 0.22;
            self.spawn_grain(amp, jitter_pan, false, true, dark);
        }
    }

    fn spawn_grain(&mut self, amp: f32, pan: f32, sharp: bool, is_tail: bool, darkness: f32) {
        let idx = self.next_grain;
        self.next_grain = (self.next_grain + 1) % CRUST_GRAINS;
        let dur_s = if is_tail {
            0.022 + 0.036 * self.rng.unit()
        } else if sharp {
            0.012 + 0.022 * self.rng.unit()
        } else {
            0.016 + 0.032 * self.rng.unit()
        };
        let freq = (950.0 + 3400.0 * self.rng.unit()) * darkness.clamp(0.3, 1.0);
        self.grains[idx] = CrustGrain {
            env: 1.0,
            decay: (-1.0 / (dur_s * self.sample_rate)).exp(),
            freq,
            phase: 0.0,
            amp: amp * (0.6 + 0.6 * self.rng.unit()),
            pan: pan.clamp(-0.9, 0.9),
            is_tail,
        };
    }

    /// Updates crust/wet voices and advances distance-locked crust grain accumulation.
    /// Returns `(ski_index, shovel_strength)` if a continuous shovel crust crunch fired,
    /// allowing `Synth` to schedule its quieter/darker tail echo 1.0 m later.
    pub fn update_control(
        &mut self,
        skis: &[SkiSoundState; 2],
        ds_block_m: [f32; 2],
        cfg: &CrustWetConfig,
        airborne: bool,
        smooth_s: f32,
    ) -> Option<(u8, f32)> {
        self.crust_gain
            .set_time_constant(smooth_s, self.sample_rate);
        self.wet_gain.set_time_constant(smooth_s, self.sample_rate);

        let speed = 0.5 * (skis[0].speed + skis[1].speed);
        let load = skis[0].load + skis[1].load;
        let active = if airborne {
            0.0
        } else {
            smoothstep(0.5, 2.5, speed) * smoothstep(40.0, 280.0, load)
        };

        let crust_w = 0.5
            * (if skis[0].surface == SurfaceKind::Crust {
                1.0
            } else {
                0.0
            } + if skis[1].surface == SurfaceKind::Crust {
                1.0
            } else {
                0.0
            });
        let wet_w = 0.5
            * (if skis[0].surface == SurfaceKind::Wet {
                1.0
            } else {
                0.0
            } + if skis[1].surface == SurfaceKind::Wet {
                1.0
            } else {
                0.0
            });

        let speed_norm = (speed / 18.0).clamp(0.0, 1.5);
        self.crust_drive = active * crust_w * (0.4 + 0.6 * speed_norm);
        self.t_crust = cfg.crust_gain * self.crust_drive;

        self.t_wet = cfg.wet_gain * active * wet_w * (0.35 + 0.65 * speed_norm);
        let wet_fc = (cfg.wet_center_hz + speed * 55.0).clamp(700.0, 3800.0);
        self.wet_bp_l.set_params(wet_fc, 1.25, self.sample_rate);
        self.wet_bp_r
            .set_params(wet_fc * 1.12, 1.25, self.sample_rate);

        // Spawn continuous crust fracture grains strictly by ski travel distance.
        let mut fired_shovel = None;
        let base_spacing = cfg.crust_grain_spacing_m.clamp(0.12, 3.0);
        if !airborne {
            for (i, ski) in skis.iter().enumerate() {
                if ski.surface == SurfaceKind::Crust && ski.load > 40.0 && ds_block_m[i] > 0.0 {
                    self.crust_dist_m[i] += ds_block_m[i];
                    if self.crust_dist_m[i] >= self.next_spacing_m[i] {
                        self.crust_dist_m[i] -= self.next_spacing_m[i];
                        if self.crust_dist_m[i] >= self.next_spacing_m[i] {
                            self.crust_dist_m[i] = 0.0;
                        }
                        self.next_spacing_m[i] = base_spacing * (0.5 + 1.0 * self.rng.unit());
                        let load_n = (ski.load / 700.0).clamp(0.35, 1.35);
                        let amp = cfg.crust_gain * load_n * (0.55 + 0.45 * speed_norm.min(1.0));
                        let pan = ski.pan + (self.rng.unit() - 0.5) * 0.25;
                        self.spawn_grain(amp, pan, false, false, 1.0);
                        fired_shovel = Some((i as u8, amp));
                    }
                }
            }
        }
        fired_shovel
    }

    #[inline]
    pub fn render_sample(&mut self) -> (f32, f32) {
        let _ = self.crust_gain.step(self.t_crust);
        let gw = self.wet_gain.step(self.t_wet);

        let mut l = 0.0;
        let mut r = 0.0;
        let w = self.rng.white();
        let crust_noise = self.crust_bp.process_bp(w);
        let tail_noise = self.crust_tail_bp.process_lp(w);

        // Active crust grains (bright brittle snaps at shovel; darker muffled crunch at tail).
        for g in &mut self.grains {
            if g.env > 0.0 {
                g.phase += g.freq / self.sample_rate;
                let snap = if g.is_tail {
                    (g.phase * TAU).sin() * 0.22 + tail_noise * 1.1
                } else {
                    (g.phase * TAU).sin() * 0.35 + crust_noise * 1.15
                };
                let s = snap * g.env * g.amp;
                let (gl, gr) = pan_gains(g.pan);
                l += s * gl;
                r += s * gr;
                g.env *= g.decay;
                if g.env < 1.0e-4 {
                    g.env = 0.0;
                }
            }
        }

        // Wet slushy hiss with irregular watery sputter modulation.
        if gw > 0.0 {
            self.wet_lfo_phase += 19.0 / self.sample_rate;
            if self.wet_lfo_phase >= 1.0 {
                self.wet_lfo_phase -= 1.0;
            }
            let p = self.pink.process(w);
            let sputter =
                0.62 + 0.38 * (self.wet_lfo_phase * TAU).sin().abs() * (0.6 + 0.4 * p.abs());
            let sl = self.wet_bp_l.process_bp(w * 0.65 + p * 0.55) * sputter * gw;
            let sr = self.wet_bp_r.process_bp(self.rng.white() * 0.65 + p * 0.55) * sputter * gw;
            l += sl;
            r += sr;
        }

        (l, r)
    }
}

// ============================================================================
// 5. WindVoice (airspeed rush, gusts, helmet resonance, stereo azimuth)
// ============================================================================

/// Airspeed-driven wind rush with organic gusts, helmet resonance, stereo
/// crosswind balance from head yaw, and high-speed rush above 20 m/s.
pub struct WindVoice {
    sample_rate: f32,
    rng_l: NoiseRng,
    rng_r: NoiseRng,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    main_l: Svf,
    main_r: Svf,
    fast_l: Svf,
    fast_r: Svf,
    helm_low_l: Svf,
    helm_low_r: Svf,
    helm_high_l: Svf,
    helm_high_r: Svf,
    gust_a: f32,
    gust_b: f32,
    gust_rate: f32,
    gust_l: f32,
    gust_r: f32,
    main_fc_sm: f32,
    fast_fc_sm: f32,
    gain_l: Smoother,
    gain_r: Smoother,
    fast_gain: Smoother,
    helm_gain: Smoother,
    t_gain_l: f32,
    t_gain_r: f32,
    t_fast: f32,
    t_helm: f32,
}

impl WindVoice {
    pub fn new(sample_rate: f32, smooth_s: f32) -> Self {
        Self {
            sample_rate,
            rng_l: NoiseRng::new(0x6066, 51),
            rng_r: NoiseRng::new(0x7077, 53),
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            main_l: Svf::new(420.0, 0.78, sample_rate),
            main_r: Svf::new(420.0, 0.78, sample_rate),
            fast_l: Svf::new(1450.0, 0.9, sample_rate),
            fast_r: Svf::new(1450.0, 0.9, sample_rate),
            helm_low_l: Svf::new(265.0, 3.6, sample_rate),
            helm_low_r: Svf::new(272.0, 3.6, sample_rate),
            helm_high_l: Svf::new(890.0, 4.2, sample_rate),
            helm_high_r: Svf::new(915.0, 4.2, sample_rate),
            gust_a: 0.1,
            gust_b: 0.43,
            gust_rate: 0.35,
            gust_l: 0.85,
            gust_r: 0.85,
            main_fc_sm: 420.0,
            fast_fc_sm: 1450.0,
            gain_l: Smoother::new(0.0, smooth_s * 1.8, sample_rate),
            gain_r: Smoother::new(0.0, smooth_s * 1.8, sample_rate),
            fast_gain: Smoother::new(0.0, smooth_s * 1.5, sample_rate),
            helm_gain: Smoother::new(0.0, smooth_s * 1.5, sample_rate),
            t_gain_l: 0.0,
            t_gain_r: 0.0,
            t_fast: 0.0,
            t_helm: 0.0,
        }
    }

    pub fn update_control(
        &mut self,
        airspeed: f32,
        wind_azimuth: f32,
        cfg: &WindConfig,
        muffle: f32,
        smooth_s: f32,
    ) {
        self.gain_l
            .set_time_constant(smooth_s * 1.8, self.sample_rate);
        self.gain_r
            .set_time_constant(smooth_s * 1.8, self.sample_rate);
        self.fast_gain
            .set_time_constant(smooth_s * 1.5, self.sample_rate);
        self.helm_gain
            .set_time_constant(smooth_s * 1.5, self.sample_rate);

        let v = (airspeed - cfg.speed_threshold_ms).max(0.0);
        let base_drive = smoothstep(0.0, 26.0, v);
        let power_curve = (v / 22.0).clamp(0.0, 1.8).powf(1.35);

        // Stereo crosswind balance from head yaw relative to velocity.
        // wind_azimuth > 0 => wind hitting right ear more directly.
        let side = wind_azimuth.sin() * cfg.stereo_width.clamp(0.0, 0.9);
        let ear_l = (1.0 - 0.45 * side).clamp(0.35, 1.45);
        let ear_r = (1.0 + 0.45 * side).clamp(0.35, 1.45);

        let base = cfg.gain * base_drive * (0.25 + 0.75 * power_curve.min(1.4));
        self.t_gain_l = base * ear_l;
        self.t_gain_r = base * ear_r;

        // Strong sense of speed above 20 m/s.
        let fast = smoothstep(
            cfg.fast_rush_threshold_ms - 4.0,
            cfg.fast_rush_threshold_ms + 16.0,
            airspeed,
        );
        self.t_fast = cfg.fast_rush_gain * fast * (1.0 - 0.45 * muffle);

        // Helmet ear-cup buffeting + shell resonance rises smoothly with airspeed.
        self.t_helm = cfg.helmet_res_gain * smoothstep(6.0, 28.0, airspeed);

        // Cutoff frequencies tilt slightly brighter on the windward ear, smoothed per block.
        let dt_block = CONTROL_BLOCK as f32 / self.sample_rate;
        let fc_alpha = 1.0 - (-dt_block / (smooth_s * 1.5).max(0.005)).exp();
        let muffle_s = 1.0 - 0.35 * muffle;
        let target_main_fc = ((220.0 + airspeed * 26.0) * muffle_s).clamp(120.0, 2400.0);
        self.main_fc_sm += (target_main_fc - self.main_fc_sm) * fc_alpha;
        self.main_l.set_params(
            (self.main_fc_sm * (1.0 - 0.22 * side)).clamp(120.0, 2400.0),
            0.75,
            self.sample_rate,
        );
        self.main_r.set_params(
            (self.main_fc_sm * (1.0 + 0.22 * side)).clamp(120.0, 2400.0),
            0.75,
            self.sample_rate,
        );

        let target_fast_fc =
            ((950.0 + (airspeed - 15.0).max(0.0) * 65.0) * muffle_s).clamp(600.0, 4400.0);
        self.fast_fc_sm += (target_fast_fc - self.fast_fc_sm) * fc_alpha;
        self.fast_l.set_params(
            self.fast_fc_sm * (1.0 - 0.15 * side),
            0.85,
            self.sample_rate,
        );
        self.fast_r.set_params(
            self.fast_fc_sm * (1.0 + 0.15 * side),
            0.85,
            self.sample_rate,
        );

        let h_shift = 0.92 + 0.22 * (airspeed / 30.0).clamp(0.0, 1.3);
        self.helm_low_l
            .set_params(cfg.helmet_low_hz * h_shift, 3.6, self.sample_rate);
        self.helm_low_r
            .set_params(cfg.helmet_low_hz * h_shift * 1.03, 3.6, self.sample_rate);
        self.helm_high_l
            .set_params(cfg.helmet_high_hz * h_shift, 4.2, self.sample_rate);
        self.helm_high_r
            .set_params(cfg.helmet_high_hz * h_shift * 1.03, 4.2, self.sample_rate);

        self.gust_rate = (cfg.gust_rate_hz * (0.7 + 0.03 * airspeed)).clamp(0.15, 1.6);
        self.gust_a = (self.gust_a + self.gust_rate * dt_block).fract();
        self.gust_b = (self.gust_b + self.gust_rate * 1.73 * dt_block).fract();
        self.gust_l = 0.78 + 0.14 * (self.gust_a * TAU).sin() + 0.08 * (self.gust_b * TAU).cos();
        self.gust_r =
            0.78 + 0.14 * (self.gust_a * TAU + 0.7).sin() + 0.08 * (self.gust_b * TAU - 0.5).cos();
    }

    #[inline]
    pub fn render_sample(&mut self) -> (f32, f32) {
        let gl = self.gain_l.step(self.t_gain_l);
        let gr = self.gain_r.step(self.t_gain_r);
        let gf = self.fast_gain.step(self.t_fast);
        let gh = self.helm_gain.step(self.t_helm);

        if gl == 0.0 && gr == 0.0 && gf == 0.0 && gh == 0.0 {
            return (0.0, 0.0);
        }

        let wl = self.rng_l.white();
        let wr = self.rng_r.white();
        let pl = self.pink_l.process(wl);
        let pr = self.pink_r.process(wr);

        let mut l = self.main_l.process_lp(pl) * gl * self.gust_l;
        let mut r = self.main_r.process_lp(pr) * gr * self.gust_r;

        if gf > 0.0 {
            l += self.fast_l.process_bp(wl * 0.65 + pl * 0.45) * gf * self.gust_l;
            r += self.fast_r.process_bp(wr * 0.65 + pr * 0.45) * gf * self.gust_r;
        }

        if gh > 0.0 {
            let hl = self.helm_low_l.process_bp(pl) * 0.75 + self.helm_high_l.process_bp(wl) * 0.35;
            let hr = self.helm_low_r.process_bp(pr) * 0.75 + self.helm_high_r.process_bp(wr) * 0.35;
            l += hl * gh;
            r += hr * gh;
        }

        (l, r)
    }
}

// ============================================================================
// 6. AmbienceVoice (mountain wind bed, distant rumble, sparse tree creaks)
// ============================================================================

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
// 7. ImpactBank (fixed-size polyphonic pool of one-shot impacts)
// ============================================================================

const MAX_IMPACTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImpactKind {
    Inactive,
    Landing,
    PolePush,
    EdgeChange,
    BindingRelease,
    TreeHit,
    RockHit,
    Crash,
    BodyImpact,
    RutBump,
}

#[derive(Clone, Copy, Debug)]
struct ImpactSlot {
    kind: ImpactKind,
    age: f32,
    duration: f32,
    amp: f32,
    softness: f32,
    pan: f32,
    phase_a: f32,
    phase_b: f32,
    freq_a: f32,
    freq_b: f32,
    filter_a: Svf,
    filter_b: Svf,
}

impl Default for ImpactSlot {
    fn default() -> Self {
        Self {
            kind: ImpactKind::Inactive,
            age: 0.0,
            duration: 0.1,
            amp: 0.0,
            softness: 0.5,
            pan: 0.0,
            phase_a: 0.0,
            phase_b: 0.0,
            freq_a: 100.0,
            freq_b: 200.0,
            filter_a: Svf::default(),
            filter_b: Svf::default(),
        }
    }
}

/// Fixed-capacity polyphonic bank of procedural impact voices.
pub struct ImpactBank {
    sample_rate: f32,
    rng: NoiseRng,
    slots: [ImpactSlot; MAX_IMPACTS],
    cursor: usize,
}

impl ImpactBank {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            rng: NoiseRng::new(0xA0AA, 71),
            slots: [ImpactSlot::default(); MAX_IMPACTS],
            cursor: 0,
        }
    }

    fn alloc_slot(&mut self) -> &mut ImpactSlot {
        for i in 0..MAX_IMPACTS {
            if self.slots[i].kind == ImpactKind::Inactive {
                return &mut self.slots[i];
            }
        }
        let idx = self.cursor;
        self.cursor = (self.cursor + 1) % MAX_IMPACTS;
        &mut self.slots[idx]
    }

    pub fn trigger(&mut self, event: SoundEvent, cfg: &ImpactsConfig) {
        let sr = self.sample_rate;
        let jitter = 0.94 + 0.12 * self.rng.unit();
        match event {
            SoundEvent::Landing { speed, softness } => {
                let s = (speed / 9.0).clamp(0.18, 1.35);
                let soft = softness.clamp(0.0, 1.0);
                let slot = self.alloc_slot();
                *slot = ImpactSlot {
                    kind: ImpactKind::Landing,
                    age: 0.0,
                    duration: 0.16 + 0.26 * soft,
                    amp: s,
                    softness: soft,
                    pan: 0.0,
                    phase_a: 0.0,
                    phase_b: 0.0,
                    freq_a: (98.0 - 22.0 * soft) * jitter,
                    freq_b: (48.0 - 8.0 * soft) * jitter,
                    // Low whoomph filter & hard slap filter.
                    filter_a: Svf::new(210.0 + 180.0 * (1.0 - soft), 0.9, sr),
                    filter_b: Svf::new(1350.0 + 900.0 * (1.0 - soft), 1.4, sr),
                };
                // Store configured sub-gains implicitly via amp scaling during render.
                slot.amp *= (cfg.landing_thud_gain * 0.5
                    + cfg.landing_whoomph_gain * 0.35 * soft
                    + cfg.landing_slap_gain * 0.45 * (1.0 - soft))
                    .max(0.1);
            }
            SoundEvent::PolePush => {
                let pan = (self.rng.unit() - 0.5) * 0.5;
                let slot = self.alloc_slot();
                *slot = ImpactSlot {
                    kind: ImpactKind::PolePush,
                    age: 0.0,
                    duration: 0.075,
                    amp: cfg.pole_push_gain,
                    softness: 0.4,
                    pan,
                    phase_a: 0.0,
                    phase_b: 0.0,
                    freq_a: 1850.0 * jitter,
                    freq_b: 3100.0 * jitter,
                    filter_a: Svf::new(1450.0 * jitter, 1.6, sr),
                    filter_b: Svf::new(420.0, 1.1, sr),
                };
            }
            SoundEvent::EdgeChange { right, load } => {
                let s = (load / 1000.0).clamp(0.25, 1.1) * cfg.edge_change_gain;
                let slot = self.alloc_slot();
                *slot = ImpactSlot {
                    kind: ImpactKind::EdgeChange,
                    age: 0.0,
                    duration: 0.09,
                    amp: s,
                    softness: 0.5,
                    pan: if right { 0.3 } else { -0.3 },
                    phase_a: 0.0,
                    phase_b: 0.0,
                    freq_a: 0.0,
                    freq_b: 0.0,
                    filter_a: Svf::new(1200.0 * jitter, 1.2, sr),
                    filter_b: Svf::new(320.0, 0.9, sr),
                };
            }
            SoundEvent::BindingRelease { ski } => {
                let slot = self.alloc_slot();
                *slot = ImpactSlot {
                    kind: ImpactKind::BindingRelease,
                    age: 0.0,
                    duration: 0.14,
                    amp: cfg.binding_release_gain,
                    softness: 0.0,
                    pan: if ski == 0 { -0.55 } else { 0.55 },
                    phase_a: 0.0,
                    phase_b: 0.0,
                    freq_a: 1840.0 * jitter,
                    freq_b: 3380.0 * jitter,
                    filter_a: Svf::new(2600.0, 2.2, sr),
                    filter_b: Svf::new(650.0, 1.5, sr),
                };
            }
            SoundEvent::ObstacleHit { speed, rock, pan } => {
                let s = (speed / 12.0).clamp(0.25, 1.4);
                let slot = self.alloc_slot();
                if rock {
                    *slot = ImpactSlot {
                        kind: ImpactKind::RockHit,
                        age: 0.0,
                        duration: 0.24,
                        amp: s * cfg.rock_hit_gain,
                        softness: 0.0,
                        pan,
                        phase_a: 0.0,
                        phase_b: 0.0,
                        freq_a: 960.0 * jitter,
                        freq_b: 2380.0 * jitter,
                        filter_a: Svf::new(1950.0 * jitter, 2.0, sr),
                        filter_b: Svf::new(240.0, 1.2, sr),
                    };
                } else {
                    *slot = ImpactSlot {
                        kind: ImpactKind::TreeHit,
                        age: 0.0,
                        duration: 0.28,
                        amp: s * cfg.tree_hit_gain,
                        softness: 0.2,
                        pan,
                        phase_a: 0.0,
                        phase_b: 0.0,
                        freq_a: 148.0 * jitter,
                        freq_b: 292.0 * jitter,
                        filter_a: Svf::new(1150.0, 1.3, sr),
                        filter_b: Svf::new(190.0, 1.8, sr),
                    };
                }
            }
            SoundEvent::Crash { energy } => {
                let s = (energy / 3500.0).sqrt().clamp(0.35, 1.4) * cfg.crash_gain;
                let slot = self.alloc_slot();
                *slot = ImpactSlot {
                    kind: ImpactKind::Crash,
                    age: 0.0,
                    duration: 0.55,
                    amp: s,
                    softness: 0.65,
                    pan: 0.0,
                    phase_a: 0.0,
                    phase_b: 0.0,
                    freq_a: 86.0 * jitter,
                    freq_b: 42.0 * jitter,
                    filter_a: Svf::new(340.0, 0.8, sr),
                    filter_b: Svf::new(1250.0, 1.0, sr),
                };
            }
            SoundEvent::BodyImpact {
                speed,
                softness,
                pan,
            } => {
                let s = (speed / 8.0).clamp(0.18, 1.25) * cfg.body_impact_gain;
                let soft = softness.clamp(0.0, 1.0);
                let slot = self.alloc_slot();
                *slot = ImpactSlot {
                    kind: ImpactKind::BodyImpact,
                    age: 0.0,
                    duration: 0.16 + 0.14 * soft,
                    amp: s,
                    softness: soft,
                    pan,
                    phase_a: 0.0,
                    phase_b: 0.0,
                    freq_a: (108.0 - 25.0 * soft) * jitter,
                    freq_b: 52.0 * jitter,
                    filter_a: Svf::new(260.0 + 200.0 * (1.0 - soft), 0.9, sr),
                    filter_b: Svf::new(820.0, 1.1, sr),
                };
            }
            SoundEvent::Takeoff | SoundEvent::CrustBreak { .. } | SoundEvent::Ui(_) => {}
        }
    }

    /// Triggers a ski shovel or tail rut/load-bump knock. Passing `darkness < 1.0`
    /// produces the quieter, darker tail-pass echo ~1.0 m after the shovel impact.
    pub fn trigger_rut_bump(&mut self, amp: f32, hardness: f32, pan: f32, darkness: f32) {
        let sr = self.sample_rate;
        let jitter = 0.94 + 0.12 * self.rng.unit();
        let dark = darkness.clamp(0.25, 1.0);
        let hard = hardness.clamp(0.0, 1.0);
        let slot = self.alloc_slot();
        *slot = ImpactSlot {
            kind: ImpactKind::RutBump,
            age: 0.0,
            duration: 0.068 + 0.025 * (1.0 - dark),
            amp: amp.clamp(0.0, 1.4),
            softness: 1.0 - hard,
            pan: pan.clamp(-0.9, 0.9),
            phase_a: 0.0,
            phase_b: 0.0,
            freq_a: (110.0 + 75.0 * hard) * dark * jitter,
            freq_b: (56.0 + 25.0 * hard) * dark * jitter,
            filter_a: Svf::new(
                ((420.0 + 950.0 * hard) * dark).clamp(180.0, 2600.0),
                1.35,
                sr,
            ),
            filter_b: Svf::new(
                ((220.0 + 260.0 * hard) * dark).clamp(110.0, 900.0),
                0.95,
                sr,
            ),
        };
    }

    #[inline]
    pub fn render_sample(&mut self) -> (f32, f32) {
        let mut l = 0.0;
        let mut r = 0.0;
        let dt = 1.0 / self.sample_rate;

        for slot in &mut self.slots {
            if slot.kind == ImpactKind::Inactive {
                continue;
            }
            slot.age += dt;
            if slot.age >= slot.duration {
                slot.kind = ImpactKind::Inactive;
                continue;
            }

            let t = slot.age;
            let u = t / slot.duration;
            // Smooth 1.2 ms attack ramp eliminates click discontinuities.
            let atk = (t / 0.0012).min(1.0);
            let w = self.rng.white();

            let sample = match slot.kind {
                ImpactKind::Inactive => 0.0,
                ImpactKind::Landing => {
                    // Pitch-dropping sub thud.
                    let freq = slot.freq_b + (slot.freq_a - slot.freq_b) * (-t * 28.0).exp();
                    slot.phase_a += freq * dt;
                    let thud = (slot.phase_a * TAU).sin() * (-t * 14.0).exp();
                    // Powder billowing whoomph (soft landings).
                    let whoomph_env = (t / 0.018).min(1.0) * (-t * 7.5).exp();
                    let whoomph =
                        slot.filter_a.process_lp(w) * whoomph_env * (0.25 + 0.95 * slot.softness);
                    // Hardpack crisp slap (firm/ice landings).
                    let slap_env = (-t * 46.0).exp();
                    let slap =
                        slot.filter_b.process_bp(w) * slap_env * (1.0 - slot.softness * 0.85);
                    (thud * 0.72 + whoomph * 0.85 + slap * 0.95) * atk * slot.amp
                }
                ImpactKind::PolePush => {
                    // Snow stab + crisp aluminium tip click.
                    let stab = slot.filter_a.process_bp(w) * (-t * 48.0).exp();
                    slot.phase_a += slot.freq_a * dt;
                    slot.phase_b += slot.freq_b * dt;
                    let ping = ((slot.phase_a * TAU).sin() * 0.6
                        + (slot.phase_b * TAU).sin() * 0.4)
                        * (-t * 95.0).exp();
                    let thump = slot.filter_b.process_lp(w) * (-t * 36.0).exp();
                    (stab * 0.7 + ping * 0.35 + thump * 0.45) * atk * slot.amp
                }
                ImpactKind::EdgeChange => {
                    let env = (u * std::f32::consts::PI).sin() * (1.0 - u);
                    let swish =
                        slot.filter_a.process_bp(w) * 0.7 + slot.filter_b.process_lp(w) * 0.4;
                    swish * env * atk * slot.amp
                }
                ImpactKind::BindingRelease => {
                    // Sharp spring/metal release clack.
                    slot.phase_a += slot.freq_a * dt;
                    slot.phase_b += slot.freq_b * dt;
                    let metal = ((slot.phase_a * TAU).sin() * 0.65
                        + (slot.phase_b * TAU).sin() * 0.45)
                        * (-t * 32.0).exp();
                    let click = slot.filter_a.process_bp(w) * (-t * 110.0).exp();
                    let mech = slot.filter_b.process_lp(w) * (-t * 55.0).exp();
                    (metal * 0.65 + click * 0.95 + mech * 0.5) * atk * slot.amp
                }
                ImpactKind::TreeHit => {
                    // Hollow woody trunk thud + branch snap.
                    slot.phase_a += slot.freq_a * dt;
                    slot.phase_b += slot.freq_b * dt;
                    let wood = ((slot.phase_a * TAU).sin() * 0.75
                        + (slot.phase_b * TAU).sin() * 0.35)
                        * (-t * 16.0).exp();
                    let crack = slot.filter_a.process_bp(w) * (-t * 34.0).exp();
                    let body = slot.filter_b.process_lp(w) * (-t * 14.0).exp();
                    (wood * 0.8 + crack * 0.65 + body * 0.5) * atk * slot.amp
                }
                ImpactKind::RockHit => {
                    // Hard mineral clack + brief rock-scrape burst.
                    slot.phase_a += slot.freq_a * dt;
                    slot.phase_b += slot.freq_b * dt;
                    let clack = ((slot.phase_a * TAU).sin() * 0.5
                        + (slot.phase_b * TAU).sin() * 0.4)
                        * (-t * 48.0).exp();
                    let grind = slot.filter_a.process_bp(w) * (-t * 15.0).exp();
                    let thud = slot.filter_b.process_lp(w) * (-t * 28.0).exp();
                    (clack * 0.65 + grind * 0.85 + thud * 0.5) * atk * slot.amp
                }
                ImpactKind::Crash => {
                    // Heavy crater impact + tumbling snow wash.
                    let freq = slot.freq_b + (slot.freq_a - slot.freq_b) * (-t * 12.0).exp();
                    slot.phase_a += freq * dt;
                    let crater = (slot.phase_a * TAU).sin() * (-t * 8.5).exp();
                    let wash_env = (t / 0.025).min(1.0) * (-t * 4.5).exp();
                    let wash =
                        slot.filter_a.process_lp(w) * 0.7 + slot.filter_b.process_bp(w) * 0.45;
                    (crater * 0.75 + wash * wash_env * 0.85) * atk * slot.amp
                }
                ImpactKind::BodyImpact => {
                    // Dull ragdoll snow tumble thud + brief sliding scrub.
                    let freq = slot.freq_b + (slot.freq_a - slot.freq_b) * (-t * 22.0).exp();
                    slot.phase_a += freq * dt;
                    let thud = (slot.phase_a * TAU).sin() * (-t * 18.0).exp();
                    let scrub = slot.filter_a.process_lp(w) * (-t * 12.0).exp()
                        + slot.filter_b.process_bp(w) * (-t * 24.0).exp() * 0.35;
                    (thud * 0.72 + scrub * 0.65) * atk * slot.amp
                }
                ImpactKind::RutBump => {
                    // Short shovel/tail rut or load-bump knock (darker when tail-filtered).
                    let atk_rut = (t / 0.0022).min(1.0);
                    let freq = slot.freq_b + (slot.freq_a - slot.freq_b) * (-t * 36.0).exp();
                    slot.phase_a += freq * dt;
                    let thump = (slot.phase_a * TAU).sin() * (-t * 38.0).exp();
                    let knock = slot.filter_a.process_bp(w) * (-t * 62.0).exp();
                    let body = slot.filter_b.process_lp(w) * (-t * 30.0).exp();
                    (thump * 0.55 + knock * 0.75 + body * 0.5) * atk_rut * slot.amp
                }
            };

            let s = flush_denormal(sample);
            let (gl, gr) = pan_gains(slot.pan);
            l += s * gl;
            r += s * gr;
        }

        (l, r)
    }
}

// ============================================================================
// 8. UiVoiceBank (snappy early-2000s console menu blips, original)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailEchoKind {
    CrustBreak,
    RutBump,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingTailEcho {
    pub active: bool,
    pub kind: TailEchoKind,
    pub ski: u8,
    pub trigger_dist_m: f64,
    pub age_s: f32,
    pub amp: f32,
    pub hardness: f32,
    pub pan: f32,
}

impl Default for PendingTailEcho {
    fn default() -> Self {
        Self {
            active: false,
            kind: TailEchoKind::RutBump,
            ski: 0,
            trigger_dist_m: 0.0,
            age_s: 0.0,
            amp: 0.0,
            hardness: 0.5,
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
                kind: TailEchoKind::RutBump,
                ski: 0,
                trigger_dist_m: 0.0,
                age_s: 0.0,
                amp: 0.0,
                hardness: 0.5,
                pan: 0.0,
            }; MAX_TAIL_ECHOES],
            cursor: 0,
        }
    }

    pub fn schedule(
        &mut self,
        kind: TailEchoKind,
        ski: u8,
        current_dist_m: f64,
        offset_m: f32,
        amp: f32,
        hardness: f32,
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
            hardness,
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
