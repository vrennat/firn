//! Platform-agnostic [`HapticsSink`] trait and lifecycle-managed
//! [`HapticsController`] handling pause, focus loss, sleep/wake recovery, and hot-plug.

use crate::settings::SkiControls;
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

    /// Optional connected controller label.
    #[cfg(not(target_arch = "wasm32"))]
    fn device_name(&self) -> Option<&str>;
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
    reverse_triggers: bool,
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
            reverse_triggers: false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    /// Match the role of the triggers in the selected control layout.
    pub fn set_triggers(&mut self, layout: SkiControls, backwards: bool, gain: f32) {
        // R2 steers right, so the left (outside) ski feeds the right finger.
        // Keep the rumble in the handles anatomically left and right.
        self.reverse_triggers = layout == SkiControls::TriggerTurns && !backwards;
        self.mix
            .set_triggers(layout == SkiControls::TriggerTurns, gain);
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

    /// Polls device hot-plug state, computes the mix for `snap`, and drives the sink.
    pub fn update(&mut self, snap: &Snapshot, dt: f32) -> HapticFrame {
        self.update_with(|mix, config, strength| mix.step(snap, dt, config, Some(strength)))
    }

    /// Alternate mixes share hot-plug, focus, pause and mute handling.
    pub(crate) fn update_with(
        &mut self,
        frame: impl FnOnce(&mut HapticMix, &HapticsConfig, f32) -> HapticFrame,
    ) -> HapticFrame {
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
        let mut frame = frame(&mut self.mix, &self.config, self.strength);
        if self.reverse_triggers {
            frame.triggers.swap(0, 1);
        }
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
    #[cfg(not(target_arch = "wasm32"))]
    fn device_name(&self) -> Option<&str> {
        (**self).device_name()
    }
}
