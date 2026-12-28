//! Cross-platform `gilrs` force-feedback backend for Windows and Linux.
//!
//! Windows.Gaming.Input can expose a DualSense as a raw controller with
//! no regular rumble motors. Pair its input with a dedicated HID writer.

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{Button, EventType, GamepadId, Gilrs};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use super::dualsense;
use super::mix::HapticFrame;
use super::sink::HapticsSink;

/// Rumble update quantisation step to avoid recreating FF effects on micro-changes.
const QUANT_EPS: f32 = 0.025;
/// Duration of each sustained FF pulse refreshed at frame rate, ms.
const PULSE_MS: u32 = 120;
/// Minimum axis magnitude before a stick/trigger movement counts as deliberate use.
const AXIS_USE_MIN: f32 = 0.25;
/// Minimum change from the previous sample so a drifting idle stick cannot steal focus.
const AXIS_DELTA_MIN: f32 = 0.06;

/// Pure active-pad selector for multi-controller force feedback.
///
/// Follows the pad the player most recently touched deliberately. If that pad
/// lacks force feedback, rumbles no pad rather than vibrating another pad.
#[derive(Clone, Debug)]
struct PadTracker<Id: Copy + Eq> {
    in_use: Option<Id>,
    axes: Vec<(Id, u32, f32)>,
}

impl<Id: Copy + Eq> Default for PadTracker<Id> {
    fn default() -> Self {
        Self {
            in_use: None,
            axes: Vec::new(),
        }
    }
}

impl<Id: Copy + Eq> PadTracker<Id> {
    fn on_button_pressed(&mut self, id: Id) {
        self.in_use = Some(id);
    }

    fn on_axis_changed(&mut self, id: Id, channel: u32, value: f32) {
        let moved = if let Some((_, _, prev)) = self
            .axes
            .iter_mut()
            .find(|(p, ch, _)| *p == id && *ch == channel)
        {
            let old = *prev;
            *prev = value;
            value.abs() > AXIS_USE_MIN
                && ((value - old).abs() > AXIS_DELTA_MIN || old.abs() <= AXIS_USE_MIN)
        } else {
            self.axes.push((id, channel, value));
            value.abs() > AXIS_USE_MIN
        };
        if moved {
            self.in_use = Some(id);
        }
    }

    fn on_trigger_changed(&mut self, id: Id, channel: u32, value: f32) {
        let moved = if let Some((_, _, prev)) = self
            .axes
            .iter_mut()
            .find(|(p, ch, _)| *p == id && *ch == channel)
        {
            let old = *prev;
            *prev = value;
            value > AXIS_USE_MIN && ((value - old).abs() > AXIS_DELTA_MIN || old <= AXIS_USE_MIN)
        } else {
            self.axes.push((id, channel, value));
            value > AXIS_USE_MIN
        };
        if moved {
            self.in_use = Some(id);
        }
    }

    fn on_disconnected(&mut self, id: Id) {
        self.axes.retain(|(p, _, _)| *p != id);
        if self.in_use == Some(id) {
            self.in_use = None;
        }
    }

    fn target_pad(&mut self, connected: &[(Id, bool)]) -> Option<Id> {
        if let Some(id) = self.in_use {
            if let Some(&(_, ff)) = connected.iter().find(|(p, _)| *p == id) {
                return ff.then_some(id);
            }
            self.in_use = None;
            self.axes.retain(|(p, _, _)| *p != id);
        }
        connected.iter().find(|(_, ff)| *ff).map(|(id, _)| *id)
    }
}

pub struct GilrsSink {
    gilrs: Option<Gilrs>,
    tracker: PadTracker<GamepadId>,
    active_pad: Option<GamepadId>,
    active_name: Option<String>,
    effect: Option<Effect>,
    #[cfg(target_os = "windows")]
    direct: Option<dualsense::Pad>,
    last_pulse: Option<Instant>,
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
            tracker: PadTracker::default(),
            active_pad: None,
            active_name: None,
            effect: None,
            #[cfg(target_os = "windows")]
            direct: None,
            last_pulse: None,
            last_low: 0.0,
            last_high: 0.0,
            stopped: false,
        };
        sink.refresh_gamepad();
        sink
    }

    fn clear_active(&mut self) {
        if let Some(effect) = self.effect.take() {
            let _ = effect.stop();
        }
        #[cfg(target_os = "windows")]
        {
            self.direct = None;
        }
        self.active_pad = None;
        self.active_name = None;
        self.last_low = 0.0;
        self.last_high = 0.0;
    }

    fn refresh_gamepad(&mut self) {
        let Some(ref gilrs) = self.gilrs else {
            self.clear_active();
            return;
        };

        let connected: Vec<(GamepadId, bool)> = gilrs
            .gamepads()
            .map(|(id, gp)| {
                let supported = gp.is_ff_supported();
                #[cfg(target_os = "windows")]
                let supported =
                    supported || dualsense::product(gp.vendor_id(), gp.product_id()).is_some();
                (id, supported)
            })
            .collect();
        let desired = self.tracker.target_pad(&connected);
        #[cfg(target_os = "windows")]
        let model = desired
            .and_then(|id| gilrs.connected_gamepad(id))
            .and_then(|gp| dualsense::product(gp.vendor_id(), gp.product_id()));

        if desired == self.active_pad {
            return;
        }

        let next = desired.and_then(|id| {
            gilrs
                .connected_gamepad(id)
                .map(|gp| (id, gp.name().to_owned()))
        });

        // Target changed (switched pads, non-FF pad picked up, or disconnected):
        // stop any active effect on the previous pad first.
        self.clear_active();

        if let Some((id, name)) = next {
            log::info!("gilrs haptics attached to controller '{name}'");
            #[cfg(target_os = "windows")]
            {
                self.direct = model.and_then(dualsense::Pad::spawn);
            }
            self.active_pad = Some(id);
            self.active_name = Some(name);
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
        #[cfg(target_os = "windows")]
        if let Some(pad) = &self.direct {
            // Trigger resistance can be present with both motors at rest.
            pad.set(frame);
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
            && self
                .last_pulse
                .is_some_and(|t| t.elapsed() < Duration::from_millis(70))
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
            .repeat(Repeat::For(duration))
            .gamepads(&[pad])
            .finish(gilrs);

        if let Ok(new_effect) = built {
            if let Some(old) = self.effect.take() {
                let _ = old.stop();
            }
            if new_effect.play().is_ok() {
                self.effect = Some(new_effect);
                self.last_pulse = Some(Instant::now());
                self.last_low = low;
                self.last_high = high;
            }
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
        #[cfg(target_os = "windows")]
        if let Some(pad) = &self.direct {
            pad.set(HapticFrame::ZERO);
        }
        if let Some(effect) = self.effect.take() {
            let _ = effect.stop();
        }
        self.last_low = 0.0;
        self.last_high = 0.0;
    }

    fn on_resume(&mut self) {
        self.stopped = false;
        self.poll();
        self.refresh_gamepad();
    }

    fn poll(&mut self) {
        let mut saw_event = false;
        let mut changed = false;
        let mut last_pressed = None;
        if let Some(ref mut gilrs) = self.gilrs {
            while let Some(ev) = gilrs.next_event() {
                saw_event = true;
                match ev.event {
                    EventType::ButtonPressed(_, _) => {
                        last_pressed = Some(ev.id);
                    }
                    EventType::AxisChanged(_, value, code) => {
                        self.tracker
                            .on_axis_changed(ev.id, code.into_u32() & 0x7fff_ffff, value);
                    }
                    EventType::ButtonChanged(
                        Button::LeftTrigger2 | Button::RightTrigger2,
                        value,
                        code,
                    ) => {
                        self.tracker.on_trigger_changed(
                            ev.id,
                            0x8000_0000 | (code.into_u32() & 0x7fff_ffff),
                            value,
                        );
                    }
                    EventType::Disconnected => {
                        changed = true;
                        self.tracker.on_disconnected(ev.id);
                        if last_pressed == Some(ev.id) {
                            last_pressed = None;
                        }
                    }
                    EventType::Connected => changed = true,
                    _ => {}
                }
            }
        }
        if changed {
            // Recheck the HID path even if WGI reuses a gamepad id, or
            // another controller of the same model just appeared.
            self.clear_active();
        }
        if let Some(id) = last_pressed {
            self.tracker.on_button_pressed(id);
        }
        if saw_event || self.active_pad.is_none() {
            self.refresh_gamepad();
        }
    }

    fn is_connected(&self) -> bool {
        self.active_pad.is_some()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_follows_pad_in_use_and_silences_non_ff_pad() {
        let mut tracker = PadTracker::<usize>::default();
        let both_ff = [(1, true), (2, true)];

        // Before any input, falls back to the first FF-capable pad.
        assert_eq!(tracker.target_pad(&both_ff), Some(1));

        // Picking up pad 2 and pressing a button moves rumble to pad 2.
        tracker.on_button_pressed(2);
        assert_eq!(tracker.target_pad(&both_ff), Some(2));

        // Minor stick drift on idle pad 1 does not steal rumble from pad 2.
        tracker.on_axis_changed(1, 0, 0.12);
        tracker.on_axis_changed(1, 0, 0.16);
        assert_eq!(tracker.target_pad(&both_ff), Some(2));

        // Deliberate stick movement on pad 1 moves rumble back to pad 1.
        tracker.on_axis_changed(1, 0, 0.65);
        assert_eq!(tracker.target_pad(&both_ff), Some(1));

        // Trigger pull on pad 2 moves rumble to pad 2.
        tracker.on_trigger_changed(2, 10, 0.55);
        assert_eq!(tracker.target_pad(&both_ff), Some(2));

        // Switching to a third pad without FF stops vibrating pad 1 or 2.
        let with_non_ff = [(1, true), (2, true), (3, false)];
        tracker.on_button_pressed(3);
        assert_eq!(tracker.target_pad(&with_non_ff), None);

        // Disconnecting pad 3 falls back to an available FF-capable pad.
        tracker.on_disconnected(3);
        assert_eq!(tracker.target_pad(&both_ff), Some(1));
    }

    #[test]
    fn tracker_ignores_stuck_off_center_axis_jitter_on_idle_pad() {
        let mut tracker = PadTracker::<usize>::default();
        let both_ff = [(1, true), (2, true)];
        // Pad 1 starts resting slightly off-center, then player picks up pad 2.
        tracker.on_axis_changed(1, 0, 0.30);
        tracker.on_button_pressed(2);
        assert_eq!(tracker.target_pad(&both_ff), Some(2));

        // Small jitter around pad 1's resting offset must not steal focus back.
        tracker.on_axis_changed(1, 0, 0.32);
        tracker.on_axis_changed(1, 0, 0.29);
        assert_eq!(tracker.target_pad(&both_ff), Some(2));
    }
}
