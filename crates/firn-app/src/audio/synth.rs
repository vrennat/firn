//! Pure offline-testable recorded audio mixer.
//!
//! [`Synth::render`] fills an interleaved stereo `f32` buffer with zero heap
//! allocations, zero locks, zero panics, and guaranteed peak `<= 0.98`.

use super::impacts::{Bank, Kind};
use super::snow::{Ski, Wind};
use super::voices::{AirborneGate, CONTROL_BLOCK, Mountain, TailEchoQueue};
use super::water::Water;
use crate::audio::config::AudioConfig;
use crate::audio::dsp::{AttackRelease, MasterBus, Smoother};
use crate::audio::params::{EventQueue, SoundEvent, SoundState};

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
    over_support: bool,
    rising: bool,
    tucked: bool,
    // Voices
    skis: [Ski; 2],
    wind: Wind,
    ambience: Mountain,
    impacts: Bank,
    water: Water,
    ui: Bank,
    // Gates & mix smoothers
    airborne_gate: AirborneGate,
    impact_level: AttackRelease,
    close: Smoother,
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
            over_support: false,
            rising: false,
            tucked: false,
            skis: [Ski::new(sr, &config, 10), Ski::new(sr, &config, 32)],
            wind: Wind::new(sr, &config),
            ambience: Mountain::new(sr, &config),
            impacts: Bank::new(sr),
            water: Water::new(sr),
            ui: Bank::new(sr),
            airborne_gate: AirborneGate::new(
                sr,
                config.airborne_cut_ms,
                config.airborne_recover_ms,
            ),
            pause_gate: Smoother::new(1.0, config.pause_ms * 0.001, sr),
            impact_level: AttackRelease::new(0., 0.004, 0.105, sr),
            close: Smoother::new(0., 0.045, sr),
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

    /// Device startup already fades in from zero. Begin that fade with the
    /// player's actual mix, even if a menu sound arrived during the open.
    pub(super) fn start_device(&mut self, state: SoundState) {
        self.set_state(state);
        let v = self.state.volumes;
        self.pause_gate.reset(if v.paused { 0. } else { 1. });
        self.master_vol.reset(v.master * self.config.master_gain);
        self.ui_vol.reset(v.ui * self.config.ui_gain);
        self.snow_vol.reset(v.snow * self.config.snow_gain);
        self.wind_vol.reset(v.wind * self.config.wind_gain);
        self.ambience_vol
            .reset(v.ambience * self.config.ambience_gain);
    }

    pub fn set_state(&mut self, state: SoundState) {
        if self.state.volumes.paused != state.volumes.paused {
            self.tail_echoes = TailEchoQueue::new();
            // Queued impacts belong to the run before the menu opened.
            if !state.volumes.paused {
                self.impacts = Bank::new(self.sample_rate);
            }
        }
        // A shovel mark on the approach cannot reach a tail on the far side.
        if !self.state.airborne && state.airborne
            || self.state.skis[0].rail.is_none() && state.skis[0].rail.is_some()
        {
            self.tail_echoes = TailEchoQueue::new();
        }
        self.state = state.sanitized();
        self.control_countdown = 0;
    }

    /// Accumulated on-snow travel distance per ski (m).
    #[cfg(test)]
    pub fn ski_distance_m(&self) -> [f64; 2] {
        self.ski_dist_m
    }

    /// Enqueues a one-shot simulation or UI event into the bounded queue.
    /// Returns `false` if the queue is full.
    pub fn push_event(&mut self, event: SoundEvent) -> bool {
        self.events.push(event)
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

    fn fracture(&mut self, ski: usize, load: f32, level: f32) {
        // A skating push can put the whole skier on one foot. That
        // needn't sound like punching through the crust at full speed.
        let c = &self.config;
        let pace = (self.state.skis[ski].speed / c.glide.full_speed).min(1.);
        let strength = c.impacts.minimum + (1. - c.impacts.minimum) * pace;
        let weight = (load / c.impacts.load_n).clamp(0., 1.);
        self.contact(ski, Kind::Crust, level * weight * strength);
    }

    fn drain_events(&mut self) {
        while let Some(ev) = self.events.pop() {
            match ev {
                SoundEvent::Ui(ui) => self.ui.menu(ui, &self.config.ui),
                _ if self.state.volumes.paused => continue,
                SoundEvent::TrackCatch { ski, strength } => {
                    let i = usize::from(ski.min(1));
                    let gain = self.config.tail_echo.rut_gain * 1.65 * strength.clamp(0., 1.);
                    // The lip has reached the boot. Leave one darker
                    // response at the tail and suppress a second load hit.
                    self.contact(i, Kind::Rut, gain);
                    self.last_bump_dist_m[i] = self.ski_dist_m[i];
                }
                SoundEvent::CrustBreak { ski, load } => {
                    self.fracture(usize::from(ski.min(1)), load, self.config.impacts.crust);
                }
                SoundEvent::Rail { matter, speed, off } => {
                    self.impacts.rail(matter, speed, off, &self.config.rail)
                }
                SoundEvent::Splash {
                    along,
                    down,
                    depth,
                    flat,
                    pan,
                } => self.water.splash([along, down], depth, flat, pan),
                SoundEvent::Ashore => self.water.leave(),
                SoundEvent::EdgeChange { right, load } => {
                    // The left ski takes the outside of a right turn.
                    self.skis[usize::from(!right)].change_edge(load, &self.config);
                }
                other => self.impacts.event(other, &self.state, &self.config.impacts),
            }
        }
    }

    fn update_control(&mut self) {
        self.wind.update(&self.state, &self.config);
        // The jacket moves once as the skier braces and once when folding
        // into a tuck. Only a worn mic picks up that smaller movement.
        let listener = self.state.listener;
        let rising = self.state.rising;
        let tucked = !self.state.crashed && listener.tuck > if self.tucked { 0.24 } else { 0.68 };
        let gain = self.config.impacts.body;
        if rising && !self.rising {
            self.impacts.play(
                Kind::Shell,
                gain * (0.60 + 0.46 * listener.worn),
                -0.16,
                Some(5600.),
            );
        } else if tucked && !self.tucked {
            self.impacts
                .play(Kind::Shell, gain * 0.54 * listener.worn, 0.14, Some(4100.));
        }
        self.tucked = tucked;
        self.rising = rising;
        let support = self.state.listener.support && !self.state.airborne;
        if support && !self.over_support {
            let [a, b] = self.state.skis;
            if let Some(matter) = a.rail.or(b.rail) {
                self.impacts.support(
                    matter,
                    a.speed.max(b.speed),
                    (a.load + b.load) * 0.5,
                    &self.config.rail,
                );
            }
        }
        self.over_support = support;
        let tail = &self.config.tail_echo;
        let (threshold, spacing, rut_gain) = (
            tail.load_bump_threshold_n,
            tail.min_spacing_m,
            tail.rut_gain,
        );
        for i in 0..2 {
            let ski = self.state.skis[i];
            self.skis[i].update(&ski, &self.config);
            let on_snow =
                ski.attached && !self.state.airborne && ski.load > 0. && ski.rail.is_none();
            if on_snow && self.skis[i].fracture(&ski, self.ski_dist_m[i], &self.config) {
                self.fracture(i, ski.load, self.config.impacts.crust_flake);
            }
            let prev = self.prev_ski_load[i];
            let delta = ski.load - prev;
            if on_snow
                && ski.speed > 0.
                && prev > 0.
                && delta >= threshold
                && self.ski_dist_m[i] - self.last_bump_dist_m[i] >= f64::from(spacing)
            {
                self.contact(
                    i,
                    Kind::Rut,
                    rut_gain
                        * (0.32 + 0.94 * ski.hardness)
                        * (delta / self.config.impacts.load_n).min(1.),
                );
                self.last_bump_dist_m[i] = self.ski_dist_m[i];
            }
            self.prev_ski_load[i] = if on_snow { ski.load } else { 0. };
        }

        let tail = &self.config.tail_echo;
        let loads = self.state.skis.map(|s| {
            if s.attached && s.rail.is_none() {
                s.load
            } else {
                0.
            }
        });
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
        self.sources(
            out,
            #[cfg(target_os = "macos")]
            None,
        );
        self.finish(out);
    }

    #[cfg(target_os = "macos")]
    pub(super) fn perspective(&self) -> &SoundState {
        &self.state
    }

    // Keep the master after the headphone renderer, with the same limiter
    // and dynamics on device output and ordinary stereo.
    pub(super) fn finish(&mut self, out: &mut [f32]) {
        for [l, r] in out.as_chunks_mut::<2>().0 {
            let (a, b) = self.water.muffle(*l, *r, self.state.volumes.paused);
            (*l, *r) = self.master.process(a, b, &self.config.master);
        }
    }

    pub(super) fn sources(
        &mut self,
        out: &mut [f32],
        #[cfg(target_os = "macos")] mut space: Option<&mut super::spatial::Sources>,
    ) {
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
            if !self.state.volumes.paused
                && !self.state.airborne
                && s.attached
                && s.load > 0.
                && s.rail.is_none()
            {
                f64::from(s.speed * dt)
            } else {
                0.
            }
        });

        for frame in 0..frames {
            let pause_g = self.pause_gate.step(target_pause);
            let m_vol = self.master_vol.step(target_master);
            let u_vol = self.ui_vol.step(target_ui);
            let (ul, ur) = self.ui.next();
            let ui_l = ul * u_vol;
            let ui_r = ur * u_vol;
            // Let the world fade out once, then only clock the menu and limiter.
            if pause_g == 0. {
                out[frame * 2] = ui_l * m_vol;
                out[frame * 2 + 1] = ui_r * m_vol;
                continue;
            }
            if self.control_countdown == 0 {
                if !self.state.volumes.paused {
                    self.update_control();
                }
                self.control_countdown = CONTROL_BLOCK;
            }
            self.control_countdown -= 1;

            self.ski_dist_m[0] += steps[0];
            self.ski_dist_m[1] += steps[1];

            let air_gate = self.airborne_gate.step(self.state.airborne);
            let s_vol = self.snow_vol.step(target_snow);
            let w_vol = self.wind_vol.step(target_wind);
            let a_vol = self.ambience_vol.step(target_amb);

            // Ski contact cuts within about 60 ms in the air.
            let (ll, lr) = self.skis[0].next(&self.config);
            let (rl, rr) = self.skis[1].next(&self.config);
            let (il, ir) = self.impacts.next();
            let (pl, pr) = self.water.next();
            let (il, ir) = (il + pl, ir + pr);
            let slide = self.ambience.slide();
            // Other skiers and loose snow can pass a stopped or airborne skier.
            let [[bank_l, glide_l, edge_l], [bank_r, glide_r, edge_r]] =
                self.ambience.nearby_snow();
            let sl = bank_l + glide_l + edge_l;
            let sr = bank_r + glide_r + edge_r;
            // Let the last strike ring out over a jump. Make space for
            // the transient without pumping the menu or the distant air.
            let close = self.close.step(self.state.listener.worn);
            let loud = ((il.abs() + ir.abs()) * s_vol * 2.).min(1.);
            let focus = self.impact_level.step(loud);
            let contact = air_gate * (1. - 0.24 * focus);
            let snow_scale = s_vol * pause_g * (1. + 0.09 * close);
            let snow_l = ((ll + rl + slide) * contact + il + sl) * snow_scale;
            let snow_r = ((lr + rr + slide) * contact + ir + sr) * snow_scale;

            // Keep the pressure of the wind through the jump.
            let (wl, wr) = self.wind.next();
            let wind_scale = w_vol * pause_g * (1. - 0.38 * focus);
            let wind_l = wl * wind_scale;
            let wind_r = wr * wind_scale;

            // Ambience bus.
            let (al, ar) = self.ambience.next();
            let amb_scale = a_vol * pause_g;
            let amb_l = al * amb_scale;
            let amb_r = ar * amb_scale;

            let sum_l = (snow_l + wind_l + amb_l + ui_l) * m_vol;
            let sum_r = (snow_r + wind_r + amb_r + ui_r) * m_vol;

            out[frame * 2] = sum_l;
            out[frame * 2 + 1] = sum_r;

            #[cfg(target_os = "macos")]
            if let Some(space) = space.as_deref_mut() {
                // Feed the spatial mixer the same voices, once, before
                // adding the dry menu and the independently panned sluff.
                space.put(
                    frame,
                    [
                        ((ll + rl + slide) * contact + il) * snow_scale,
                        ((lr + rr + slide) * contact + ir) * snow_scale,
                        (glide_l + edge_l) * snow_scale,
                        (glide_r + edge_r) * snow_scale,
                        wind_l,
                        wind_r,
                        amb_l,
                        amb_r,
                    ],
                    [ui_l + bank_l * snow_scale, ui_r + bank_r * snow_scale],
                    m_vol,
                );
            }
        }
    }
}
