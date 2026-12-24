//! Platform-agnostic [`HapticsSink`] trait, [`SilentSink`], and lifecycle-managed
//! [`HapticsController`] handling pause, focus loss, sleep/wake recovery, and hot-plug.

use firn_sim::snapshot::Snapshot;

use super::config::HapticsConfig;
use super::mix::{HapticFrame, HapticMix};

/// Platform haptics output backend (macOS CoreHaptics, gilrs FF, or silent).
pub trait HapticsSink {
    /// Drives left/right low/high intensities for the current frame.
    fn set(&mut self, frame: HapticFrame);

    /// Immediately stops all vibration (called on pause, focus loss, or shutdown).
    fn stop(&mut self);

    /// Recovers haptic engines after app sleep, focus regain, or interruption.
    fn on_resume(&mut self);

    /// Polls controller connection / disconnection and engine health without log spam.
    fn poll(&mut self);

    /// True if a haptics-capable controller is currently attached and ready.
    fn is_connected(&self) -> bool;

    /// Human-readable backend identifier.
    fn backend_name(&self) -> &'static str;

    /// Optional connected controller label.
    fn device_name(&self) -> Option<&str> {
        None
    }
}

/// No-op haptics sink used when rumble is unavailable or disabled.
#[derive(Clone, Debug, Default)]
pub struct SilentSink {
    last_frame: HapticFrame,
}

impl SilentSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_frame(&self) -> HapticFrame {
        self.last_frame
    }
}

impl HapticsSink for SilentSink {
    fn set(&mut self, frame: HapticFrame) {
        self.last_frame = frame;
    }

    fn stop(&mut self) {
        self.last_frame = HapticFrame::ZERO;
    }

    fn on_resume(&mut self) {}

    fn poll(&mut self) {}

    fn is_connected(&self) -> bool {
        false
    }

    fn backend_name(&self) -> &'static str {
        "silent"
    }
}

/// High-level controller pairing [`HapticMix`] with a [`HapticsSink`].
///
/// Manages pause, window focus loss, sleep/wake recovery, strength `0..=1`,
/// and graceful hot-plug handling with zero panics or log spam.
pub struct HapticsController<S: HapticsSink = Box<dyn HapticsSink>> {
    sink: S,
    mix: HapticMix,
    config: HapticsConfig,
    strength: f32,
    paused: bool,
    focused: bool,
    last_frame: HapticFrame,
}

impl<S: HapticsSink> HapticsController<S> {
    pub fn new(sink: S, config: HapticsConfig) -> Self {
        let strength = config.strength.clamp(0.0, 1.0);
        Self {
            sink,
            mix: HapticMix::new(),
            config,
            strength,
            paused: false,
            focused: true,
            last_frame: HapticFrame::ZERO,
        }
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    pub fn config(&self) -> &HapticsConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: HapticsConfig) {
        self.config = config;
    }

    pub fn strength(&self) -> f32 {
        self.strength
    }

    /// Sets user rumble strength in `0.0..=1.0`. Setting `0.0` immediately silences output.
    pub fn set_strength(&mut self, strength: f32) {
        let muted = self.strength <= 1e-4;
        self.strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !muted && self.strength <= 1e-4 {
            self.last_frame = HapticFrame::ZERO;
            self.mix.reset();
            self.sink.stop();
        } else if muted && self.strength > 1e-4 && self.focused && !self.paused {
            self.sink.on_resume();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Stops rumble immediately when the game pauses; recovers engine on resume.
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        if paused {
            self.last_frame = HapticFrame::ZERO;
            self.mix.reset();
            self.sink.stop();
        } else if self.focused && self.strength > 1e-4 {
            self.sink.on_resume();
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Stops rumble on window focus loss and recovers haptic engines when focus returns.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        if !focused {
            self.mix.reset();
            self.last_frame = HapticFrame::ZERO;
            self.sink.stop();
        } else if !self.paused && self.strength > 1e-4 {
            self.sink.on_resume();
        }
    }

    /// Explicitly triggers engine recovery after OS sleep/wake.
    pub fn on_sleep_wake(&mut self) {
        if !self.paused && self.focused {
            self.sink.on_resume();
        }
    }

    pub fn last_frame(&self) -> HapticFrame {
        self.last_frame
    }

    pub fn rolling_average(&self) -> f32 {
        self.mix.rolling_average()
    }

    /// Polls device hot-plug state, computes the mix for `snap`, and drives the sink.
    pub fn update(&mut self, snap: &Snapshot, dt: f32) -> HapticFrame {
        self.sink.poll();
        if !self.sink.is_connected() {
            // Discard transients while absent so they cannot reach the next pad.
            self.mix.reset();
            self.last_frame = HapticFrame::ZERO;
            return HapticFrame::ZERO;
        }
        if self.paused || !self.focused || self.strength <= 1e-4 {
            if !self.last_frame.is_silent() {
                self.sink.stop();
                self.last_frame = HapticFrame::ZERO;
            }
            return HapticFrame::ZERO;
        }
        let frame = self.mix.step(snap, dt, &self.config, Some(self.strength));
        self.sink.set(frame);
        self.last_frame = frame;
        frame
    }
}

impl<S: HapticsSink> Drop for HapticsController<S> {
    fn drop(&mut self) {
        self.sink.stop();
    }
}

impl HapticsSink for Box<dyn HapticsSink> {
    fn set(&mut self, frame: HapticFrame) {
        (**self).set(frame);
    }
    fn stop(&mut self) {
        (**self).stop();
    }
    fn on_resume(&mut self) {
        (**self).on_resume();
    }
    fn poll(&mut self) {
        (**self).poll();
    }
    fn is_connected(&self) -> bool {
        (**self).is_connected()
    }
    fn backend_name(&self) -> &'static str {
        (**self).backend_name()
    }
    fn device_name(&self) -> Option<&str> {
        (**self).device_name()
    }
}
