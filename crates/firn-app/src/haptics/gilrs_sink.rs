//! Cross-platform `gilrs` force-feedback backend for Windows and Linux.
//!
//! Compiled on all non-wasm targets so clippy and tests validate it everywhere;
//! selected automatically by [`super::default_sink`] on non-macOS native platforms.

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{EventType, GamepadId, Gilrs};

use super::mix::HapticFrame;
use super::sink::HapticsSink;

/// Rumble update quantisation step to avoid recreating FF effects on micro-changes.
const QUANT_EPS: f32 = 0.025;
/// Duration of each sustained FF pulse refreshed at frame rate, ms.
const PULSE_MS: u32 = 120;

pub struct GilrsSink {
    gilrs: Option<Gilrs>,
    active_pad: Option<GamepadId>,
    active_name: Option<String>,
    effect: Option<Effect>,
    last_low: f32,
    last_high: f32,
    stopped: bool,
}

impl GilrsSink {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(err) => {
                log::debug!("gilrs haptics init skipped: {err}");
                None
            }
        };
        let mut sink = Self {
            gilrs,
            active_pad: None,
            active_name: None,
            effect: None,
            last_low: 0.0,
            last_high: 0.0,
            stopped: false,
        };
        sink.refresh_gamepad();
        sink
    }

    fn refresh_gamepad(&mut self) {
        let Some(ref gilrs) = self.gilrs else {
            self.active_pad = None;
            self.active_name = None;
            return;
        };

        // Keep existing gamepad if it is still connected and supports FF.
        if let Some(id) = self.active_pad
            && let Some(gp) = gilrs.connected_gamepad(id)
            && gp.is_ff_supported()
        {
            return;
        }

        self.effect = None;
        self.active_pad = None;
        self.active_name = None;

        for (id, gp) in gilrs.gamepads() {
            if gp.is_ff_supported() {
                self.active_pad = Some(id);
                self.active_name = Some(gp.name().to_owned());
                log::info!("gilrs haptics attached to controller '{}'", gp.name());
                break;
            }
        }
    }
}

impl Default for GilrsSink {
    fn default() -> Self {
        Self::new()
    }
}

impl HapticsSink for GilrsSink {
    fn set(&mut self, frame: HapticFrame) {
        if self.stopped {
            return;
        }
        let low = 0.5 * (frame.left.low + frame.right.low);
        let high = 0.5 * (frame.left.high + frame.right.high);

        if low < 0.01 && high < 0.01 {
            if let Some(ref effect) = self.effect {
                let _ = effect.stop();
            }
            self.effect = None;
            self.last_low = 0.0;
            self.last_high = 0.0;
            return;
        }

        if self.effect.is_some()
            && (low - self.last_low).abs() < QUANT_EPS
            && (high - self.last_high).abs() < QUANT_EPS
        {
            return;
        }

        let (Some(pad), Some(gilrs)) = (self.active_pad, self.gilrs.as_mut()) else {
            return;
        };

        let strong_mag = (low.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let weak_mag = (high.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let duration = Ticks::from_ms(PULSE_MS);

        let built = EffectBuilder::new()
            .add_effect(BaseEffect {
                kind: BaseEffectType::Strong {
                    magnitude: strong_mag,
                },
                scheduling: Replay {
                    play_for: duration,
                    with_delay: Ticks::from_ms(0),
                    ..Default::default()
                },
                envelope: Default::default(),
            })
            .add_effect(BaseEffect {
                kind: BaseEffectType::Weak {
                    magnitude: weak_mag,
                },
                scheduling: Replay {
                    play_for: duration,
                    with_delay: Ticks::from_ms(0),
                    ..Default::default()
                },
                envelope: Default::default(),
            })
            .repeat(Repeat::Infinitely)
            .gamepads(&[pad])
            .finish(gilrs);

        if let Ok(new_effect) = built {
            if let Some(old) = self.effect.take() {
                let _ = old.stop();
            }
            if new_effect.play().is_ok() {
                self.effect = Some(new_effect);
                self.last_low = low;
                self.last_high = high;
            }
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
        if let Some(effect) = self.effect.take() {
            let _ = effect.stop();
        }
        self.last_low = 0.0;
        self.last_high = 0.0;
    }

    fn on_resume(&mut self) {
        self.stopped = false;
        self.refresh_gamepad();
    }

    fn poll(&mut self) {
        let mut changed = false;
        if let Some(ref mut gilrs) = self.gilrs {
            while let Some(ev) = gilrs.next_event() {
                if matches!(ev.event, EventType::Connected | EventType::Disconnected) {
                    changed = true;
                }
            }
        }
        if changed || self.active_pad.is_none() {
            self.refresh_gamepad();
        }
    }

    fn is_connected(&self) -> bool {
        self.active_pad.is_some()
    }

    fn backend_name(&self) -> &'static str {
        "gilrs"
    }

    fn device_name(&self) -> Option<&str> {
        self.active_name.as_deref()
    }
}

impl Drop for GilrsSink {
    fn drop(&mut self) {
        self.stop();
    }
}
