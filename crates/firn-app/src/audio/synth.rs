//! Pure offline-testable procedural audio synthesiser.
//!
//! [`Synth::render`] fills an interleaved stereo `f32` buffer with zero heap
//! allocations, zero locks, zero panics, and guaranteed peak `<= 0.98`.

use crate::audio::config::AudioConfig;
use crate::audio::dsp::{MasterBus, Smoother};
use crate::audio::params::{EventQueue, SoundEvent, SoundState, UiSound};
use crate::audio::voices::{
    AirborneGate, AmbienceVoice, CONTROL_BLOCK, CrustWetVoice, EdgeVoice, GlideVoice, ImpactBank,
    PowderVoice, TailEchoKind, TailEchoQueue, UiVoiceBank, WindVoice,
};

/// Default synthesis sample rate, Hz.
pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

/// Pure DSP synthesiser for Firn.
pub struct Synth {
    sample_rate: f32,
    config: AudioConfig,
    state: SoundState,
    events: EventQueue,
    // Accumulated per-ski travel distance on snow (m) for distance-locked texture & tail echoes.
    ski_dist_m: [f64; 2],
    block_dist_m: [f32; 2],
    prev_ski_load: [f32; 2],
    last_bump_dist_m: [f64; 2],
    tail_echoes: TailEchoQueue,
    // Voices
    edges: [EdgeVoice; 2],
    glide: GlideVoice,
    powder: PowderVoice,
    crust_wet: CrustWetVoice,
    wind: WindVoice,
    ambience: AmbienceVoice,
    impacts: ImpactBank,
    ui: UiVoiceBank,
    // Gates & mix smoothers
    airborne_gate: AirborneGate,
    pause_gate: Smoother,
    master_vol: Smoother,
    snow_vol: Smoother,
    wind_vol: Smoother,
    ambience_vol: Smoother,
    ui_vol: Smoother,
    // Master dynamics
    master: MasterBus,
    control_countdown: usize,
}

impl Synth {
    pub fn new(sample_rate: f32, config: AudioConfig) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 192_000.0)
        } else {
            DEFAULT_SAMPLE_RATE
        };
        let smooth_s = (config.param_smooth_ms * 1e-3).clamp(0.002, 0.25);
        let initial = SoundState::default();

        Self {
            sample_rate: sr,
            ski_dist_m: [0.0; 2],
            block_dist_m: [0.0; 2],
            prev_ski_load: [0.0; 2],
            last_bump_dist_m: [-10.0; 2],
            tail_echoes: TailEchoQueue::new(),
            edges: [
                EdgeVoice::new(sr, 0x0101, smooth_s),
                EdgeVoice::new(sr, 0x0202, smooth_s),
            ],
            glide: GlideVoice::new(sr, smooth_s),
            powder: PowderVoice::new(sr, smooth_s),
            crust_wet: CrustWetVoice::new(sr, smooth_s),
            wind: WindVoice::new(sr, smooth_s),
            ambience: AmbienceVoice::new(sr, smooth_s),
            impacts: ImpactBank::new(sr),
            ui: UiVoiceBank::new(sr),
            airborne_gate: AirborneGate::new(
                sr,
                config.airborne_cut_ms,
                config.airborne_recover_ms,
            ),
            pause_gate: Smoother::new(1.0, 0.012, sr),
            master_vol: Smoother::new(initial.volumes.master, smooth_s, sr),
            snow_vol: Smoother::new(initial.volumes.snow, smooth_s, sr),
            wind_vol: Smoother::new(initial.volumes.wind, smooth_s, sr),
            ambience_vol: Smoother::new(initial.volumes.ambience, smooth_s, sr),
            ui_vol: Smoother::new(initial.volumes.ui, smooth_s, sr),
            master: MasterBus::new(sr, &config.master),
            config,
            state: initial,
            events: EventQueue::new(),
            control_countdown: 0,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Accumulated on-snow travel distance per ski (m).
    pub fn ski_distance_m(&self) -> [f64; 2] {
        self.ski_dist_m
    }

    pub fn config(&self) -> &AudioConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: AudioConfig) {
        self.airborne_gate.configure(
            self.sample_rate,
            config.airborne_cut_ms,
            config.airborne_recover_ms,
        );
        self.master.configure(&config.master);
        self.config = config;
        self.control_countdown = 0;
    }

    pub fn set_state(&mut self, state: SoundState) {
        self.state = state.sanitized();
        self.control_countdown = 0;
    }

    /// Enqueues a one-shot simulation or UI event into the bounded queue.
    /// Returns `false` if the queue is full.
    pub fn push_event(&mut self, event: SoundEvent) -> bool {
        self.events.push(event)
    }

    /// Convenience helper for triggering a UI sound directly.
    pub fn play_ui(&mut self, sound: UiSound) -> bool {
        self.push_event(SoundEvent::Ui(sound))
    }

    fn drain_events(&mut self) {
        let tail_cfg = self.config.tail_echo.clone();
        while let Some(ev) = self.events.pop() {
            match ev {
                SoundEvent::CrustBreak { ski, load } => {
                    let idx = usize::from(ski.min(1));
                    let strength =
                        self.crust_wet
                            .trigger_crust_break(ski, load, &self.config.crust_wet);
                    // Schedule the quieter, darker tail crunch ~1.0 m of ski travel later.
                    self.tail_echoes.schedule(
                        TailEchoKind::CrustBreak,
                        idx as u8,
                        self.ski_dist_m[idx],
                        tail_cfg.offset_m,
                        strength * tail_cfg.gain,
                        self.state.skis[idx].hardness,
                        self.state.skis[idx].pan,
                    );
                }
                SoundEvent::Ui(ui) => {
                    self.ui.trigger(ui, &self.config.ui);
                }
                other => {
                    self.impacts.trigger(other, &self.config.impacts);
                }
            }
        }
    }

    fn update_control(&mut self) {
        let smooth_s = (self.config.param_smooth_ms * 1e-3).clamp(0.002, 0.25);
        self.master_vol
            .set_time_constant(smooth_s, self.sample_rate);
        self.snow_vol.set_time_constant(smooth_s, self.sample_rate);
        self.wind_vol.set_time_constant(smooth_s, self.sample_rate);
        self.ambience_vol
            .set_time_constant(smooth_s, self.sample_rate);
        self.ui_vol.set_time_constant(smooth_s, self.sample_rate);

        let muffle = self.powder.update_control(
            &self.state.skis,
            &self.config.powder,
            self.state.airborne,
            smooth_s,
        );
        for i in 0..2 {
            self.edges[i].update_control(&self.state.skis[i], &self.config.edge, muffle, smooth_s);
        }
        self.glide
            .update_control(&self.state.skis, &self.config.glide, muffle, smooth_s);

        let ds_block = self.block_dist_m;
        self.block_dist_m = [0.0; 2];

        let tail_cfg = self.config.tail_echo.clone();
        if let Some((ski_idx, shovel_amp)) = self.crust_wet.update_control(
            &self.state.skis,
            ds_block,
            &self.config.crust_wet,
            self.state.airborne,
            smooth_s,
        ) {
            let i = usize::from(ski_idx.min(1));
            self.tail_echoes.schedule(
                TailEchoKind::CrustBreak,
                ski_idx,
                self.ski_dist_m[i],
                tail_cfg.offset_m,
                shovel_amp * tail_cfg.gain,
                self.state.skis[i].hardness,
                self.state.skis[i].pan,
            );
        }

        // Detect shovel ruts / load bumps on snow and schedule their tail echo ~1.0 m later.
        let dt_block = CONTROL_BLOCK as f32 / self.sample_rate;
        let bump_thresh = tail_cfg.load_bump_threshold_n.max(25.0);
        for i in 0..2 {
            let ski = &self.state.skis[i];
            let prev = self.prev_ski_load[i];
            if !self.state.airborne
                && ski.speed > 1.5
                && prev > 20.0
                && ski.load - prev >= bump_thresh
                && (self.ski_dist_m[i] - self.last_bump_dist_m[i]) >= 0.35
            {
                let delta = ski.load - prev;
                let strength = ((delta / (bump_thresh * 3.0)).clamp(0.3, 1.15)) * tail_cfg.rut_gain;
                self.impacts
                    .trigger_rut_bump(strength, ski.hardness, ski.pan, 1.0);
                self.tail_echoes.schedule(
                    TailEchoKind::RutBump,
                    i as u8,
                    self.ski_dist_m[i],
                    tail_cfg.offset_m,
                    strength * tail_cfg.gain,
                    ski.hardness,
                    ski.pan,
                );
                self.last_bump_dist_m[i] = self.ski_dist_m[i];
            }
            self.prev_ski_load[i] = if self.state.airborne { 0.0 } else { ski.load };
        }

        // Fire any pending ski-tail echoes whose ski has now travelled ~1.0 m past the shovel hit.
        let ski_loads = [self.state.skis[0].load, self.state.skis[1].load];
        let darkness = tail_cfg.darkness;
        let crust_wet = &mut self.crust_wet;
        let impacts = &mut self.impacts;
        self.tail_echoes.poll(
            self.ski_dist_m,
            ski_loads,
            self.state.airborne,
            dt_block,
            tail_cfg.max_age_s,
            |echo| match echo.kind {
                TailEchoKind::CrustBreak => {
                    crust_wet.trigger_crust_break_tail(echo.ski, echo.amp, darkness);
                }
                TailEchoKind::RutBump => {
                    impacts.trigger_rut_bump(echo.amp, echo.hardness, echo.pan, darkness);
                }
            },
        );

        self.wind.update_control(
            self.state.airspeed,
            self.state.wind_azimuth,
            &self.config.wind,
            muffle,
            smooth_s,
        );
        self.ambience
            .update_control(&self.state.ambience, &self.config.ambience, smooth_s);
    }

    /// Renders interleaved stereo `[L, R, L, R, ...]` samples into `out`.
    ///
    /// If `out.len()` is odd, the trailing sample is written as `0.0`.
    /// Performs no heap allocations, locks, or panics.
    pub fn render(&mut self, out: &mut [f32]) {
        self.drain_events();

        let frames = out.len() / 2;
        if out.len() % 2 == 1
            && let Some(last) = out.last_mut()
        {
            *last = 0.0;
        }

        let dt = 1.0 / self.sample_rate;
        let target_pause = if self.state.volumes.paused { 0.0 } else { 1.0 };
        let target_master = self.state.volumes.master * self.config.master_gain;
        let target_snow = self.state.volumes.snow * self.config.snow_gain;
        let target_wind = self.state.volumes.wind * self.config.wind_gain;
        let target_amb = self.state.volumes.ambience * self.config.ambience_gain;
        let target_ui = self.state.volumes.ui * self.config.ui_gain;

        let (ds0, dslip0) = if !self.state.airborne && self.state.skis[0].load > 5.0 {
            let s = self.state.skis[0].speed * dt;
            let sl = self.state.skis[0]
                .speed
                .hypot(self.state.skis[0].slip_speed * 1.6)
                * dt;
            (s, sl)
        } else {
            (0.0, 0.0)
        };
        let (ds1, dslip1) = if !self.state.airborne && self.state.skis[1].load > 5.0 {
            let s = self.state.skis[1].speed * dt;
            let sl = self.state.skis[1]
                .speed
                .hypot(self.state.skis[1].slip_speed * 1.6)
                * dt;
            (s, sl)
        } else {
            (0.0, 0.0)
        };
        let ds_avg = 0.5 * (ds0 + ds1);

        for frame in 0..frames {
            if self.control_countdown == 0 {
                self.update_control();
                self.control_countdown = CONTROL_BLOCK;
            }
            self.control_countdown -= 1;

            self.ski_dist_m[0] += f64::from(ds0);
            self.ski_dist_m[1] += f64::from(ds1);
            self.block_dist_m[0] += ds0;
            self.block_dist_m[1] += ds1;

            let air_gate = self.airborne_gate.step(self.state.airborne);
            let pause_g = self.pause_gate.step(target_pause);
            let m_vol = self.master_vol.step(target_master);
            let s_vol = self.snow_vol.step(target_snow);
            let w_vol = self.wind_vol.step(target_wind);
            let a_vol = self.ambience_vol.step(target_amb);
            let u_vol = self.ui_vol.step(target_ui);

            // Snow bus (cut within ~60 ms when airborne).
            let (e0l, e0r) = self.edges[0].render_sample(ds0, dslip0);
            let (e1l, e1r) = self.edges[1].render_sample(ds1, dslip1);
            let (gl, gr) = self.glide.render_sample(ds_avg);
            let (pl, pr) = self.powder.render_sample();
            let (cl, cr) = self.crust_wet.render_sample();

            let snow_scale = air_gate * s_vol * pause_g;
            let snow_l = (e0l + e1l + gl + pl + cl) * snow_scale;
            let snow_r = (e0r + e1r + gr + pr + cr) * snow_scale;

            // Impacts bus (scaled by snow volume and pause, not airborne gate so landings/takeoffs/hits play cleanly).
            let (il, ir) = self.impacts.render_sample();
            let imp_scale = s_vol * pause_g;
            let imp_l = il * imp_scale;
            let imp_r = ir * imp_scale;

            // Wind bus (remains active in the air so takeoff feels like weightless silence).
            let (wl, wr) = self.wind.render_sample();
            let wind_scale = w_vol * pause_g;
            let wind_l = wl * wind_scale;
            let wind_r = wr * wind_scale;

            // Ambience bus.
            let (al, ar) = self.ambience.render_sample();
            let amb_scale = a_vol * pause_g;
            let amb_l = al * amb_scale;
            let amb_r = ar * amb_scale;

            // UI bus (remains audible in pause menus unless master/ui is muted).
            let (ul, ur) = self.ui.render_sample();
            let ui_l = ul * u_vol;
            let ui_r = ur * u_vol;

            let sum_l = (snow_l + imp_l + wind_l + amb_l + ui_l) * m_vol;
            let sum_r = (snow_r + imp_r + wind_r + amb_r + ui_r) * m_vol;

            let (out_l, out_r) = self.master.process(sum_l, sum_r, &self.config.master);
            out[frame * 2] = out_l;
            out[frame * 2 + 1] = out_r;
        }
    }
}
