//! Pure frame-rate tactile mixer translating simulation snapshots and events
//! into left/right, low/high controller rumble intensities.
//!
//! Designed as a quiet language: smooth straight gliding stays nearly silent so
//! edge bite, grip warnings, crust cracks, powder swell, airborne silence, and
//! landing thumps each read clearly in the player's hands.

use std::f32::consts::TAU;

use firn_sim::grind::{GrindSnap, Matter};
use firn_sim::skier::Landed;
use firn_sim::snapshot::{SimEvent, SkiSnap, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;

use super::config::HapticsConfig;
use super::triggers::{TriggerFeel, TriggerMix};

/// Dual-band motor intensities for one side of the controller, each in `0.0..=1.0`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SideRumble {
    /// Low-frequency heavy rumble (compression, powder swell, landing thumps).
    pub low: f32,
    /// High-frequency crisp texture (ice chatter, corduroy buzz, grip warning, crust snap).
    pub high: f32,
}

impl SideRumble {
    pub const ZERO: Self = Self {
        low: 0.0,
        high: 0.0,
    };

    /// Mean energy of this side in `0.0..=1.0`.
    #[inline]
    pub fn mean(self) -> f32 {
        0.5 * (self.low + self.high)
    }
}

/// Complete stereo dual-band controller rumble frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HapticFrame {
    /// Left ski / left handle (`index 0`).
    pub left: SideRumble,
    /// Right ski / right handle (`index 1`).
    pub right: SideRumble,
    /// How the left and the right trigger push back, where the pad can.
    pub triggers: [TriggerFeel; 2],
}

impl HapticFrame {
    pub const ZERO: Self = Self {
        left: SideRumble::ZERO,
        right: SideRumble::ZERO,
        triggers: [TriggerFeel::Loose; 2],
    };

    /// Mean intensity across all four channels (`0.0..=1.0`).
    #[inline]
    pub fn mean(self) -> f32 {
        0.5 * (self.left.mean() + self.right.mean())
    }

    #[inline]
    pub fn is_silent(self) -> bool {
        self.left.low < 1e-4
            && self.left.high < 1e-4
            && self.right.low < 1e-4
            && self.right.high < 1e-4
            && self.triggers == [TriggerFeel::Loose; 2]
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct PulseEnvelope {
    low: f32,
    high: f32,
    remaining_s: f32,
    duration_s: f32,
}

impl PulseEnvelope {
    fn trigger(&mut self, low: f32, high: f32, duration_ms: f32) {
        let dur = (duration_ms * 1e-3).max(0.015);
        // Take the stronger active pulse so overlapping impacts never cancel out.
        self.low = self.low.max(clamp01(low));
        self.high = self.high.max(clamp01(high));
        self.remaining_s = self.remaining_s.max(dur);
        self.duration_s = self.duration_s.max(dur);
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn sample_and_advance(&mut self, dt: f32) -> SideRumble {
        if self.remaining_s <= 0.0 || self.duration_s <= 0.0 {
            self.low = 0.0;
            self.high = 0.0;
            return SideRumble::ZERO;
        }
        let frac = (self.remaining_s / self.duration_s).clamp(0.0, 1.0);
        // Crisp attack, exponential-ish tail so thumps and cracks feel punchy.
        let env = frac * frac;
        let out = SideRumble {
            low: self.low * env,
            high: self.high * env,
        };
        self.remaining_s = (self.remaining_s - dt).max(0.0);
        if self.remaining_s == 0.0 {
            self.low = 0.0;
            self.high = 0.0;
            self.duration_s = 0.0;
        }
        out
    }
}

/// Frame-rate tactile mixer. Pure deterministic state machine with zero allocation.
#[derive(Clone, Debug)]
pub struct HapticMix {
    corduroy_phase: [f32; 2],
    ice_phase: [f32; 2],
    grip_phase: [f32; 2],
    powder_phase: [f32; 2],
    snow_pulses: [PulseEnvelope; 2],
    impact_pulses: [PulseEnvelope; 2],
    /// Smoothed continuous beds before transient injection.
    bed: [SideRumble; 2],
    /// Rolling average of total output intensity for quiet-language budget control.
    rolling_avg: f32,
    rail_phase: f32,
    falling: bool,
    floating: bool,
    triggers: TriggerMix,
    trigger_gain: f32,
}

impl Default for HapticMix {
    fn default() -> Self {
        Self::new()
    }
}

impl HapticMix {
    pub fn new() -> Self {
        Self {
            corduroy_phase: [0.0, 0.35],
            ice_phase: [0.0, 0.42],
            grip_phase: [0.0, 0.27],
            powder_phase: [0.0, 0.18],
            snow_pulses: [PulseEnvelope::default(); 2],
            impact_pulses: [PulseEnvelope::default(); 2],
            bed: [SideRumble::ZERO; 2],
            rolling_avg: 0.0,
            rail_phase: 0.,
            falling: false,
            floating: false,
            triggers: TriggerMix::default(),
            trigger_gain: 1.,
        }
    }

    /// Resets transient envelopes and phase accumulators (e.g. on restart or pause).
    pub fn reset(&mut self) {
        let gain = self.trigger_gain;
        *self = Self::new();
        self.set_triggers(gain);
    }

    pub(super) fn set_triggers(&mut self, gain: f32) {
        let gain = clamp01(gain);
        if gain != self.trigger_gain {
            self.triggers = TriggerMix::default();
            self.trigger_gain = gain;
        }
    }

    /// A fine buzz on steel, a smoother slide on plastic and a low rasp on wood.
    /// Keep the slow modulation below frame rate. The motors provide the carrier.
    fn rail_bed(&mut self, rail: &GrindSnap, dt: f32) -> [SideRumble; 2] {
        let (low, high, spacing) = match rail.matter {
            Matter::Steel => (0.12, 0.36, 0.75),
            Matter::Plastic => (0.10, 0.13, 1.5),
            Matter::Wood => (0.28, 0.18, 1.1),
        };
        let speed = finite_or_zero(rail.speed as f32).abs();
        self.rail_phase = (self.rail_phase + dt * (speed / spacing).min(12.)).fract();
        let ripple = 0.85 + 0.15 * (TAU * self.rail_phase).sin();
        let motion = clamp01(speed / 9.).sqrt();
        rail.load.map(|load| {
            let gain = motion * clamp01(load as f32 / 650.).sqrt();
            SideRumble {
                low: gain * low,
                high: gain * high * ripple,
            }
        })
    }

    /// The ridge uses the same ski pressure as free skiing but supplies
    /// its own short handle pulses instead of continuous snow vibration.
    pub(crate) fn trigger_response(
        &mut self,
        snap: &Snapshot,
        dt: f32,
        config: &HapticsConfig,
        strength: f32,
    ) -> [TriggerFeel; 2] {
        let dt = finite_or_zero(dt).clamp(0., 0.1);
        let pull = clamp01(strength) * self.trigger_gain;
        self.triggers.step(snap, &config.triggers, pull, dt)
    }

    /// Evaluates one frame of controller haptics from `snap` (including `snap.events`),
    /// frame step `dt` (seconds), `config`, and user strength override (`0.0..=1.0`, or
    /// `config.strength` when `strength_override` is `None`).
    pub fn step(
        &mut self,
        snap: &Snapshot,
        dt: f32,
        config: &HapticsConfig,
        strength_override: Option<f32>,
    ) -> HapticFrame {
        let dt = finite_or_zero(dt).clamp(0.0, 0.1);
        let strength = clamp01(strength_override.unwrap_or(config.strength));
        if strength <= 1e-4 {
            self.reset();
            return HapticFrame::ZERO;
        }

        // Clear even a landing or a binding pulse already in progress.
        // A fall can begin in mid-air, without hitting anything.
        let falling = snap.mode == SkierMode::Crashed;
        if falling != self.falling {
            self.reset();
            self.falling = falling;
        }
        if falling {
            return self.fall(snap, dt, config, strength);
        }

        // 1. Ingest discrete simulation events.
        let mut takeoff_now = false;
        for &ev in &snap.events {
            match ev {
                SimEvent::Takeoff => {
                    takeoff_now = true;
                    self.snow_pulses[0].clear();
                    self.snow_pulses[1].clear();
                    self.bed = [SideRumble::ZERO; 2];
                }
                SimEvent::Restart => {
                    self.reset();
                }
                SimEvent::TrackCatch { ski, strength } => {
                    // A short low kick through the boot. Leave the sharp
                    // high-frequency snap to crust and hard-edge chatter.
                    let hit = clamp01(strength as f32);
                    self.snow_pulses[ski.min(1)].trigger(0.57 * hit, 0.17 * hit, 58.);
                }
                SimEvent::CrustBreak { ski } => {
                    let idx = ski.min(1);
                    self.snow_pulses[idx].trigger(
                        config.impacts.crust_break_low,
                        config.impacts.crust_break_high,
                        config.impacts.crust_break_ms,
                    );
                }
                SimEvent::Landing { speed } => {
                    let s = (finite_or_zero(speed as f32).max(0.0)
                        / config.impacts.landing_speed_ref_ms.max(0.5))
                    .clamp(0.0, 1.4);
                    // Nonlinear perceptual curve: soft landings thud gently, big drops stomp.
                    let mag = (s / (1.0 + 0.35 * s)).clamp(0.0, 1.0);
                    let avg_hard = 0.5
                        * (clamp01(snap.skis[0].hardness as f32)
                            + clamp01(snap.skis[1].hardness as f32));
                    let low = config.impacts.landing_low_gain * mag;
                    let high = config.impacts.landing_high_gain * mag * (0.25 + 0.75 * avg_hard);
                    // Keep the thump in both hands but let the first ski down lead.
                    let loads = if snap.grind.on {
                        snap.grind.load
                    } else {
                        snap.skis.map(|k| k.load)
                    }
                    .map(|v| finite_or_zero(v as f32).clamp(0., 8000.));
                    let bias = (loads[0] - loads[1]) / (loads[0] + loads[1]).max(100.);
                    for (pulse, share) in self.impact_pulses.iter_mut().zip([bias, -bias]) {
                        let weight = 1. + 0.45 * share;
                        pulse.trigger(low * weight, high * weight, config.impacts.landing_ms);
                    }
                }
                SimEvent::ObstacleHit {
                    position,
                    speed,
                    rock,
                } => {
                    let s = (finite_or_zero(speed as f32).max(0.0)
                        / config.impacts.obstacle_speed_ref_ms.max(0.5))
                    .clamp(0.15, 1.5);
                    let mag = (s / (1.0 + 0.3 * s)).clamp(0.0, 1.0);
                    let (wl, wr) = lateral_weights(snap, position);
                    let low =
                        config.impacts.obstacle_low_gain * mag * if rock { 0.85 } else { 1.0 };
                    let high =
                        config.impacts.obstacle_high_gain * mag * if rock { 1.0 } else { 0.65 };
                    self.impact_pulses[0].trigger(low * wl, high * wl, config.impacts.obstacle_ms);
                    self.impact_pulses[1].trigger(low * wr, high * wr, config.impacts.obstacle_ms);
                }
                SimEvent::Crash { .. } => {}
                SimEvent::BodyImpact { position, speed } => {
                    let mag = (finite_or_zero(speed as f32).max(0.0) / 10.0)
                        .sqrt()
                        .clamp(0.2, 1.0);
                    let (wl, wr) = lateral_weights(snap, position);
                    self.impact_pulses[0].trigger(
                        config.impacts.body_impact_low * mag * wl,
                        config.impacts.body_impact_high * mag * wl,
                        config.impacts.body_impact_ms,
                    );
                    self.impact_pulses[1].trigger(
                        config.impacts.body_impact_low * mag * wr,
                        config.impacts.body_impact_high * mag * wr,
                        config.impacts.body_impact_ms,
                    );
                }
                SimEvent::WaterEntry { .. } => {} // In a fall only.
                SimEvent::BindingRelease { ski } => {
                    let idx = ski.min(1);
                    self.impact_pulses[idx].trigger(
                        0.12,
                        config.impacts.binding_release_high,
                        config.impacts.binding_release_ms,
                    );
                }
                SimEvent::PolePush => {
                    for i in 0..2 {
                        self.snow_pulses[i].trigger(
                            config.impacts.pole_push_low,
                            config.impacts.pole_push_high,
                            config.impacts.pole_push_ms,
                        );
                    }
                }
                // A short, bright knock through both boots.
                SimEvent::RailOn { speed, .. } => {
                    let mag = (0.35 + 0.2 * finite_or_zero(speed as f32).max(0.0)).min(1.0);
                    let high = config.impacts.obstacle_high_gain * mag;
                    for pulse in &mut self.impact_pulses {
                        pulse.trigger(0.3 * high, high, config.impacts.binding_release_ms);
                    }
                }
                // Clean is one short click in both hands. Only just held rattles in one.
                SimEvent::Trick { landed, .. } => {
                    let high = config.impacts.obstacle_high_gain;
                    let ms = config.impacts.binding_release_ms;
                    match landed {
                        Landed::Clean => {
                            for pulse in &mut self.impact_pulses {
                                pulse.trigger(0.0, 0.8 * high, ms);
                            }
                        }
                        Landed::Sketchy => {
                            self.impact_pulses[0].trigger(0.6 * high, 0.3 * high, 3.0 * ms);
                        }
                        // The fall has its own.
                        Landed::Bail => {}
                    }
                }
                SimEvent::BranchBrush {
                    intensity, side, ..
                } => {
                    let mag = clamp01(finite_or_zero(intensity as f32));
                    let pan = finite_or_zero(side as f32).clamp(-1.0, 1.0);
                    let wl = (0.55 - 0.45 * pan).clamp(0.1, 1.0);
                    let wr = (0.55 + 0.45 * pan).clamp(0.1, 1.0);
                    let high = 0.42 * mag;
                    let low = 0.18 * mag;
                    self.snow_pulses[0].trigger(low * wl, high * wl, 55.0);
                    self.snow_pulses[1].trigger(low * wr, high * wr, 55.0);
                }
                SimEvent::EdgeChange { .. }
                | SimEvent::RailOff { .. }
                | SimEvent::BindingLatch { .. }
                | SimEvent::BackUp => {}
            }
        }

        // 2. Airborne silence: zero continuous snow vibration so takeoff feels weightless.
        let airborne = snap.mode == SkierMode::Airborne || takeoff_now;
        let speed = finite_or_zero(snap.velocity.length() as f32).clamp(0.0, 120.0);

        let mut target_beds = [SideRumble::ZERO; 2];
        if !airborne && snap.mode == SkierMode::Skiing && snap.grind.on {
            target_beds = self.rail_bed(&snap.grind, dt);
        } else if !airborne {
            for i in 0..2 {
                target_beds[i] = self.compute_ski_bed(i, &snap.skis[i], speed, dt, config);
            }
        }

        // Smooth continuous beds (fast cut when airborne, smooth response on snow).
        let tau = if airborne {
            (config.airborne_cut_ms * 1e-3).max(0.005)
        } else {
            (config.smooth_ms * 1e-3).max(0.005)
        };
        let alpha = if dt > 0.0 {
            1.0 - (-dt / tau).exp()
        } else {
            1.0
        };
        for i in 0..2 {
            if airborne {
                // Hard silence on airborne so takeoff feels immediate and unmistakable.
                self.bed[i] = SideRumble::ZERO;
                self.snow_pulses[i].clear();
            } else {
                self.bed[i].low += (target_beds[i].low - self.bed[i].low) * alpha;
                self.bed[i].high += (target_beds[i].high - self.bed[i].high) * alpha;
            }
        }

        // 3. Quiet-language automatic budget regulator on continuous beds only
        // (major impacts always punch through at full strength).
        let cap = config.average_cap.clamp(0.05, 0.8);
        let bed_budget_gain = if self.rolling_avg > cap * 0.72 {
            let excess = (self.rolling_avg - cap * 0.72) / (cap * 0.55).max(0.05);
            (1.0 / (1.0 + excess * 2.2)).clamp(0.22, 1.0)
        } else {
            1.0
        };

        // 4. Combine regulated continuous bed + snow pulses + body/landing/crash impacts.
        let mut sides = [SideRumble::ZERO; 2];
        for i in 0..2 {
            let snow_p = self.snow_pulses[i].sample_and_advance(dt);
            let impact_p = self.impact_pulses[i].sample_and_advance(dt);
            let low = self.bed[i].low * bed_budget_gain + snow_p.low + impact_p.low;
            let high = self.bed[i].high * bed_budget_gain + snow_p.high + impact_p.high;
            sides[i] = SideRumble {
                low: clamp01(low * strength),
                high: clamp01(high * strength),
            };
        }

        let triggers =
            self.trigger_response(snap, dt, config, if airborne { 0. } else { strength });
        let frame = HapticFrame {
            left: sides[0],
            right: sides[1],
            triggers,
        };

        // Update leaky rolling average.
        let win = config.average_window_s.max(0.5);
        let avg_alpha = if dt > 0.0 {
            1.0 - (-dt / win).exp()
        } else {
            0.05
        };
        self.rolling_avg += (frame.mean() - self.rolling_avg) * avg_alpha;

        frame
    }

    /// Only the contact solver can tell a blow from a tumbling body
    /// changing speed in free flight. Combine simultaneous hits into one.
    fn fall(
        &mut self,
        snap: &Snapshot,
        dt: f32,
        config: &HapticsConfig,
        strength: f32,
    ) -> HapticFrame {
        let mut hit = 0.;
        let mut at = snap.com;
        let mut water = None;
        for &event in &snap.events {
            let (speed, point) = match event {
                SimEvent::BodyImpact { speed, position }
                | SimEvent::ObstacleHit {
                    speed, position, ..
                } => (speed, position),
                SimEvent::Landing { speed } => (speed, snap.com),
                SimEvent::WaterEntry { velocity, .. } => {
                    water = Some(clamp01(finite_or_zero(velocity.length() as f32) / 20.).sqrt());
                    continue;
                }
                _ => continue,
            };
            if speed.is_finite() && speed > hit {
                hit = speed;
                at = point;
            }
        }
        let gains = &config.impacts;
        if let Some(water) = water {
            self.floating = true;
            // Give the splash priority over a simultaneous strike on the bottom.
            for pulse in &mut self.impact_pulses {
                pulse.clear();
                pulse.trigger(
                    gains.body_impact_low * water * strength,
                    0.3 * gains.body_impact_high * water * strength,
                    2.5 * gains.body_impact_ms,
                );
            }
        } else if !self.floating && hit > 0. {
            let (left, right) = lateral_weights(snap, at);
            // A short impulse that still distinguishes hard impacts.
            let gain = strength * (hit / (hit + 6.)) as f32;
            for (pulse, weight) in self.impact_pulses.iter_mut().zip([left, right]) {
                pulse.clear();
                pulse.trigger(
                    gains.body_impact_low * weight * gain,
                    gains.body_impact_high * weight * gain,
                    65.,
                );
            }
        }
        HapticFrame {
            left: self.impact_pulses[0].sample_and_advance(dt),
            right: self.impact_pulses[1].sample_and_advance(dt),
            ..HapticFrame::ZERO
        }
    }

    fn compute_ski_bed(
        &mut self,
        idx: usize,
        ski: &SkiSnap,
        speed: f32,
        dt: f32,
        cfg: &HapticsConfig,
    ) -> SideRumble {
        if !ski.attached {
            return SideRumble::ZERO;
        }
        let load = finite_or_zero(ski.load as f32).clamp(0.0, 8000.0);
        if load < 15.0 {
            return SideRumble::ZERO;
        }
        let side_force = finite_or_zero(ski.side_force as f32)
            .abs()
            .clamp(0.0, 8000.0);
        let slip_speed = finite_or_zero(ski.slip_speed as f32).abs().clamp(0.0, 60.0);
        let sinkage = finite_or_zero(ski.sinkage as f32).clamp(0.0, 2.0);
        let grip = finite_or_zero(ski.grip_used as f32).clamp(0.0, 1.5);
        let hardness = clamp01(ski.hardness as f32);
        let load_norm = (load / cfg.edge_bite.load_reference_n.max(50.0)).clamp(0.0, 1.6);

        let mut low = 0.0f32;
        let mut high = 0.0f32;

        // A. Edge bite: grows monotonically with side load above threshold.
        let eb = &cfg.edge_bite;
        if side_force > eb.side_force_threshold_n {
            let denom = (eb.side_force_full_n - eb.side_force_threshold_n).max(10.0);
            let u = ((side_force - eb.side_force_threshold_n) / denom).clamp(0.0, 1.5);
            // Most of a linked turn lives in the first quarter of the
            // force range. Keep the peak for a loaded carve, with a clear
            // rise as the edge first engages.
            let bite = u.powf(eb.exponent).min(1.0);
            let shaped = (2.5 * bite / (1. + 1.5 * bite)) * (0.35 + 0.65 * load_norm.min(1.0));
            low += eb.low_gain * shaped;
            // Lateral work at the contact distinguishes a skidding edge
            // from one holding the same load. Ice has its own chatter.
            let scrub = (slip_speed / 1.8).min(1.) * hardness * (1. - hardness) * 4.;
            high += eb.high_gain * shaped * (0.25 + 0.45 * hardness + 1.35 * scrub);
        }

        // Stone sends each change in normal load through the boot, even on a flat ski.
        let rock = ski.surface == SurfaceKind::Rock;
        if rock {
            let contact = (load_norm.min(1.) * (speed / 14.).min(1.)).sqrt();
            low += 0.25 * contact;
            high += 0.42 * contact;
        }

        // B. Ice chatter: crisp staccato high-frequency rumble on ice / boilerplate.
        let ic = &cfg.ice_chatter;
        let ice_weight = if ski.surface == SurfaceKind::Ice {
            1.0
        } else if !rock && hardness > ic.hardness_threshold {
            ((hardness - ic.hardness_threshold) / (1.0 - ic.hardness_threshold).max(0.05))
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        if ice_weight > 0.0 && (slip_speed > ic.slip_threshold_ms || side_force > 150.0) {
            let chatter_hz = (speed / ic.spacing_m.max(0.05)).clamp(ic.min_hz, ic.max_hz);
            self.ice_phase[idx] = (self.ice_phase[idx] + chatter_hz * dt).fract();
            // Staccato duty cycle gives unmistakable jagged ice chatter feel.
            let pulse = 0.45 + 0.55 * (self.ice_phase[idx] * TAU).sin().max(0.0);
            let slip_drive = ((slip_speed / 2.2).clamp(0.0, 1.0) * 0.65
                + (side_force / 700.0).clamp(0.0, 1.0) * 0.35)
                * load_norm.min(1.0);
            high += ic.high_gain * ice_weight * slip_drive * pulse;
            low += ic.low_gain * ice_weight * slip_drive * pulse;
        }

        // C. Corduroy buzz: fine rib modulation tied to speed over `CORDUROY_SPACING` (25 mm).
        let co = &cfg.corduroy;
        if ski.surface == SurfaceKind::Groomed && speed > co.min_speed_ms {
            let raw_rib_hz = speed / co.rib_spacing_m.max(0.005);
            // Fold ultrasonic rib rates gently into a tactile harmonic band (18..48 Hz) so
            // faster skiing raises perceived buzz density cleanly at frame rate.
            let tactile_hz = (raw_rib_hz * 0.08).clamp(14.0, 48.0);
            self.corduroy_phase[idx] = (self.corduroy_phase[idx] + tactile_hz * dt).fract();
            let rib_wave = (1.0 - co.pulse_depth)
                + co.pulse_depth * (0.5 + 0.5 * (self.corduroy_phase[idx] * TAU).sin());
            let speed_factor = ((speed - co.min_speed_ms) / 14.0).clamp(0.0, 1.0);
            // The ribs run along the groomer. A flat ski gliding along
            // them should go quiet. Bring back the texture as it slips
            // sideways across them, independently of edge and impact cues.
            let across = ((slip_speed - 0.25) / 1.25).clamp(0., 1.);
            high += co.high_gain * speed_factor * load_norm.min(1.0) * rib_wave * across;
        }

        // D. Grip warning: urgent high-frequency flutter right before edge washout (`grip_used -> 1`).
        let gw = &cfg.grip_warning;
        if grip > gw.onset {
            let u = ((grip - gw.onset) / (1.0 - gw.onset).max(0.05)).clamp(0.0, 1.0);
            let hz = gw.flutter_min_hz + (gw.flutter_max_hz - gw.flutter_min_hz) * u;
            self.grip_phase[idx] = (self.grip_phase[idx] + hz * dt).fract();
            let flutter = 0.55 + 0.45 * (self.grip_phase[idx] * TAU).sin().abs();
            high += gw.high_gain * u * u * flutter;
            low += gw.low_gain * u * flutter;
        }

        // E. Deep soft powder swell: warm low-frequency pillowy surge with deep sinkage.
        let pw = &cfg.powder;
        let powder_soft = if ski.surface == SurfaceKind::Powder {
            1.0
        } else {
            (1.0 - hardness * 1.4).clamp(0.0, 1.0)
        };
        if powder_soft > 0.1 && sinkage > pw.sinkage_threshold_m {
            let denom = (pw.sinkage_full_m - pw.sinkage_threshold_m).max(0.05);
            let depth_u = ((sinkage - pw.sinkage_threshold_m) / denom).clamp(0.0, 1.0);
            let speed_u = (speed / 12.0).clamp(0.15, 1.0);
            self.powder_phase[idx] = (self.powder_phase[idx] + pw.swell_hz * dt).fract();
            let swell = 0.78 + 0.22 * (self.powder_phase[idx] * TAU).sin();
            let amt = powder_soft * depth_u * speed_u * (0.4 + 0.6 * load_norm.min(1.0)) * swell;
            low += pw.low_gain * amt;
            high += pw.high_gain * amt;
        }

        SideRumble {
            low: clamp01(low),
            high: clamp01(high),
        }
    }
}

/// Computes left/right impact weights `(left, right)` from an obstacle/impact world position.
fn lateral_weights(snap: &Snapshot, world_pos: firn_sim::glam::DVec3) -> (f32, f32) {
    let delta = world_pos - snap.com;
    let left_axis = snap.pelvis.left();
    let lat = finite_or_zero(delta.dot(left_axis) as f32);
    // +X is left in Firn body axes.
    let pan = (lat * 0.65).clamp(-0.85, 0.85);
    let left = (0.65 + 0.35 * pan).clamp(0.15, 1.0);
    let right = (0.65 - 0.35 * pan).clamp(0.15, 1.0);
    (left, right)
}

#[inline]
fn finite_or_zero(x: f32) -> f32 {
    if x.is_finite() { x } else { 0.0 }
}

#[inline]
fn clamp01(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
