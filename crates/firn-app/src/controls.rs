use firn_sim::input::{Buttons, InputFrame};
use glam::DVec2;
use std::collections::HashSet;
use winit::keyboard::KeyCode::{self, *};

pub struct Controls {
    pub keys: HashSet<KeyCode>,
    #[cfg(not(target_arch = "wasm32"))]
    pad: Option<gilrs::Gilrs>,
}

impl Controls {
    pub fn new() -> Self {
        Self {
            keys: HashSet::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pad: gilrs::Gilrs::new().ok(),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn axes(&mut self) -> [f64; 9] {
        use gilrs::{Axis::*, Button::*};
        let Some(pad) = self.pad.as_mut() else {
            return [0.; 9];
        };
        while pad.next_event().is_some() {}
        let Some((_, p)) = pad.gamepads().next() else {
            return [0.; 9];
        };
        let a = |axis| f64::from(p.value(axis));
        let b = |btn| p.button_data(btn).map_or(0., |d| f64::from(d.value()));
        [
            a(LeftStickX),
            a(LeftStickY),
            a(RightStickX),
            a(RightStickY),
            b(RightTrigger2),
            b(LeftTrigger2),
            b(South),
            b(West),
            b(North),
        ]
    }
    #[cfg(target_arch = "wasm32")]
    fn axes(&mut self) -> [f64; 9] {
        use wasm_bindgen::JsCast;
        if let Ok(pads) = web_sys::window().unwrap().navigator().get_gamepads() {
            for entry in pads.iter() {
                if let Ok(p) = entry.dyn_into::<web_sys::Gamepad>() {
                    let a = |i| p.axes().get(i).as_f64().unwrap_or_default();
                    let b = |i| {
                        p.buttons()
                            .get(i)
                            .dyn_into::<web_sys::GamepadButton>()
                            .map_or(0., |b| b.value())
                    };
                    return [a(0), -a(1), a(2), -a(3), b(7), b(6), b(0), b(2), b(3)];
                }
            }
        }
        [0.; 9]
    }
    pub fn sample(&mut self) -> (InputFrame, DVec2) {
        let [x, y, u, v, r, l, a, b, c] = self.axes();
        let k = |key| if self.keys.contains(&key) { 1. } else { 0. };
        let stick = |x: f64| x.signum() * (x.abs() - 0.1).max(0.) / 0.9;
        let mut buttons = Buttons::default();
        for (value, key, bit) in [
            (a, Enter, Buttons::POLE_PUSH),
            (b, KeyX, Buttons::RESTART),
            (c, KeyY, Buttons::SET_PIN),
        ] {
            if value + k(key) > 0.5 {
                buttons = buttons.with(bit);
            }
        }
        (
            InputFrame::from_axes(
                stick(x) + k(KeyD) - k(KeyA),
                stick(y) + k(KeyW) - k(KeyS),
                r + k(Space),
                l + k(ShiftLeft) + k(ShiftRight),
                buttons,
            ),
            DVec2::new(
                stick(u) + k(ArrowRight) - k(ArrowLeft),
                stick(v) + k(ArrowUp) - k(ArrowDown),
            ),
        )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn keyboard_matches_pad_axes_and_actions() {
        let mut controls = Controls {
            pad: None,
            keys: HashSet::from([KeyD, KeyW, Space, Enter, KeyX, KeyY, ArrowLeft]),
        };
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
}
