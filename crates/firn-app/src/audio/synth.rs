//! Pure offline-testable recorded audio mixer.
//!
//! [`Synth::render`] fills an interleaved stereo `f32` buffer with zero heap
//! allocations, zero locks, zero panics, and guaranteed peak `<= 0.98`.

use super::impacts::{Bank, Kind};
use super::snow::{Ski, Wind};
use super::voices::{AirborneGate, CONTROL_BLOCK, Mountain, TailEchoQueue};
use crate::audio::config::AudioConfig;
use crate::audio::dsp::{MasterBus, Smoother};
use crate::audio::params::{EventQueue, SoundEvent, SoundState, UiSound};

/// Source PCM sample rate, Hz.
pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

/// Stereo mixer for Firn.
pub struct Synth {
    sample_rate: f32,
    config: AudioConfig,
    state: SoundState,
    events: EventQueue,
    // Accumulated per-ski travel distance on snow (m) for distance-locked texture & tail echoes.
    ski_dist_m: [f64; 2],
    prev_ski_load: [f32; 2],
    last_bump_dist_m: [f64; 2],
    tail_echoes: TailEchoQueue,
    // Voices
    skis: [Ski; 2],
    wind: Wind,
    ambience: Mountain,
    impacts: Bank,
    ui: Bank,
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
            prev_ski_load: [0.0; 2],
            last_bump_dist_m: [-10.0; 2],
            tail_echoes: TailEchoQueue::new(),
            skis: [Ski::new(sr, &config, 10), Ski::new(sr, &config, 32)],
            wind: Wind::new(sr, &config),
            ambience: Mountain::new(sr, &config),
            impacts: Bank::new(sr),
            ui: Bank::new(sr),
            airborne_gate: AirborneGate::new(
                sr,
                config.airborne_cut_ms,
                config.airborne_recover_ms,
            ),
            pause_gate: Smoother::new(1.0, config.pause_ms * 0.001, sr),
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
        self.pause_gate
            .set_time_constant(config.pause_ms * 0.001, self.sample_rate);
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

    fn contact(&mut self, i: usize, kind: Kind, gain: f32) {
        let tail = &self.config.tail_echo;
        let pan = self.state.skis[i].pan;
        if !self.impacts.play(kind, gain, pan, None) {
            return;
        }
        self.tail_echoes.schedule(
            kind,
            i as u8,
            self.ski_dist_m[i],
            tail.offset_m,
            gain * tail.gain,
            pan,
        );
    }

    fn drain_events(&mut self) {
        while let Some(ev) = self.events.pop() {
            match ev {
                SoundEvent::CrustBreak { ski, load } => {
                    let c = &self.config.impacts;
                    self.contact(
                        usize::from(ski.min(1)),
                        Kind::Crust,
                        c.crust * (load / c.load_n).clamp(0., 1.),
                    );
                }
                SoundEvent::Ui(ui) => self.ui.menu(ui, &self.config.ui),
                SoundEvent::Rail { matter, speed, off } => {
                    self.impacts.rail(matter, speed, off, &self.config.rail)
                }
                other => self.impacts.event(other, &self.config.impacts),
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

        self.wind
            .update(self.state.airspeed, self.state.wind_azimuth, &self.config);
        let tail = &self.config.tail_echo;
        let (threshold, spacing, rut_gain) = (
            tail.load_bump_threshold_n,
            tail.min_spacing_m,
            tail.rut_gain,
        );
        for i in 0..2 {
            let ski = self.state.skis[i];
            self.skis[i].update(&ski, &self.config);
            if !self.state.airborne && self.skis[i].fracture(&ski, self.ski_dist_m[i], &self.config)
            {
                let c = &self.config.impacts;
                self.contact(
                    i,
                    Kind::Crust,
                    c.crust_flake * (ski.load / c.load_n).min(1.),
                );
            }
            let prev = self.prev_ski_load[i];
            let delta = ski.load - prev;
            let on_snow =
                ski.attached && !self.state.airborne && ski.load > 0. && ski.rail.is_none();
            if on_snow
                && ski.speed > 0.
                && prev > 0.
                && delta >= threshold
                && self.ski_dist_m[i] - self.last_bump_dist_m[i] >= f64::from(spacing)
            {
                self.contact(
                    i,
                    Kind::Rut,
                    rut_gain * (delta / self.config.impacts.load_n).min(1.),
                );
                self.last_bump_dist_m[i] = self.ski_dist_m[i];
            }
            self.prev_ski_load[i] = if on_snow { ski.load } else { 0. };
        }

        let tail = &self.config.tail_echo;
        let loads = self
            .state
            .skis
            .map(|s| if s.attached { s.load } else { 0. });
        self.tail_echoes.poll(
            self.ski_dist_m,
            loads,
            self.state.airborne,
            CONTROL_BLOCK as f32 / self.sample_rate,
            tail.max_age_s,
            |echo| {
                self.impacts
                    .echo(echo.kind, echo.amp, echo.pan, Some(tail.cutoff_hz))
            },
        );
        self.ambience.update(&self.state, &self.config);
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

        let steps = self.state.skis.map(|s| {
            if !self.state.airborne && s.attached && s.load > 0. {
                f64::from(s.speed * dt)
            } else {
                0.
            }
        });

        for frame in 0..frames {
            if self.control_countdown == 0 {
                self.update_control();
                self.control_countdown = CONTROL_BLOCK;
            }
            self.control_countdown -= 1;

            self.ski_dist_m[0] += steps[0];
            self.ski_dist_m[1] += steps[1];

            let air_gate = self.airborne_gate.step(self.state.airborne);
            let pause_g = self.pause_gate.step(target_pause);
            let m_vol = self.master_vol.step(target_master);
            let s_vol = self.snow_vol.step(target_snow);
            let w_vol = self.wind_vol.step(target_wind);
            let a_vol = self.ambience_vol.step(target_amb);
            let u_vol = self.ui_vol.step(target_ui);

            // Snow bus (cut within ~60 ms when airborne).
            let (ll, lr) = self.skis[0].next(&self.config);
            let (rl, rr) = self.skis[1].next(&self.config);
            let (il, ir) = self.impacts.next();
            let slide = self.ambience.slide();
            let snow_scale = air_gate * s_vol * pause_g;
            let snow_l = (ll + rl + il + slide) * snow_scale;
            let snow_r = (lr + rr + ir + slide) * snow_scale;

            // Wind bus (remains active in the air so takeoff feels like weightless silence).
            let (wl, wr) = self.wind.next();
            let wind_scale = w_vol * pause_g;
            let wind_l = wl * wind_scale;
            let wind_r = wr * wind_scale;

            // Ambience bus.
            let (al, ar) = self.ambience.next();
            let amb_scale = a_vol * pause_g;
            let amb_l = al * amb_scale;
            let amb_r = ar * amb_scale;

            // UI bus (remains audible in pause menus unless master/ui is muted).
            let (ul, ur) = self.ui.next();
            let ui_l = ul * u_vol;
            let ui_r = ur * u_vol;

            let sum_l = (snow_l + wind_l + amb_l + ui_l) * m_vol;
            let sum_r = (snow_r + wind_r + amb_r + ui_r) * m_vol;

            let (out_l, out_r) = self.master.process(sum_l, sum_r, &self.config.master);
            out[frame * 2] = out_l;
            out[frame * 2 + 1] = out_r;
        }
    }
}
