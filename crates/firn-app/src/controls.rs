//! Gamepad and keyboard input polling, hot-plug handling, last-used device
//! tracking, and discrete menu navigation actions (SPEC 8.3, 14).

use firn_sim::input::{Buttons, InputFrame};
use glam::DVec2;
use std::collections::HashSet;
use winit::keyboard::KeyCode::{self, *};

/// Which input family the player touched most recently; drives button prompt glyphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputDevice {
    #[default]
    KeyboardMouse,
    Gamepad,
}

/// Edge-triggered UI and camera actions produced each frame from keyboard or gamepad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuActions {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub confirm: bool,
    pub back: bool,
    pub pause: bool,
    pub tab_prev: bool,
    pub tab_next: bool,
    pub camera_cycle: bool,
    pub look_back: bool,
    pub action_x: bool,
    pub action_y: bool,
    pub slow_mo: bool,
    pub free_orbit: bool,
    pub tuning_toggle: bool,
    pub ab_swap: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct NavRepeat {
    held: [bool; 4],
    timers: [f64; 4],
}

impl NavRepeat {
    fn update(&mut self, raw: [bool; 4], dt: f64) -> [bool; 4] {
        let mut out = [false; 4];
        for i in 0..4 {
            if raw[i] {
                if !self.held[i] {
                    out[i] = true;
                    self.timers[i] = 0.32;
                } else {
                    self.timers[i] -= dt;
                    if self.timers[i] <= 0.0 {
                        out[i] = true;
                        self.timers[i] = 0.11;
                    }
                }
            } else {
                self.timers[i] = 0.0;
            }
            self.held[i] = raw[i];
        }
        out
    }
}

/// Snapshot of gamepad channels after polling `gilrs` or Web Gamepad API.
#[derive(Clone, Copy, Debug, Default)]
struct PadSnapshot {
    lx: f64,
    ly: f64,
    rx: f64,
    ry: f64,
    rt: f64,
    lt: f64,
    south: bool,
    east: bool,
    west: bool,
    north: bool,
    lb: bool,
    rb: bool,
    start: bool,
    select: bool,
    dpad_up: bool,
    dpad_down: bool,
    dpad_left: bool,
    dpad_right: bool,
    any_active: bool,
}

pub struct Controls {
    keys: HashSet<KeyCode>,
    pressed: HashSet<KeyCode>,
    prev_keys: HashSet<KeyCode>,
    prev_pad: PadSnapshot,
    nav: NavRepeat,
    last_device: InputDevice,
    connected_name: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    pad: Option<gilrs::Gilrs>,
    #[cfg(not(target_arch = "wasm32"))]
    active_pad: Option<gilrs::GamepadId>,
}

impl Default for Controls {
    fn default() -> Self {
        Self::new()
    }
}

impl Controls {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let mut pad = gilrs::Gilrs::new().ok();
        #[cfg(not(target_arch = "wasm32"))]
        let (active_pad, connected_name) = pad
            .as_mut()
            .and_then(|g| {
                g.gamepads()
                    .find(|(_, gp)| gp.is_connected())
                    .map(|(id, gp)| (Some(id), Some(gp.name().to_string())))
            })
            .unwrap_or((None, None));
        #[cfg(target_arch = "wasm32")]
        let connected_name = None;

        Self {
            keys: HashSet::new(),
            prev_keys: HashSet::new(),
            pressed: HashSet::new(),
            prev_pad: PadSnapshot::default(),
            nav: NavRepeat::default(),
            last_device: InputDevice::KeyboardMouse,
            connected_name,
            #[cfg(not(target_arch = "wasm32"))]
            pad,
            #[cfg(not(target_arch = "wasm32"))]
            active_pad,
        }
    }

    pub fn last_device(&self) -> InputDevice {
        self.last_device
    }

    pub fn note_keyboard_or_mouse(&mut self) {
        self.last_device = InputDevice::KeyboardMouse;
    }

    #[cfg(test)]
    pub fn gamepad_connected(&self) -> bool {
        self.connected_name.is_some()
    }

    pub fn key_event(&mut self, key: KeyCode, down: bool) {
        if down {
            if self.keys.insert(key) {
                self.pressed.insert(key);
            }
        } else {
            self.keys.remove(&key);
            self.prev_keys.remove(&key);
        }
    }

    fn held_or_tapped(&self, key: KeyCode) -> bool {
        self.keys.contains(&key) || self.pressed.contains(&key)
    }

    /// Clears held keyboard state on window focus loss so no keys stick.
    pub fn clear_on_focus_loss(&mut self) {
        self.keys.clear();
        self.pressed.clear();
        self.prev_pad = PadSnapshot::default();
        self.prev_keys.clear();
        self.nav = NavRepeat::default();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_pad(&mut self) -> PadSnapshot {
        use gilrs::{Axis::*, Button::*, EventType};
        let Some(pad) = self.pad.as_mut() else {
            self.connected_name = None;
            self.active_pad = None;
            return PadSnapshot::default();
        };

        // Drain hot-plug and input events cleanly.
        while let Some(ev) = pad.next_event() {
            match ev.event {
                EventType::Connected => {
                    self.active_pad = Some(ev.id);
                    self.connected_name = Some(pad.gamepad(ev.id).name().to_string());
                }
                EventType::Disconnected => {
                    if self.active_pad == Some(ev.id) {
                        self.active_pad = None;
                        self.connected_name = None;
                    }
                }
                EventType::ButtonPressed(_, _) | EventType::AxisChanged(_, _, _) => {
                    self.active_pad = Some(ev.id);
                    self.connected_name = Some(pad.gamepad(ev.id).name().to_string());
                }
                _ => {}
            }
        }

        // Fall back to any connected gamepad if active one vanished.
        let gp = self
            .active_pad
            .map(|id| pad.gamepad(id))
            .filter(|g| g.is_connected())
            .or_else(|| {
                pad.gamepads()
                    .find(|(_, g)| g.is_connected())
                    .map(|(id, g)| {
                        self.active_pad = Some(id);
                        self.connected_name = Some(g.name().to_string());
                        g
                    })
            });

        let Some(p) = gp else {
            self.active_pad = None;
            self.connected_name = None;
            return PadSnapshot::default();
        };

        let a = |axis| f64::from(p.value(axis));
        let bv = |btn| p.button_data(btn).map_or(0., |d| f64::from(d.value()));
        let bp = |btn| p.is_pressed(btn) || bv(btn) > 0.5;

        let snap = PadSnapshot {
            lx: a(LeftStickX),
            ly: a(LeftStickY),
            rx: a(RightStickX),
            ry: a(RightStickY),
            rt: bv(RightTrigger2),
            lt: bv(LeftTrigger2),
            south: bp(South),
            east: bp(East),
            west: bp(West),
            north: bp(North),
            lb: bp(LeftTrigger),
            rb: bp(RightTrigger),
            start: bp(Start),
            select: bp(Select),
            dpad_up: bp(DPadUp),
            dpad_down: bp(DPadDown),
            dpad_left: bp(DPadLeft),
            dpad_right: bp(DPadRight),
            any_active: false,
        };
        let active = snap.lx.abs() > 0.25
            || snap.ly.abs() > 0.25
            || snap.rx.abs() > 0.25
            || snap.ry.abs() > 0.25
            || snap.rt > 0.2
            || snap.lt > 0.2
            || snap.south
            || snap.east
            || snap.west
            || snap.north
            || snap.lb
            || snap.rb
            || snap.start
            || snap.select
            || snap.dpad_up
            || snap.dpad_down
            || snap.dpad_left
            || snap.dpad_right;
        if active {
            self.last_device = InputDevice::Gamepad;
        }
        PadSnapshot {
            any_active: active,
            ..snap
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn poll_pad(&mut self) -> PadSnapshot {
        use wasm_bindgen::JsCast;
        let Some(win) = web_sys::window() else {
            return PadSnapshot::default();
        };
        if let Ok(pads) = win.navigator().get_gamepads() {
            for entry in pads.iter() {
                if let Ok(p) = entry.dyn_into::<web_sys::Gamepad>() {
                    if !p.connected() {
                        continue;
                    }
                    self.connected_name = Some(p.id());
                    let a = |i| p.axes().get(i).as_f64().unwrap_or_default();
                    let bv = |i| {
                        p.buttons()
                            .get(i)
                            .dyn_into::<web_sys::GamepadButton>()
                            .map_or(0., |b| b.value())
                    };
                    let bp = |i| bv(i) > 0.5;
                    let snap = PadSnapshot {
                        lx: a(0),
                        ly: -a(1),
                        rx: a(2),
                        ry: -a(3),
                        rt: bv(7),
                        lt: bv(6),
                        south: bp(0),
                        east: bp(1),
                        west: bp(2),
                        north: bp(3),
                        lb: bp(4),
                        rb: bp(5),
                        select: bp(8),
                        start: bp(9),
                        dpad_up: bp(12),
                        dpad_down: bp(13),
                        dpad_left: bp(14),
                        dpad_right: bp(15),
                        any_active: false,
                    };
                    let active = snap.lx.abs() > 0.25
                        || snap.ly.abs() > 0.25
                        || snap.rx.abs() > 0.25
                        || snap.ry.abs() > 0.25
                        || snap.rt > 0.2
                        || snap.lt > 0.2
                        || snap.south
                        || snap.east
                        || snap.west
                        || snap.north
                        || snap.lb
                        || snap.rb
                        || snap.start
                        || snap.select
                        || snap.dpad_up
                        || snap.dpad_down
                        || snap.dpad_left
                        || snap.dpad_right;
                    if active {
                        self.last_device = InputDevice::Gamepad;
                    }
                    return PadSnapshot {
                        any_active: active,
                        ..snap
                    };
                }
            }
        }
        self.connected_name = None;
        PadSnapshot::default()
    }

    fn axes_from(&self, pad: PadSnapshot, invert_x: bool, invert_y: bool) -> (InputFrame, DVec2) {
        let k = |key| if self.held_or_tapped(key) { 1. } else { 0. };
        let stick = |x: f64| x.signum() * (x.abs() - 0.1).max(0.) / 0.9;
        // Some controllers report a small positive value at rest.
        let trigger = |x: f64| ((x - 0.05) / 0.95).clamp(0.0, 1.0);
        let mut buttons = Buttons::default();
        if pad.south || k(Enter) > 0.5 {
            buttons = buttons.with(Buttons::POLE_PUSH);
        }
        // X or R holds restart; Y or P sets pin (both go through InputFrame).
        if pad.west || k(KeyX) > 0.5 || k(KeyR) > 0.5 {
            buttons = buttons.with(Buttons::RESTART);
        }
        if pad.north || k(KeyY) > 0.5 || k(KeyP) > 0.5 {
            buttons = buttons.with(Buttons::SET_PIN);
        }
        let look_x = stick(pad.rx) + k(ArrowRight) - k(ArrowLeft);
        let look_y = stick(pad.ry) + k(ArrowUp) - k(ArrowDown);
        let look = DVec2::new(
            if invert_x { -look_x } else { look_x },
            if invert_y { -look_y } else { look_y },
        );
        (
            InputFrame::from_axes(
                stick(pad.lx) + k(KeyD) - k(KeyA),
                stick(pad.ly) + k(KeyW) - k(KeyS),
                trigger(pad.rt) + k(Space),
                trigger(pad.lt) + k(ShiftLeft) + k(ShiftRight),
                buttons,
            ),
            look.clamp(-DVec2::ONE, DVec2::ONE),
        )
    }

    /// Samples skiing controls (`InputFrame`) and look vector with default inversion.
    #[cfg(test)]
    pub fn sample(&mut self) -> (InputFrame, DVec2) {
        let pad = self.poll_pad();
        self.axes_from(pad, false, false)
    }

    /// Polls both live skiing controls and edge-triggered UI/menu actions once per frame.
    pub fn poll_frame(
        &mut self,
        dt: f64,
        invert_look_x: bool,
        invert_look_y: bool,
    ) -> (InputFrame, DVec2, MenuActions) {
        let pad = self.poll_pad();
        if !self.keys.is_empty() && !pad.any_active {
            self.last_device = InputDevice::KeyboardMouse;
        }
        let (frame, look) = self.axes_from(pad, invert_look_x, invert_look_y);

        let pad_edge = |now: bool, prev: bool| now && !prev;

        let raw_nav = [
            self.held_or_tapped(ArrowUp)
                || self.held_or_tapped(KeyW)
                || pad.dpad_up
                || pad.ly > 0.55,
            self.held_or_tapped(ArrowDown)
                || self.held_or_tapped(KeyS)
                || pad.dpad_down
                || pad.ly < -0.55,
            self.held_or_tapped(ArrowLeft)
                || self.held_or_tapped(KeyA)
                || pad.dpad_left
                || pad.lx < -0.55,
            self.held_or_tapped(ArrowRight)
                || self.held_or_tapped(KeyD)
                || pad.dpad_right
                || pad.lx > 0.55,
        ];
        let [up, down, left, right] = self.nav.update(raw_nav, dt.clamp(0.0, 0.1));

        let key_edge = |code: KeyCode| self.held_or_tapped(code) && !self.prev_keys.contains(&code);
        let actions = MenuActions {
            up,
            down,
            left,
            right,
            confirm: key_edge(Enter) || key_edge(Space) || pad_edge(pad.south, self.prev_pad.south),
            back: key_edge(Escape) || key_edge(Backspace) || pad_edge(pad.east, self.prev_pad.east),
            pause: key_edge(Escape) || pad_edge(pad.start, self.prev_pad.start),
            tab_prev: key_edge(KeyQ) || pad_edge(pad.lb, self.prev_pad.lb),
            tab_next: key_edge(KeyE) || pad_edge(pad.rb, self.prev_pad.rb),
            camera_cycle: key_edge(KeyC) || pad_edge(pad.rb, self.prev_pad.rb),
            look_back: key_edge(KeyL)
                || key_edge(Tab)
                || pad_edge(pad.select, self.prev_pad.select),
            action_x: key_edge(KeyX) || key_edge(KeyR) || pad_edge(pad.west, self.prev_pad.west),
            action_y: key_edge(KeyY) || key_edge(KeyP) || pad_edge(pad.north, self.prev_pad.north),
            slow_mo: key_edge(KeyT) || pad_edge(pad.west, self.prev_pad.west),
            free_orbit: key_edge(KeyF) || pad_edge(pad.north, self.prev_pad.north),
            tuning_toggle: key_edge(F1),
            ab_swap: key_edge(F2),
        };

        self.pressed.clear();
        self.prev_keys.clone_from(&self.keys);
        self.prev_pad = pad;
        (frame, look, actions)
    }

    /// Simulates a hot-plug state change in tests without requiring physical hardware.
    #[cfg(test)]
    pub fn test_simulate_hotplug(&mut self, name: Option<&str>) {
        self.connected_name = name.map(String::from);
        if name.is_some() {
            self.last_device = InputDevice::Gamepad;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn test_controls(keys: HashSet<KeyCode>) -> Controls {
        Controls {
            keys,
            prev_keys: HashSet::new(),
            pressed: HashSet::new(),
            prev_pad: PadSnapshot::default(),
            nav: NavRepeat::default(),
            last_device: InputDevice::KeyboardMouse,
            connected_name: None,
            pad: None,
            active_pad: None,
        }
    }

    #[test]
    fn keyboard_matches_pad_axes_and_actions() {
        let mut controls = test_controls(HashSet::from([
            KeyD, KeyW, Space, Enter, KeyX, KeyY, ArrowLeft,
        ]));
        let (frame, look) = controls.sample();
        assert_eq!(frame.steer(), 1.);
        assert_eq!(frame.stance(), 1.);
        assert_eq!(frame.right(), 1.);
        assert_eq!(frame.left(), 0.);
        assert!(frame.buttons.has(Buttons::RESTART));
        assert!(frame.buttons.has(Buttons::SET_PIN));
        assert!(frame.buttons.has(Buttons::POLE_PUSH));
        assert_eq!(look, -DVec2::X);

        controls.keys = HashSet::from([KeyA, KeyS, ShiftRight, ArrowUp]);
        let (frame, look) = controls.sample();
        assert_eq!(
            frame,
            InputFrame::from_axes(-1., -1., 0., 1., Buttons::default())
        );
        assert_eq!(look, DVec2::Y);
    }

    #[test]
    fn p_and_r_also_drive_pin_and_restart() {
        let mut controls = test_controls(HashSet::from([KeyP, KeyR]));
        let (frame, _) = controls.sample();
        assert!(frame.buttons.has(Buttons::SET_PIN));
        assert!(frame.buttons.has(Buttons::RESTART));
    }

    #[test]
    fn focus_loss_clears_held_keys_and_hotplug_updates_device() {
        let mut controls = test_controls(HashSet::from([KeyW, KeyD, Space]));
        controls.clear_on_focus_loss();
        assert!(controls.keys.is_empty());
        let (frame, _) = controls.sample();
        assert_eq!(frame, InputFrame::default());

        assert!(!controls.gamepad_connected());
        controls.test_simulate_hotplug(Some("DualSense Wireless Controller"));
        assert!(controls.gamepad_connected());
        assert_eq!(controls.last_device(), InputDevice::Gamepad);
        controls.note_keyboard_or_mouse();
        assert_eq!(controls.last_device(), InputDevice::KeyboardMouse);
        controls.test_simulate_hotplug(None);
        assert!(!controls.gamepad_connected());
    }

    #[test]
    fn trigger_rest_noise_is_silent_and_combined_look_is_bounded() {
        let controls = test_controls(HashSet::from([ArrowRight]));
        let (frame, look) = controls.axes_from(
            PadSnapshot {
                rt: 0.04,
                lt: 0.02,
                rx: 1.0,
                ..Default::default()
            },
            false,
            false,
        );
        assert_eq!(frame, InputFrame::default());
        assert_eq!(look, DVec2::X);
    }

    #[test]
    fn keyboard_tap_completed_before_redraw_is_consumed_once() {
        let mut controls = test_controls(HashSet::new());
        controls.key_event(KeyP, true);
        controls.key_event(KeyP, false);
        let sample = controls.poll_frame(0.01, false, false);
        assert!(sample.0.buttons.has(Buttons::SET_PIN) && sample.2.action_y);
        assert_eq!(
            controls.poll_frame(0.01, false, false).0,
            InputFrame::default()
        );
    }
}
