//! Pure offline-testable procedural audio synthesiser.
//!
//! [`Synth::render`] fills an interleaved stereo `f32` buffer with zero heap
//! allocations, zero locks, zero panics, and guaranteed peak `<= 0.98`.

use crate::audio::config::AudioConfig;
use crate::audio::dsp::{MasterBus, Smoother};
use crate::audio::params::{EventQueue, SoundEvent, SoundState, UiSound};
use crate::audio::voices::{
    AirborneGate, AmbienceVoice, CONTROL_BLOCK, CrustWetVoice, EdgeVoice, GlideVoice, ImpactBank,
    PowderVoice, UiVoiceBank, WindVoice,
};

/// Default synthesis sample rate, Hz.
pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

/// Pure DSP synthesiser for Firn.
pub struct Synth {
    sample_rate: f32,
    config: AudioConfig,
    state: SoundState,
    events: EventQueue,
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
        while let Some(ev) = self.events.pop() {
            match ev {
                SoundEvent::CrustBreak { ski, load } => {
                    self.crust_wet
                        .trigger_crust_break(ski, load, &self.config.crust_wet);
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
        self.crust_wet.update_control(
            &self.state.skis,
            &self.config.crust_wet,
            self.state.airborne,
            smooth_s,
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

        let target_pause = if self.state.volumes.paused { 0.0 } else { 1.0 };
        let target_master = self.state.volumes.master * self.config.master_gain;
        let target_snow = self.state.volumes.snow * self.config.snow_gain;
        let target_wind = self.state.volumes.wind * self.config.wind_gain;
        let target_amb = self.state.volumes.ambience * self.config.ambience_gain;
        let target_ui = self.state.volumes.ui * self.config.ui_gain;

        for frame in 0..frames {
            if self.control_countdown == 0 {
                self.update_control();
                self.control_countdown = CONTROL_BLOCK;
            }
            self.control_countdown -= 1;

            let air_gate = self.airborne_gate.step(self.state.airborne);
            let pause_g = self.pause_gate.step(target_pause);
            let m_vol = self.master_vol.step(target_master);
            let s_vol = self.snow_vol.step(target_snow);
            let w_vol = self.wind_vol.step(target_wind);
            let a_vol = self.ambience_vol.step(target_amb);
            let u_vol = self.ui_vol.step(target_ui);

            // Snow bus (cut within ~60 ms when airborne).
            let (e0l, e0r) = self.edges[0].render_sample();
            let (e1l, e1r) = self.edges[1].render_sample();
            let (gl, gr) = self.glide.render_sample();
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
