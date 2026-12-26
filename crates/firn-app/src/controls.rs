//! Gamepad and keyboard input polling, hot-plug handling, last-used device
//! tracking, and discrete menu navigation actions (SPEC 8.3, 14).

use firn_sim::input::{Buttons, InputFrame};
use glam::DVec2;
use std::collections::HashSet;
use winit::keyboard::KeyCode::{self, *};

#[cfg(target_os = "macos")]
pub(crate) mod macos;

/// Which input family the player touched most recently; drives button prompt glyphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputDevice {
    #[default]
    KeyboardMouse,
    Gamepad,
}

/// Player preferences applied to raw sticks and look input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputOptions {
    pub invert_look_x: bool,
    pub invert_look_y: bool,
    pub look_sensitivity: f64,
    /// Fraction of stick travel ignored around the centre.
    pub deadzone: f64,
    /// Someone is skiing: the right stick is the body, W goes and S slows down, and a
    /// stick held still may be meant. Otherwise these fly a camera.
    pub riding: bool,
    /// Off the snow: W and S pressed now flip, and the arrows pressed now are the
    /// right stick. The same keys held since the snow go on as they were.
    pub aloft: bool,
    /// In a flight with time for a flip. W and S pressed just before it were meant for
    /// that as well.
    pub soaring: bool,
    /// Horizontal arrows can twist the skis through rail contact.
    pub rail: bool,
}

impl Default for InputOptions {
    fn default() -> Self {
        Self {
            invert_look_x: false,
            invert_look_y: false,
            look_sensitivity: 1.0,
            deadzone: 0.1,
            riding: false,
            aloft: false,
            soaring: false,
            rail: false,
        }
    }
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
    /// The next view in a replay, where the camera button changes the shot.
    pub replay_view: bool,
    pub look_back: bool,
    pub action_x: bool,
    pub action_y: bool,
    pub outfit_prev: bool,
    pub outfit_next: bool,
    /// For text codes: C and V, with or without a command key.
    pub copy: bool,
    pub paste: bool,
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
}

impl PadSnapshot {
    fn buttons(self) -> [bool; 12] {
        [
            self.south,
            self.east,
            self.west,
            self.north,
            self.lb,
            self.rb,
            self.start,
            self.select,
            self.dpad_up,
            self.dpad_down,
            self.dpad_left,
            self.dpad_right,
        ]
    }

    fn axes(self) -> [f64; 6] {
        [self.lx, self.ly, self.rx, self.ry, self.rt, self.lt]
    }

    fn pressed(self, old: Self) -> bool {
        self.buttons()
            .into_iter()
            .zip(old.buttons())
            .any(|(now, was)| now && !was)
    }

    fn moved(self, old: Self) -> bool {
        self.axes()
            .into_iter()
            .zip(old.axes())
            .any(|(now, was)| now.abs() > 0.1 && ((now - was).abs() > 0.04 || was.abs() <= 0.1))
    }
}

/// Where one stick sits when nobody touches it. A worn stick can rest a third
/// of the way over, too far for a dead zone to hide without spoiling the aim.
#[derive(Clone, Copy, Debug, Default)]
struct Rest {
    centre: DVec2,
    /// It has come to rest once since the pad was connected.
    known: bool,
    /// Where the stick last stopped, and for how long, in seconds.
    at: DVec2,
    still: f64,
}

impl Rest {
    /// The furthest off centre that is taken for rest.
    const REACH: f64 = 0.5;
    const TREMBLE: f64 = 0.02;
    const WAIT: f64 = 0.5;

    /// `raw` measured from the resting place, still reaching 1 at the rim.
    fn correct(&mut self, raw: DVec2, dt: f64, riding: bool) -> DVec2 {
        if raw.distance(self.at) > Self::TREMBLE {
            self.at = raw;
            self.still = 0.0;
        }
        self.still += dt;
        // On the snow a thumb may hold a gentle turn. There, only a stick that
        // stops nearer the true centre than its old rest is believed.
        let reach = if riding && self.known {
            self.centre.length() * 0.5
        } else {
            Self::REACH
        };
        if self.still >= Self::WAIT && self.at.length() < reach {
            self.centre = self.at;
            self.known = true;
        }
        let from = raw - self.centre;
        from / (DVec2::ONE + self.centre * -from.signum())
    }
}

pub struct Controls {
    keys: HashSet<KeyCode>,
    pressed: HashSet<KeyCode>,
    prev_keys: HashSet<KeyCode>,
    prev_pad: PadSnapshot,
    trigger_held: [bool; 2],
    nav: NavRepeat,
    last_device: InputDevice,
    /// Keys that went down in the air.
    air_keys: HashSet<KeyCode>,
    /// How long W and S have been down, s.
    held: [f64; 2],
    /// Space went down on the snow, or is still down there: letting go pops.
    crouched: bool,
    /// Time left of the flick up that a key cannot do, s.
    flick: f64,
    mouse_look: DVec2,
    active_pad: Option<usize>,
    pads: Vec<(usize, PadSnapshot)>,
    /// Left and right stick of the active pad.
    rest: [Rest; 2],
    /// Where both sticks sat when the keyboard or mouse took over. A pad left on
    /// the table stays out of it until a stick is moved from there.
    parked: Option<[DVec2; 2]>,
    wait_for_release: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pad: Option<gilrs::Gilrs>,
    #[cfg(target_os = "macos")]
    mac: Option<macos::MacPads>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) web_pad: Option<web_sys::Gamepad>,
}

impl Default for Controls {
    fn default() -> Self {
        Self::new()
    }
}

impl Controls {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let pad = gilrs::Gilrs::new().ok();
        Self {
            keys: HashSet::new(),
            prev_keys: HashSet::new(),
            pressed: HashSet::new(),
            prev_pad: PadSnapshot::default(),
            trigger_held: [false; 2],
            nav: NavRepeat::default(),
            last_device: InputDevice::KeyboardMouse,
            air_keys: HashSet::new(),
            held: [0.; 2],
            crouched: false,
            flick: 0.,
            mouse_look: DVec2::ZERO,
            pads: Vec::new(),
            rest: Default::default(),
            parked: None,
            wait_for_release: false,
            #[cfg(not(target_arch = "wasm32"))]
            pad,
            #[cfg(target_os = "macos")]
            mac: macos::MacPads::new(),
            #[cfg(target_arch = "wasm32")]
            web_pad: None,
            active_pad: None,
        }
    }

    pub fn last_device(&self) -> InputDevice {
        self.last_device
    }

    pub fn note_keyboard_or_mouse(&mut self) {
        self.last_device = InputDevice::KeyboardMouse;
    }

    pub fn gamepad_connected(&self) -> bool {
        self.active_pad.is_some()
    }

    /// The controller actually providing input, even if it cannot rumble.
    #[cfg(target_os = "macos")]
    pub fn mac_pad_name(&self) -> Option<&str> {
        self.mac.as_ref()?.name(self.active_pad?)
    }

    pub fn key_event(&mut self, key: KeyCode, down: bool) {
        if down {
            if self.keys.insert(key) {
                self.note_keyboard_or_mouse();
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

    /// Accumulates relative pointer drag deltas for mouse camera look.
    pub fn add_mouse_look(&mut self, dx: f64, dy: f64) {
        self.mouse_look.x = (self.mouse_look.x + dx).clamp(-2.0, 2.0);
        self.mouse_look.y = (self.mouse_look.y + dy).clamp(-2.0, 2.0);
        self.last_device = InputDevice::KeyboardMouse;
    }

    /// Clears held keyboard state on window focus loss so no keys stick.
    pub fn clear_on_focus_loss(&mut self) {
        self.wait_for_release = true;
        self.keys.clear();
        self.pressed.clear();
        self.prev_pad = PadSnapshot::default();
        self.prev_keys.clear();
        self.mouse_look = DVec2::ZERO;
        self.nav = NavRepeat::default();
    }

    // Select from complete snapshots on both platforms. A hot-plug, a
    // release, or a resting axis must not take over an ongoing turn.
    fn select_pad(&mut self, pads: &[(usize, PadSnapshot)]) -> PadSnapshot {
        let previous = |id| {
            self.pads
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, s)| *s)
                .unwrap_or_default()
        };
        // A one-frame button edge must survive simultaneous stick motion.
        let active = pads
            .iter()
            .find(|(id, s)| s.pressed(previous(*id)))
            .or_else(|| pads.iter().find(|(id, s)| s.moved(previous(*id))));
        let selected = active
            .or_else(|| pads.iter().find(|(id, _)| Some(*id) == self.active_pad))
            .or_else(|| pads.first());
        let id = selected.map(|(id, _)| *id);
        self.prev_pad = id.map(previous).unwrap_or_default();
        if self.active_pad != id {
            self.nav = NavRepeat::default();
            self.rest = Default::default();
        }
        self.active_pad = id;
        self.pads.clear();
        self.pads.extend_from_slice(pads);
        if id.is_none() {
            self.note_keyboard_or_mouse();
        }
        if self.wait_for_release {
            // Buttons only: a stick that never quite centres must not lock the
            // player out.
            self.wait_for_release = pads.iter().any(|(_, s)| s.buttons().contains(&true));
            return PadSnapshot::default();
        }
        if active.is_some() {
            self.last_device = InputDevice::Gamepad;
        }
        selected.map(|(_, s)| *s).unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_pad(&mut self) -> PadSnapshot {
        let pads = self.poll_gilrs();
        // Both see the same pads. Apple's framework is the one that can read them all.
        #[cfg(target_os = "macos")]
        let pads = self
            .mac
            .as_mut()
            .map(macos::MacPads::poll)
            .filter(|found| !found.is_empty())
            .unwrap_or(pads);
        self.select_pad(&pads)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_gilrs(&mut self) -> Vec<(usize, PadSnapshot)> {
        use gilrs::{Axis::*, Button::*, EventType};
        let Some(pad) = self.pad.as_mut() else {
            return Vec::new();
        };
        let mut taps = Vec::new();
        while let Some(ev) = pad.next_event() {
            match ev.event {
                EventType::ButtonPressed(button, _) => taps.push((ev.id, button)),
                EventType::Disconnected => {
                    taps.retain(|(id, _)| *id != ev.id);
                    self.pads.retain(|(id, _)| *id != usize::from(ev.id));
                }
                _ => {}
            }
        }
        let mut snapshots = Vec::new();
        for (id, p) in pad.gamepads() {
            let a = |axis| f64::from(p.value(axis));
            let bv = |btn| p.button_data(btn).map_or(0., |d| f64::from(d.value()));
            let bp = |btn| p.is_pressed(btn) || bv(btn) > 0.5 || taps.contains(&(id, btn));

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
            };
            snapshots.push((usize::from(id), snap));
        }
        snapshots
    }

    #[cfg(target_arch = "wasm32")]
    fn poll_pad(&mut self) -> PadSnapshot {
        use wasm_bindgen::JsCast;
        self.web_pad = None;
        let Some(win) = web_sys::window() else {
            return PadSnapshot::default();
        };
        let mut snapshots = Vec::new();
        if let Ok(pads) = win.navigator().get_gamepads() {
            for (id, entry) in pads.iter().enumerate() {
                if let Ok(p) = entry.dyn_into::<web_sys::Gamepad>() {
                    if !p.connected() {
                        continue;
                    }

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
                    };
                    snapshots.push((id, snap));
                }
            }
            let selected = self.select_pad(&snapshots);
            self.web_pad = self
                .active_pad
                .and_then(|id| pads.get(id as u32).dyn_into().ok());
            return selected;
        }
        self.select_pad(&[])
    }

    /// The pad with both sticks measured from where they rest.
    fn centred(&mut self, mut pad: PadSnapshot, dt: f64, riding: bool) -> PadSnapshot {
        if self.active_pad.is_some() && !self.wait_for_release {
            let raw = [DVec2::new(pad.lx, pad.ly), DVec2::new(pad.rx, pad.ry)];
            let [left, right] = &mut self.rest;
            (pad.lx, pad.ly) = left.correct(raw[0], dt, riding).into();
            (pad.rx, pad.ry) = right.correct(raw[1], dt, riding).into();
            if self.last_device == InputDevice::KeyboardMouse {
                let from = *self.parked.get_or_insert(raw);
                if raw
                    .iter()
                    .zip(from)
                    .any(|(now, was)| now.distance(was) > 0.12)
                {
                    self.last_device = InputDevice::Gamepad;
                }
            }
            if self.last_device == InputDevice::KeyboardMouse {
                (pad.lx, pad.ly, pad.rx, pad.ry) = (0.0, 0.0, 0.0, 0.0);
            } else {
                self.parked = None;
            }
        }
        pad
    }

    fn note_air_keys(&mut self, options: InputOptions, dt: f64) {
        const KEYS: [KeyCode; 6] = [KeyW, KeyS, ArrowUp, ArrowDown, ArrowLeft, ArrowRight];
        /// Players press the key for a flip up to that long before the lip, s, and it is
        /// noticed a little after it.
        const EARLY: f64 = 0.35;
        let [aloft, rail, soaring] =
            [options.aloft, options.rail, options.soaring].map(|on| on && options.riding);
        for (i, key) in [KeyW, KeyS].into_iter().enumerate() {
            let down = self.held_or_tapped(key);
            self.held[i] = if down { self.held[i] + dt } else { 0. };
            if down && soaring && self.held[i] < EARLY {
                self.air_keys.insert(key);
            }
        }
        for key in KEYS {
            let held = (aloft || rail && matches!(key, ArrowLeft | ArrowRight))
                && self.held_or_tapped(key);
            let new = held && !self.prev_keys.contains(&key);
            if new || held && self.air_keys.contains(&key) {
                self.air_keys.insert(key);
            } else {
                self.air_keys.remove(&key);
            }
        }
    }

    /// Keys cannot flick, so letting go of Space does it. The game knows one rule.
    fn note_crouch(&mut self, options: InputOptions, dt: f64) {
        /// Long enough for a frame or two at any rate, s.
        const FLICK: f64 = 0.06;
        self.flick = (self.flick - dt).max(0.);
        let held = options.riding && self.held_or_tapped(Space);
        if held {
            // Pressed in the air it is a grab.
            self.crouched |= !options.aloft;
        } else if std::mem::take(&mut self.crouched) && options.riding {
            self.flick = FLICK;
        }
    }

    fn axes_from(&self, pad: PadSnapshot, options: InputOptions) -> (InputFrame, DVec2) {
        let air = |key| if self.air_keys.contains(&key) { 1. } else { 0. };
        let k = |key| {
            let held = self.held_or_tapped(key) && !self.air_keys.contains(&key);
            if held { 1. } else { 0. }
        };
        let dead = options.deadzone;
        let stick = |x: f64| x.signum() * (x.abs() - dead).max(0.) / (1. - dead);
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
        if options.riding && (pad.dpad_down || k(KeyV) > 0.5) {
            buttons = buttons.with(Buttons::SWITCH);
        }
        // On skis the right stick is the body, and looks around with LB held.
        let (right, looking) = (
            DVec2::new(stick(pad.rx), stick(pad.ry)),
            !options.riding || pad.lb,
        );
        let [look, body] = if looking {
            [right, DVec2::ZERO]
        } else {
            [DVec2::ZERO, right]
        };
        let look_x = look.x + k(ArrowRight) - k(ArrowLeft) + self.mouse_look.x;
        let look_y = look.y + k(ArrowUp) - k(ArrowDown) + self.mouse_look.y;
        let look = DVec2::new(
            if options.invert_look_x {
                -look_x
            } else {
                look_x
            },
            if options.invert_look_y {
                -look_y
            } else {
                look_y
            },
        );
        let steer = stick(pad.lx) + k(KeyD) - k(KeyA);
        let (go, slow) = (
            trigger(pad.rt),
            trigger(pad.lt) + k(ShiftLeft) + k(ShiftRight),
        );
        let frame = if options.riding {
            let (go, slow) = (go + k(KeyW), slow + k(KeyS));
            let ahead = stick(pad.ly) + air(KeyW) - air(KeyS);
            let up = air(ArrowUp) - air(ArrowDown);
            let aside = air(ArrowRight) - air(ArrowLeft);
            InputFrame::from_axes(steer, ahead, go, slow, buttons).with_body(
                body.y + k(KeyE) - k(Space) + up + f64::from(self.flick > 0.),
                body.x + aside,
            )
        } else {
            let ahead = stick(pad.ly) + k(KeyW) - k(KeyS);
            InputFrame::from_axes(steer, ahead, go + k(Space), slow, buttons)
        };
        (
            frame,
            (look * options.look_sensitivity).clamp(-DVec2::ONE, DVec2::ONE),
        )
    }

    /// Samples skiing controls (`InputFrame`) and look vector with default inversion.
    #[cfg(test)]
    pub fn sample(&mut self) -> (InputFrame, DVec2) {
        let pad = self.poll_pad();
        self.axes_from(pad, InputOptions::default())
    }

    /// Polls both live skiing controls and edge-triggered UI/menu actions once per frame.
    pub fn poll_frame(
        &mut self,
        dt: f64,
        options: InputOptions,
    ) -> (InputFrame, DVec2, MenuActions) {
        let pad = self.poll_pad();
        let pad = self.centred(pad, dt, options.riding);
        self.note_air_keys(options, dt);
        self.note_crouch(options, dt);
        let (frame, look) = self.axes_from(pad, options);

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

        let [older, newer] = self.trigger_edges(pad);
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
            replay_view: key_edge(KeyC) || pad_edge(pad.dpad_up, self.prev_pad.dpad_up),
            look_back: key_edge(KeyL)
                || key_edge(Tab)
                || pad_edge(pad.select, self.prev_pad.select),
            action_x: key_edge(KeyX) || key_edge(KeyR) || pad_edge(pad.west, self.prev_pad.west),
            action_y: key_edge(KeyY) || key_edge(KeyP) || pad_edge(pad.north, self.prev_pad.north),
            outfit_prev: key_edge(BracketLeft) || older,
            outfit_next: key_edge(BracketRight) || newer,
            copy: key_edge(KeyC),
            paste: key_edge(KeyV),
            slow_mo: key_edge(KeyT) || pad_edge(pad.west, self.prev_pad.west),
            free_orbit: key_edge(KeyF) || pad_edge(pad.north, self.prev_pad.north),
            tuning_toggle: key_edge(F1),
            ab_swap: key_edge(F2),
        };

        self.pressed.clear();
        self.prev_keys.clone_from(&self.keys);
        self.mouse_look = DVec2::ZERO;

        (frame, look, actions)
    }

    // An analog trigger hovering near half travel must not skip through outfits.
    fn trigger_edges(&mut self, pad: PadSnapshot) -> [bool; 2] {
        let values = [pad.lt, pad.rt];
        std::array::from_fn(|i| {
            let held = &mut self.trigger_held[i];
            let edge = !*held && values[i] >= 0.55;
            *held = edge || (*held && values[i] > 0.25);
            edge
        })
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
            trigger_held: [false; 2],
            nav: NavRepeat::default(),
            last_device: InputDevice::KeyboardMouse,
            air_keys: HashSet::new(),
            held: [0.; 2],
            crouched: false,
            flick: 0.,
            mouse_look: DVec2::ZERO,
            pads: Vec::new(),
            rest: Default::default(),
            parked: None,
            wait_for_release: false,
            pad: None,
            #[cfg(target_os = "macos")]
            mac: None,
            active_pad: None,
        }
    }

    #[test]
    fn one_history_step_per_key_or_trigger_pull() {
        let mut controls = test_controls(HashSet::from([BracketLeft]));
        let poll = |c: &mut Controls| c.poll_frame(0.016, InputOptions::default()).2;
        assert!(poll(&mut controls).outfit_prev);
        assert!(!poll(&mut controls).outfit_prev);
        controls.key_event(BracketRight, true);
        assert!(poll(&mut controls).outfit_next);
        let mut sample = |lt, rt| {
            controls.trigger_edges(PadSnapshot {
                lt,
                rt,
                ..Default::default()
            })
        };
        assert_eq!(sample(0.04, 0.), [false, false]);
        assert_eq!(sample(0.9, 0.), [true, false]);
        assert_eq!(sample(0.5, 0.8), [false, true]);
        assert_eq!(sample(0.9, 1.), [false, false]);
        assert_eq!(sample(0.2, 0.), [false, false]);
        assert_eq!(sample(0.8, 0.), [true, false]);
    }

    #[test]
    fn keyboard_matches_pad_axes_and_actions() {
        let mut controls = test_controls(HashSet::from([
            KeyD, KeyW, Space, Enter, KeyX, KeyY, ArrowLeft,
        ]));
        let (frame, look) = controls.sample();
        assert_eq!(frame.steer(), 1.);
        assert_eq!(frame.stance(), 1.);
        assert_eq!(frame.go(), 1.);
        assert_eq!(frame.slow(), 0.);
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
    fn down_and_v_only_turn_the_skis_around_while_riding() {
        for riding in [false, true] {
            let options = InputOptions {
                riding,
                ..Default::default()
            };
            let pad = PadSnapshot {
                dpad_down: true,
                ..Default::default()
            };
            let (controller, _) = test_controls(HashSet::new()).axes_from(pad, options);
            let (keyboard, _) =
                test_controls(HashSet::from([KeyV])).axes_from(PadSnapshot::default(), options);
            assert_eq!(controller, keyboard);
            assert_eq!(controller.buttons.has(Buttons::SWITCH), riding);
        }
    }

    #[test]
    fn on_skis_the_right_stick_is_the_body() {
        let riding = InputOptions {
            riding: true,
            ..Default::default()
        };
        let pad = PadSnapshot {
            ly: 1.0,
            rx: -1.0,
            ry: -1.0,
            rt: 1.0,
            ..Default::default()
        };
        let none = test_controls(HashSet::new());
        let (frame, look) = none.axes_from(pad, riding);
        assert_eq!((frame.go(), frame.slow()), (1., 0.));
        assert_eq!((frame.body(), frame.side()), (-1., -1.));
        assert_eq!(look, DVec2::ZERO);
        // LB turns it into the camera, and off the snow it always is.
        let held = PadSnapshot { lb: true, ..pad };
        for (pad, options) in [(held, riding), (pad, InputOptions::default())] {
            let (frame, look) = none.axes_from(pad, options);
            assert_eq!((frame.body, frame.side), (0, 0));
            assert_eq!(look, -DVec2::ONE);
        }
        let keys = |keys: &[KeyCode]| {
            let controls = test_controls(keys.iter().copied().collect());
            controls.axes_from(PadSnapshot::default(), riding).0
        };
        let go = keys(&[KeyW, Space]);
        assert_eq!((go.go(), go.stance(), go.body()), (1., 0., -1.));
        for key in [KeyS, ShiftLeft] {
            assert_eq!(keys(&[key]).slow(), 1.);
        }
        assert_eq!(keys(&[KeyE]).body(), 1.);
    }

    #[test]
    fn keys_pressed_in_the_air_flip_and_those_from_the_snow_go_on() {
        let mut controls = test_controls(HashSet::from([KeyW]));
        let mut fly = |keys: &[KeyCode], aloft, soaring| {
            controls.prev_keys = std::mem::take(&mut controls.keys);
            controls.keys = keys.iter().copied().collect();
            let riding = InputOptions {
                riding: true,
                aloft,
                soaring,
                ..Default::default()
            };
            controls.note_air_keys(riding, 0.1);
            controls.axes_from(PadSnapshot::default(), riding).0
        };
        let mut frame = |keys: &[KeyCode], aloft| fly(keys, aloft, false);
        let sticks = |f: InputFrame| (f.go(), f.slow(), f.stance());
        assert_eq!(sticks(frame(&[KeyW], false)), (1., 0., 0.));
        // Still held over the lip: go on. Pressed again: over forward.
        assert_eq!(sticks(frame(&[KeyW], true)), (1., 0., 0.));
        assert_eq!(sticks(frame(&[], true)), (0., 0., 0.));
        assert_eq!(sticks(frame(&[KeyW], true)), (0., 0., 1.));
        assert_eq!(sticks(frame(&[KeyS], true)), (0., 0., -1.));
        assert_eq!(sticks(frame(&[KeyS], true)), (0., 0., -1.));
        // Down again it is the brake.
        assert_eq!(sticks(frame(&[KeyS], false)), (0., 1., 0.));
        assert_eq!(frame(&[ArrowDown, ArrowRight], true).body(), -1.);

        // 30 of the 134 flights that the player skied with keys on 26 December began with W or
        // S down up to 0.3 s before the lip. No flip came for as long as it was held.
        // Who has been braking for longer goes on braking.
        for (before, then) in [(2, (0., 0., -1.)), (5, (0., 1., 0.))] {
            fly(&[], false, false);
            for _ in 0..before {
                assert_eq!(sticks(fly(&[KeyS], false, false)), (0., 1., 0.));
            }
            assert_eq!(sticks(fly(&[KeyS], true, true)), then);
        }
    }

    #[test]
    fn rail_twist_does_not_turn_the_camera_or_start_a_flip() {
        let mut controls = test_controls(HashSet::from([ArrowRight, KeyW]));
        let rail = InputOptions {
            riding: true,
            rail: true,
            ..Default::default()
        };
        controls.note_air_keys(rail, 0.016);
        let (frame, look) = controls.axes_from(PadSnapshot::default(), rail);
        assert_eq!((frame.side(), frame.stance(), look.x), (1., 0., 0.));
    }

    #[test]
    fn letting_go_of_space_flicks_the_stick_up() {
        let mut controls = test_controls(HashSet::new());
        let mut body = |held: bool, aloft| {
            controls.keys = held.then_some(Space).into_iter().collect();
            let riding = InputOptions {
                riding: true,
                aloft,
                ..Default::default()
            };
            controls.note_crouch(riding, 0.016);
            let frame = controls.axes_from(PadSnapshot::default(), riding).0;
            frame.body()
        };
        assert_eq!(body(true, false), -1.);
        assert_eq!(body(false, false), 1.);
        let after: Vec<f64> = (0..5).map(|_| body(false, false)).collect();
        assert_eq!(after.last(), Some(&0.), "{after:?}");
        // A grab in the air is only let go. One that lasts to the snow is a crouch.
        assert_eq!((body(true, true), body(false, true)), (-1., 0.));
        assert_eq!((body(true, true), body(true, false)), (-1., -1.));
        assert_eq!(body(false, false), 1.);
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
        controls.select_pad(&[(
            0,
            PadSnapshot {
                south: true,
                ..Default::default()
            },
        )]);
        assert!(controls.gamepad_connected());
        assert_eq!(controls.last_device(), InputDevice::Gamepad);
        controls.note_keyboard_or_mouse();
        assert_eq!(controls.last_device(), InputDevice::KeyboardMouse);
        controls.select_pad(&[]);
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
            InputOptions::default(),
        );
        assert_eq!(frame, InputFrame::default());
        assert_eq!(look, DVec2::X);
    }

    #[test]
    fn keyboard_tap_completed_before_redraw_is_consumed_once() {
        let mut controls = test_controls(HashSet::new());
        controls.key_event(KeyP, true);
        controls.key_event(KeyP, false);
        let sample = controls.poll_frame(0.01, InputOptions::default());
        assert!(sample.0.buttons.has(Buttons::SET_PIN) && sample.2.action_y);
        assert_eq!(
            controls.poll_frame(0.01, InputOptions::default()).0,
            InputFrame::default()
        );
    }

    #[test]
    fn a_second_pad_requires_intent_and_gets_its_own_button_edges() {
        let mut c = test_controls(HashSet::new());
        let held = PadSnapshot {
            south: true,
            ..Default::default()
        };
        let noise = PadSnapshot {
            lx: 0.02,
            rt: 0.01,
            ..Default::default()
        };
        assert!(c.select_pad(&[(0, held)]).south);
        c.note_keyboard_or_mouse();
        assert!(c.select_pad(&[(0, held), (1, noise)]).south);
        assert_eq!(c.last_device(), InputDevice::KeyboardMouse);
        assert!(c.select_pad(&[(0, held), (1, held)]).south);
        assert!(!c.prev_pad.south);
        assert_eq!(c.active_pad, Some(1));
        assert_eq!(c.last_device(), InputDevice::Gamepad);
        c.select_pad(&[(0, held)]);
        assert!(c.prev_pad.south);
        assert_eq!(c.active_pad, Some(0));
        c.select_pad(&[]);
        assert_eq!(c.last_device(), InputDevice::KeyboardMouse);
    }

    #[test]
    fn a_stick_that_rests_off_centre_reads_as_centred() {
        let mut c = test_controls(HashSet::new());
        let step = |c: &mut Controls, x: f64, y: f64, riding: bool, seconds: f64| {
            let mut out = InputFrame::default();
            for _ in 0..(seconds * 60.0) as usize {
                let pad = PadSnapshot {
                    lx: x,
                    ly: y,
                    ..PadSnapshot::default()
                };
                let pad = c.select_pad(&[(0, pad)]);
                let pad = c.centred(pad, 1.0 / 60.0, riding);
                out = c.axes_from(pad, InputOptions::default()).0;
            }
            out
        };
        // The player's left stick, read with nobody touching it.
        let rest = (-0.167, 0.293);
        assert_ne!(
            step(&mut c, rest.0, rest.1, false, 0.1),
            InputFrame::default()
        );
        assert_eq!(
            step(&mut c, rest.0, rest.1, false, 1.0),
            InputFrame::default()
        );
        assert_eq!(
            step(&mut c, rest.0, rest.1, true, 5.0),
            InputFrame::default()
        );
        // A Mac finds the pad about a second late, when the ride may have begun.
        let mut late = test_controls(HashSet::new());
        assert_eq!(
            step(&mut late, rest.0, rest.1, true, 1.0),
            InputFrame::default()
        );
        // The rim still means everything, on both sides.
        let full = |x, y| InputFrame::from_axes(x, y, 0.0, 0.0, Buttons::default());
        assert_eq!(step(&mut c, 1.0, rest.1, true, 0.1), full(1.0, 0.0));
        assert_eq!(step(&mut c, -1.0, rest.1, true, 0.1), full(-1.0, 0.0));
        // A gentle turn held on the snow stays a turn.
        let held = step(&mut c, 0.3, rest.1, true, 0.1);
        assert_ne!(held, InputFrame::default());
        assert_eq!(step(&mut c, 0.3, rest.1, true, 5.0), held);
        // Picked up off the table, the stick springs back to the middle.
        assert_eq!(step(&mut c, 0.01, 0.0, true, 1.0), InputFrame::default());
        assert_eq!(step(&mut c, 1.0, 0.0, true, 0.1), full(1.0, 0.0));
    }

    #[test]
    fn a_pad_on_the_table_leaves_the_keyboard_alone() {
        let mut c = test_controls(HashSet::new());
        let frame = |c: &mut Controls, x: f64, y: f64| {
            let pad = PadSnapshot {
                lx: x,
                ly: y,
                ..PadSnapshot::default()
            };
            let pad = c.select_pad(&[(0, pad)]);
            let pad = c.centred(pad, 1.0 / 60.0, true);
            c.axes_from(pad, InputOptions::default()).0
        };
        let steer = |x| InputFrame::from_axes(x, 0.0, 0.0, 0.0, Buttons::default());
        // Further over than anything taken for rest, as in the player's run.
        let table = (-0.6, 0.4);
        frame(&mut c, table.0, table.1);
        for (key, turn) in [(KeyCode::KeyD, 1.0), (KeyCode::KeyA, -1.0)] {
            c.key_event(key, true);
            for i in 0..200 {
                let tremble = 0.009 * f64::from(i % 2);
                assert_eq!(frame(&mut c, table.0, table.1 + tremble), steer(turn));
            }
            c.key_event(key, false);
            c.pressed.clear();
            assert_eq!(frame(&mut c, table.0, table.1), steer(0.0));
        }
        // However slowly the stick is moved, it takes over again.
        for i in 0..200 {
            frame(&mut c, table.0 + f64::from(i) * 0.008, 0.0);
        }
        assert_eq!(c.last_device(), InputDevice::Gamepad);
        assert_eq!(frame(&mut c, 1.0, 0.0), steer(1.0));
    }

    #[test]
    fn a_discrete_press_wins_over_another_pads_moving_stick() {
        let mut c = test_controls(HashSet::new());
        let turning = |lx| {
            (
                0,
                PadSnapshot {
                    lx,
                    ..Default::default()
                },
            )
        };
        c.select_pad(&[turning(0.2), (1, PadSnapshot::default())]);
        let pause = PadSnapshot {
            start: true,
            ..Default::default()
        };
        assert!(c.select_pad(&[turning(0.5), (1, pause)]).start);
        assert!(!c.prev_pad.start);
    }

    #[test]
    fn focus_loss_requires_released_buttons_before_resuming() {
        let mut c = test_controls(HashSet::new());
        let held = PadSnapshot {
            west: true,
            ..Default::default()
        };
        c.select_pad(&[(2, held)]);
        c.clear_on_focus_loss();
        assert!(!c.select_pad(&[(2, held)]).west);
        // A stick resting off centre does not count as held.
        let drifting = PadSnapshot {
            lx: 0.2,
            ..Default::default()
        };
        c.select_pad(&[(2, drifting)]);
        assert!(c.select_pad(&[(2, held)]).west);
    }
}
