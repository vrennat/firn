//! Gamepad and keyboard input polling, hot-plug handling, last-used device
//! tracking, and discrete menu navigation actions (SPEC 8.3, 14).

mod advanced;
mod hands;
pub use hands::Surface;
mod photo;
mod prefs;
#[cfg(target_os = "windows")]
mod touchpad;
pub(crate) use photo::PhotoInput;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod advanced_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod classic_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod finish_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod look_behind_tests;

use advanced::Advanced;
use firn_sim::input::{Buttons, InputFrame};
use glam::DVec2;
pub use prefs::{Prefs, SkiControls};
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
    pub layout: SkiControls,
    pub invert_look_x: bool,
    pub invert_look_y: bool,
    pub look_sensitivity: f64,
    /// Fraction of stick travel ignored around the centre.
    pub deadzone: f64,
    /// Someone is skiing: the right stick is the body, W goes and S slows down, and a
    /// stick held still may be meant. Otherwise these fly a camera.
    pub riding: bool,
    /// During a fall the right stick can turn an outside camera.
    pub crash_look: bool,
    /// A manual photo or replay camera. Do not learn a steady, deliberate
    /// deflection as stick drift, and measure right-drags by distance.
    pub framing: bool,
    /// Off the snow: W and S pressed now flip, and the arrows pressed now are the
    /// right stick. The same keys held since the snow go on as they were.
    pub aloft: bool,
    /// Actual contact, independent of the longer wind-up window in Afterglow.
    pub surface: Surface,
    /// A bumper grab accepted by the skier on the last simulation step.
    pub grab_hand: Option<firn_sim::skier::GrabHand>,
    /// Skiing switch reverses which foot is on the outside of a turn.
    pub backwards: bool,
    /// Mean cant of the ski bases on snow, radians in boot space.
    pub ski_edge: f64,
    /// In a flight with time for a flip. After a pop, W and S pressed just before it were
    /// meant for that as well.
    pub soaring: bool,
}

impl Default for InputOptions {
    fn default() -> Self {
        Self {
            layout: SkiControls::Classic,
            invert_look_x: false,
            invert_look_y: false,
            look_sensitivity: 1.0,
            deadzone: 0.1,
            riding: false,
            crash_look: false,
            framing: false,
            aloft: false,
            surface: Surface::Snow,
            grab_hand: None,
            backwards: false,
            ski_edge: 0.,
            soaring: false,
        }
    }
}

/// UI and camera actions from keyboard or gamepad. Edges unless marked as held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuActions {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// A held direction may scroll a list but must not change a dialog's answer.
    pub nav_repeat: bool,
    pub confirm: bool,
    pub back: bool,
    pub backspace: bool,
    pub pause: bool,
    pub tab_prev: bool,
    pub tab_next: bool,
    /// Bumpers only. E is a digit while typing an invitation.
    pub code_group: i8,
    pub camera_cycle: bool,
    /// Only a fresh press on snow can start a glance. Holding through a
    /// map start, replay export or pause must not turn the camera around.
    pub look_behind: bool,
    pub look_behind_held: bool,
    /// The next view in a replay, where the camera button changes the shot.
    pub replay_view: bool,
    pub photo: PhotoInput,
    pub frame_step: i8,
    pub action_x: bool,
    pub action_y: bool,
    pub outfit_prev: bool,
    pub outfit_next: bool,
    /// For text codes: C and V, with or without a command key.
    pub copy: bool,
    pub paste: bool,
    pub slow_mo: bool,
    pub free_orbit: bool,
    pub feedback: bool,
    /// Touchpad click, D-pad left, or M. Never a finger resting on the pad.
    pub mountain_map: bool,
    /// An intentional press at a lower station.
    pub lift: bool,
    /// Discrete route selection independent of stick movement on the map.
    pub map_run: i8,
    /// Cycle live skiers independently of the route list and the waypoint.
    pub map_skier: bool,
    /// On the live map, the south button travels and the stick click marks.
    pub map_start: bool,
    pub map_mark: bool,
    /// G or right stick click outside the map (export and wardrobe).
    pub action_g: bool,
    pub tuning_toggle: bool,
    pub ab_swap: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct NavRepeat {
    held: [bool; 6],
    timers: [f64; 6],
}

impl NavRepeat {
    fn update(&mut self, raw: [bool; 6], dt: f64) -> [bool; 6] {
        let mut out = [false; 6];
        for i in 0..raw.len() {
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

/// The five Sony models whose Windows entries in gilrs' controller database
/// specify touchpad:b13. WGI encodes raw buttons as their zero-based index.
/// Standard Xbox mappings and Sony's Access controller have other layouts.
#[cfg(any(target_os = "windows", all(test, not(target_arch = "wasm32"))))]
fn sony_click(vendor: Option<u16>, product: Option<u16>) -> Option<usize> {
    match (vendor?, product?) {
        (0x054c, 0x05c4 | 0x09cc | 0x0ba0 | 0x0ce6 | 0x0df2) => Some(13),
        _ => None,
    }
}

#[cfg(any(target_os = "windows", all(test, not(target_arch = "wasm32"))))]
fn windows_touchpad(vendor: Option<u16>, product: Option<u16>, code: u32) -> bool {
    sony_click(vendor, product) == Some(code as usize)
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
    left_click: bool,
    right_click: bool,
    select: bool,
    dpad_up: bool,
    dpad_down: bool,
    dpad_left: bool,
    dpad_right: bool,
    touchpad: bool,
}

impl PadSnapshot {
    fn buttons(self) -> [bool; 15] {
        [
            self.south,
            self.east,
            self.west,
            self.north,
            self.lb,
            self.rb,
            self.start,
            self.left_click,
            self.right_click,
            self.select,
            self.dpad_up,
            self.dpad_down,
            self.dpad_left,
            self.dpad_right,
            self.touchpad,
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
    advanced: Advanced,
    hands: hands::Hands,
    keys: HashSet<KeyCode>,
    pressed: HashSet<KeyCode>,
    prev_keys: HashSet<KeyCode>,
    /// Keys held while a modal text box closed; ignored until released.
    swallowed: HashSet<KeyCode>,
    prev_pad: PadSnapshot,
    trigger_held: [bool; 2],
    photo_held: [bool; 4],
    nav: NavRepeat,
    last_device: InputDevice,
    /// Keys that went down in the air.
    air_keys: HashSet<KeyCode>,
    /// How long W and S have been down, s.
    held: [f64; 2],
    /// W or S had just gone down when the crouch let go. Held to the lip, it asks for a flip.
    meant: [bool; 2],
    /// Space went down on the snow, or is still down there: letting go pops.
    crouched: bool,
    /// Time left of the flick up that a key cannot do, s.
    flick: f64,
    /// Time left in which that counts as a pop off the lip that comes, s.
    popped: f64,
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
    #[cfg(target_os = "windows")]
    touchpads: touchpad::Pads,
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

/// Players press the key for a flip up to that long before the lip, s, and it is
/// noticed a little after it. Without a pop it was `go` or the brake: off a cliff
/// that would throw them over.
const EARLY: f64 = 0.35;
/// Players let go of the crouch 0.2 to 0.35 s before the lip.
const POPPED: f64 = 0.5;

impl Controls {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let pad = gilrs::Gilrs::new().ok();
        Self {
            advanced: Advanced::default(),
            hands: hands::Hands::default(),
            keys: HashSet::new(),
            prev_keys: HashSet::new(),
            pressed: HashSet::new(),
            swallowed: HashSet::new(),
            prev_pad: PadSnapshot::default(),
            trigger_held: [false; 2],
            photo_held: [false; 4],
            nav: NavRepeat::default(),
            last_device: InputDevice::KeyboardMouse,
            air_keys: HashSet::new(),
            held: [0.; 2],
            meant: [false; 2],
            crouched: false,
            flick: 0.,
            popped: 0.,
            mouse_look: DVec2::ZERO,
            pads: Vec::new(),
            rest: Default::default(),
            parked: None,
            wait_for_release: false,
            #[cfg(not(target_arch = "wasm32"))]
            pad,
            #[cfg(target_os = "windows")]
            touchpads: touchpad::Pads::default(),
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

    #[cfg(not(target_arch = "wasm32"))]
    pub fn feedback_held(&self) -> bool {
        self.keys.contains(&KeyCode::KeyF)
    }

    pub fn gamepad_connected(&self) -> bool {
        self.active_pad.is_some()
    }

    /// The controller actually providing input, even if it cannot rumble.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pad_name(&self) -> Option<String> {
        let active = self.active_pad?;
        #[cfg(target_os = "macos")]
        return self.mac.as_ref()?.name(active).map(str::to_owned);
        #[cfg(not(target_os = "macos"))]
        (self.pad.as_ref()?.gamepads())
            .find(|(id, _)| usize::from(*id) == active)
            .map(|(_, pad)| pad.name().to_owned())
    }

    pub fn key_event(&mut self, key: KeyCode, down: bool) {
        if down {
            if self.swallowed.contains(&key) {
                return;
            }
            if self.keys.insert(key) {
                self.note_keyboard_or_mouse();
                self.pressed.insert(key);
            }
        } else {
            self.swallowed.remove(&key);
            self.keys.remove(&key);
            self.prev_keys.remove(&key);
        }
    }

    /// Lets go of a Shift key whose release never arrived. The system can swallow it,
    /// for example under a shortcut of its own, and the brake then stayed on. Call it
    /// when no Shift key is down.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn release_lost_shift(&mut self) {
        self.keys
            .retain(|k| !matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight));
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
        self.advanced = Advanced::default();
        self.hands = hands::Hands::default();
        self.wait_for_release = true;
        self.photo_held = [false; 4];
        self.swallowed.clear();
        self.keys.clear();
        self.pressed.clear();
        self.air_keys.clear();
        self.crouched = false;
        self.flick = 0.0;
        self.prev_pad = PadSnapshot::default();
        self.prev_keys.clear();
        self.mouse_look = DVec2::ZERO;
        self.nav = NavRepeat::default();
    }

    /// Swallows any keys or gamepad buttons still held when a modal box closes so
    /// typed letters, Enter, Space, or Esc cannot leak into the resumed game.
    pub fn disarm_after_modal(&mut self) {
        self.advanced = Advanced::default();
        self.hands = hands::Hands::default();
        self.swallowed.extend(self.keys.drain());
        self.pressed.clear();
        self.prev_keys.clear();
        self.air_keys.clear();
        self.crouched = false;
        self.flick = 0.0;
        self.mouse_look = DVec2::ZERO;
        self.nav = NavRepeat::default();
        self.wait_for_release = true;
    }

    /// A name can be closed while scrolling its keyboard. Hold the
    /// navigation stick until it returns to rest, like a photo orbit.
    pub(crate) fn disarm_after_name(&mut self) {
        self.disarm_after_modal();
        if let Some((_, pad)) = self
            .pads
            .iter()
            .find(|(id, _)| Some(*id) == self.active_pad)
        {
            self.photo_held[0] |= pad.lx.abs().max(pad.ly.abs()) > 0.45;
        }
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
            self.advanced = Advanced::default();
            self.hands = hands::Hands::default();
            self.photo_held = [false; 4];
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
            if self.wait_for_release || !self.photo_held.contains(&true) {
                return PadSnapshot::default();
            }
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
            #[cfg(target_os = "windows")]
            if matches!(ev.event, EventType::Connected | EventType::Disconnected) {
                self.touchpads.reset();
            }
            match ev.event {
                EventType::ButtonPressed(button, code) => taps.push((ev.id, button, code)),
                EventType::Disconnected => {
                    taps.retain(|(id, _, _)| *id != ev.id);
                    self.pads.retain(|(id, _)| *id != usize::from(ev.id));
                }
                _ => {}
            }
        }
        let mut snapshots = Vec::new();
        for (id, p) in pad.gamepads() {
            let a = |axis| f64::from(p.value(axis));
            let bv = |btn| p.button_data(btn).map_or(0., |d| f64::from(d.value()));
            let bp = |btn| {
                p.is_pressed(btn)
                    || bv(btn) > 0.5
                    || taps
                        .iter()
                        .any(|&(key, button, _)| key == id && button == btn)
            };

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
                left_click: bp(LeftThumb),
                right_click: bp(RightThumb),
                select: bp(Select),
                dpad_up: bp(DPadUp),
                dpad_down: bp(DPadDown),
                dpad_left: bp(DPadLeft),
                dpad_right: bp(DPadRight),
                // Preserve short taps from gilrs as well as raw Sony clicks
                // that the standard Windows gamepad layout omits.
                #[cfg(target_os = "windows")]
                touchpad: {
                    let is_click = |code: gilrs::ev::Code| {
                        windows_touchpad(p.vendor_id(), p.product_id(), code.into_u32())
                    };
                    p.state()
                        .buttons()
                        .any(|(code, data)| data.is_pressed() && is_click(code))
                        || taps
                            .iter()
                            .any(|&(key, _, code)| key == id && is_click(code))
                        || self.touchpads.click(p.vendor_id(), p.product_id())
                },
                #[cfg(not(target_os = "windows"))]
                touchpad: false,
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
                        left_click: bp(10),
                        right_click: bp(11),
                        dpad_up: bp(12),
                        dpad_down: bp(13),
                        dpad_left: bp(14),
                        dpad_right: bp(15),
                        // Chromium exposes the Sony click after the 17 standard buttons.
                        touchpad: bp(17)
                            && crate::ui::prompts::PadStyle::from_controller_name(&p.id())
                                == crate::ui::prompts::PadStyle::PlayStation,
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
        let [aloft, soaring] = [options.aloft, options.soaring].map(|on| on && options.riding);
        for (i, key) in [KeyW, KeyS].into_iter().enumerate() {
            let down = self.held_or_tapped(key);
            self.held[i] = if down { self.held[i] + dt } else { 0. };
            self.meant[i] &= down && self.popped > POPPED - EARLY;
            let early = self.meant[i] || self.held[i] < EARLY;
            if down && soaring && self.popped > 0. && early {
                self.air_keys.insert(key);
            }
        }
        for key in KEYS {
            let held = aloft && self.held_or_tapped(key);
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
        self.popped = (self.popped - dt).max(0.);
        let held = options.riding && self.held_or_tapped(Space);
        if held {
            // Pressed in the air it is a grab.
            self.crouched |= !options.aloft;
        } else if std::mem::take(&mut self.crouched) && options.riding {
            self.flick = FLICK;
            self.popped = POPPED;
            // The forecast of a long flight can come after the key is no longer
            // new. Settle here what it means, for as long as the lip may take.
            self.meant = self.held.map(|t| t > 0. && t < EARLY);
        }
    }

    fn axes_from(
        &mut self,
        pad: PadSnapshot,
        options: InputOptions,
        dt: f64,
    ) -> (InputFrame, DVec2) {
        let dead = options.deadzone;
        let stick = |x: f64| x.signum() * (x.abs() - dead).max(0.) / (1. - dead);
        let trigger = |x: f64| ((x - 0.05) / 0.95).clamp(0.0, 1.0);
        let left = DVec2::new(stick(pad.lx), stick(pad.ly));
        let right = DVec2::new(stick(pad.rx), stick(pad.ry));
        let looking = !options.riding || options.crash_look || pad.lb;
        let [look, body] = if looking {
            [right, DVec2::ZERO]
        } else {
            [DVec2::ZERO, right]
        };
        let advanced = options.riding && options.layout == SkiControls::Advanced;
        let triggers = [trigger(pad.lt), trigger(pad.rt)];
        let axes = if advanced {
            (self.advanced).map(options.aloft, left, body, triggers, pad.rb, looking, dt)
        } else {
            self.advanced = Advanced::default();
            advanced::classic(options.aloft, left, body, triggers)
        };
        let air = |key| if self.air_keys.contains(&key) { 1. } else { 0. };
        let k = |key| {
            let held = self.held_or_tapped(key) && !self.air_keys.contains(&key);
            if held { 1. } else { 0. }
        };
        let mut buttons = Buttons::default();
        if axes.slide {
            buttons = buttons.with(Buttons::SLIDE);
        }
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
        let look = look + DVec2::new(k(ArrowRight) - k(ArrowLeft), k(ArrowUp) - k(ArrowDown));
        let sensitivity = DVec2::new(
            if options.invert_look_x { -1. } else { 1. },
            if options.invert_look_y { -1. } else { 1. },
        ) * options.look_sensitivity;
        let rate = |v: DVec2| (v * sensitivity).clamp(-DVec2::ONE, DVec2::ONE);
        let look = if options.framing {
            // The stick is a rate. A drag already covers the whole frame,
            // so convert its displacement to a rate over the camera step.
            rate(look) + self.mouse_look * sensitivity * (0.15 / dt.clamp(0.001, 0.05))
        } else {
            rate(look + self.mouse_look)
        };
        let steer = axes.turn + k(KeyD) - k(KeyA);
        let (go, slow) = (axes.go, axes.brake + k(ShiftLeft) + k(ShiftRight));
        let frame = if options.riding {
            let (go, slow) = (go + k(KeyW), slow + k(KeyS));
            let ahead = axes.stance + air(KeyW) - air(KeyS);
            let up = air(ArrowUp) - air(ArrowDown);
            let aside = air(ArrowRight) - air(ArrowLeft);
            InputFrame::from_axes(steer, ahead, go, slow, buttons).with_body(
                axes.body.y + k(KeyE) - k(Space) + up + f64::from(self.flick > 0.),
                axes.body.x + aside,
            )
        } else {
            let ahead = left.y + k(KeyW) - k(KeyS);
            InputFrame::from_axes(steer, ahead, go + k(Space), slow, buttons)
        };
        (frame, look)
    }

    /// Polls both live skiing controls and edge-triggered UI/menu actions once per frame.
    pub fn poll_frame(
        &mut self,
        dt: f64,
        options: InputOptions,
    ) -> (InputFrame, DVec2, MenuActions) {
        let pad = self.poll_pad();
        self.live_frame(pad, dt, options)
    }

    // Identify a sideways push on the mapped axes before filtering them or
    // recording. Neutral frames must remain neutral for menus and takeovers.
    fn live_frame(
        &mut self,
        pad: PadSnapshot,
        dt: f64,
        options: InputOptions,
    ) -> (InputFrame, DVec2, MenuActions) {
        let mut pad = pad;
        let (hand, cycle) = self.hands.read(&mut pad, dt, options);
        let (mut ski, look, mut actions) = self.frame_with_pad(pad, dt, options);
        if options.riding && !actions.mountain_map {
            actions.camera_cycle |= cycle;
            // Keep the analog axes for pops, shifties and replays. An arrow
            // key in flight still selects a grab without a bumper.
            let arrows = [ArrowUp, ArrowDown, ArrowLeft, ArrowRight]
                .iter()
                .any(|key| self.air_keys.contains(key));
            if hand != Buttons::default() {
                ski.buttons = ski.buttons.with(hand);
            } else if !arrows && (ski.side != 0 || ski.body != 0) && (pad.rx != 0. || pad.ry != 0.)
            {
                ski.buttons = ski.buttons.with(Buttons::NO_GRAB);
            }
        }
        if options.riding {
            ski = ski.with_side_spin();
        }
        (ski, look, actions)
    }

    /// Snapshot shared by native, browser and scripted gamepad input.
    fn frame_with_pad(
        &mut self,
        pad: PadSnapshot,
        dt: f64,
        options: InputOptions,
    ) -> (InputFrame, DVec2, MenuActions) {
        let mut pad = self.centred(pad, dt, options.riding || options.framing);
        if !self.wait_for_release && self.photo_held.contains(&true) {
            self.release_camera_axes(&mut pad);
        }
        self.note_air_keys(options, dt);
        self.note_crouch(options, dt);
        let advanced = options.riding && options.layout == SkiControls::Advanced;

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
            self.held_or_tapped(Comma) || pad.dpad_left,
            self.held_or_tapped(Period) || pad.dpad_right,
        ];
        let held = self.nav.held;
        let nav = self.nav.update(raw_nav, dt.clamp(0.0, 0.1));
        let [up, down, left, right, earlier, later] = nav;

        let [older, newer] = self.trigger_edges(pad);
        let key_edge = |code: KeyCode| self.held_or_tapped(code) && !self.prev_keys.contains(&code);
        let south = pad_edge(pad.south, self.prev_pad.south);
        let stick_click = pad_edge(pad.right_click, self.prev_pad.right_click);
        let actions = MenuActions {
            up,
            down,
            left,
            right,
            nav_repeat: (0..4).any(|i| nav[i] && held[i]),
            confirm: key_edge(Enter) || key_edge(Space) || south,
            back: key_edge(Escape) || key_edge(Backspace) || pad_edge(pad.east, self.prev_pad.east),
            backspace: key_edge(Backspace),
            pause: key_edge(Escape) || pad_edge(pad.start, self.prev_pad.start),
            tab_prev: key_edge(KeyQ) || pad_edge(pad.lb, self.prev_pad.lb),
            code_group: i8::from(pad_edge(pad.rb, self.prev_pad.rb))
                - i8::from(pad_edge(pad.lb, self.prev_pad.lb)),
            tab_next: key_edge(KeyE) || pad_edge(pad.rb, self.prev_pad.rb),
            camera_cycle: key_edge(KeyC)
                || if advanced {
                    pad_edge(pad.dpad_up, self.prev_pad.dpad_up)
                } else {
                    pad_edge(pad.rb, self.prev_pad.rb)
                },
            look_behind: options.riding && (key_edge(KeyB) || stick_click),
            look_behind_held: options.riding && (self.held_or_tapped(KeyB) || pad.right_click),
            replay_view: key_edge(KeyC) || pad_edge(pad.dpad_up, self.prev_pad.dpad_up),
            photo: self.photo_input(pad, key_edge),
            frame_step: i8::from(later) - i8::from(earlier),
            action_x: key_edge(KeyX) || key_edge(KeyR) || pad_edge(pad.west, self.prev_pad.west),
            action_y: key_edge(KeyY) || key_edge(KeyP) || pad_edge(pad.north, self.prev_pad.north),
            outfit_prev: key_edge(BracketLeft) || older,
            outfit_next: key_edge(BracketRight) || newer,
            copy: key_edge(KeyC),
            paste: key_edge(KeyV),
            slow_mo: key_edge(KeyT) || pad_edge(pad.west, self.prev_pad.west),
            free_orbit: key_edge(KeyO) || pad_edge(pad.north, self.prev_pad.north),
            feedback: key_edge(KeyF) || pad_edge(pad.select, self.prev_pad.select),
            mountain_map: key_edge(KeyM)
                || pad_edge(pad.touchpad, self.prev_pad.touchpad)
                || pad_edge(pad.dpad_left, self.prev_pad.dpad_left),
            lift: key_edge(KeyL) || pad_edge(pad.dpad_right, self.prev_pad.dpad_right),
            map_run: i8::from(
                key_edge(ArrowDown) || pad_edge(pad.dpad_down, self.prev_pad.dpad_down),
            ) - i8::from(
                key_edge(ArrowUp) || pad_edge(pad.dpad_up, self.prev_pad.dpad_up),
            ),
            map_skier: key_edge(KeyN) || pad_edge(pad.left_click, self.prev_pad.left_click),
            map_start: key_edge(KeyG) || south,
            map_mark: stick_click,
            action_g: key_edge(KeyG) || stick_click,
            tuning_toggle: key_edge(F1),
            ab_swap: key_edge(F2),
        };

        // The opening click uses the map's own axes so held triggers and
        // sticks are disarmed until release in either layout.
        let options = if actions.mountain_map {
            InputOptions {
                riding: false,
                ..options
            }
        } else {
            options
        };
        let (frame, look) = self.axes_from(pad, options, dt);
        self.pressed.clear();
        self.prev_keys.clone_from(&self.keys);
        self.mouse_look = DVec2::ZERO;

        (frame, look, actions)
    }

    // An analog trigger hovering near half travel must not skip through outfits.
    fn trigger_edges(&mut self, pad: PadSnapshot) -> [bool; 2] {
        let values = [pad.lt, pad.rt];
        // A modal can suppress the entire pad for one or more frames.
        // Only the physical samples can release or latch a trigger during
        // that gap. Only unsuppressed input can fire a menu action.
        let raw = self
            .pads
            .iter()
            .find(|(id, _)| Some(*id) == self.active_pad)
            .map_or(pad, |(_, sample)| *sample);
        let travel = [raw.lt, raw.rt];
        let previous = [self.prev_pad.lt, self.prev_pad.rt];
        std::array::from_fn(|i| {
            let held = &mut self.trigger_held[i];
            let edge = !*held && values[i] >= 0.55 && previous[i] < 0.55;
            *held = travel[i] >= 0.55 || (*held && travel[i] > 0.25);
            edge
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use tests::test_controls;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    pub(crate) fn test_controls(keys: HashSet<KeyCode>) -> Controls {
        Controls {
            advanced: Advanced::default(),
            hands: hands::Hands::default(),
            keys,
            prev_keys: HashSet::new(),
            pressed: HashSet::new(),
            swallowed: HashSet::new(),
            prev_pad: PadSnapshot::default(),
            trigger_held: [false; 2],
            photo_held: [false; 4],
            nav: NavRepeat::default(),
            last_device: InputDevice::KeyboardMouse,
            air_keys: HashSet::new(),
            held: [0.; 2],
            meant: [false; 2],
            crouched: false,
            flick: 0.,
            popped: 0.,
            mouse_look: DVec2::ZERO,
            pads: Vec::new(),
            rest: Default::default(),
            parked: None,
            wait_for_release: false,
            pad: None,
            #[cfg(target_os = "windows")]
            touchpads: touchpad::Pads::default(),
            #[cfg(target_os = "macos")]
            mac: None,
            active_pad: None,
        }
    }

    #[test]
    fn only_sideways_requests_carry_the_spin_rule_on_tape() {
        for layout in [SkiControls::Classic, SkiControls::Advanced] {
            let mut c = test_controls(HashSet::new());
            c.last_device = InputDevice::Gamepad;
            let options = InputOptions {
                riding: true,
                layout,
                ..Default::default()
            };
            let blank = PadSnapshot::default();
            assert_eq!(
                c.live_frame(blank, 1. / 60., options).0,
                InputFrame::default()
            );
            for (pad, sideways) in [
                (PadSnapshot { lx: 1., ..blank }, true),
                (
                    PadSnapshot {
                        lx: 1.,
                        ly: 0.05,
                        ..blank
                    },
                    true,
                ),
                (PadSnapshot { ly: -1., ..blank }, false),
                (PadSnapshot { ly: 1., ..blank }, false),
                (
                    PadSnapshot {
                        lx: 0.72,
                        ly: -0.72,
                        ..blank
                    },
                    false,
                ),
                (
                    PadSnapshot {
                        lx: -0.72,
                        ly: 0.72,
                        ..blank
                    },
                    false,
                ),
            ] {
                let ski = c.live_frame(pad, 1. / 60., options).0;
                assert_eq!(ski.buttons.has(Buttons::SIDE_SPIN), sideways);
                assert_eq!(ski.mirrored().buttons, ski.buttons);
                let air = InputOptions {
                    aloft: true,
                    soaring: true,
                    ..options
                };
                let airborne = c.live_frame(pad, 1. / 60., air).0;
                assert_eq!(airborne.buttons.has(Buttons::SIDE_SPIN), sideways);
            }
        }
    }

    #[test]
    fn closing_a_name_editor_does_not_adjust_the_skier_underneath() {
        use crate::game::{
            GameSession, UiCommand,
            wardrobe::{Dress, Tab},
        };
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.apply_command(UiCommand::OpenWardrobe);
        game.apply_command(UiCommand::Dress(Dress::Tab(Tab::Body)));
        game.apply_command(UiCommand::Dress(Dress::Focus(1)));
        let dt = 1. / 60.;
        for (stick, save) in [(false, false), (true, true)] {
            let mut controls = test_controls(HashSet::new());
            let before = game.settings.look.body.places()[0];
            game.apply_command(UiCommand::Dress(Dress::Name));
            let ctx = egui::Context::default();
            for frame in 0..70 {
                let right = frame != 68;
                let raw = PadSnapshot {
                    dpad_right: right && !stick,
                    lx: f64::from(right && stick),
                    east: !save && frame == 25,
                    north: save && frame == 25,
                    ..Default::default()
                };
                let pad = controls.select_pad(&[(0, raw)]);
                let (input, look, actions) =
                    controls.frame_with_pad(pad, dt, InputOptions::default());
                if game.name_editor.is_some() {
                    game.name_input(actions);
                    crate::ui::screens::painted(&ctx, &mut game, egui::vec2(800., 450.), vec![]);
                    if game.name_editor.is_none() {
                        controls.disarm_after_name();
                    }
                } else {
                    game.step_frame(dt, input, look, actions);
                }
                assert_eq!(game.name_editor.is_some(), frame < 25);
                assert_eq!(
                    game.settings.look.body.places()[0],
                    before + i8::from(frame == 69),
                    "frame {frame}, stick {stick}"
                );
            }
        }
    }

    #[test]
    fn held_navigation_cannot_arm_a_pause_exit() {
        use crate::game::{Confirm, GameSession, Screen, UiCommand};
        for keyboard in [true, false] {
            let mut game = GameSession::new_sync(Default::default(), false).unwrap();
            game.apply_command(UiCommand::DropTestHill);
            game.apply_command(UiCommand::Pause);
            let mut controls = test_controls(HashSet::new());
            let mut step = |game: &mut GameSession, up, select| {
                let mut pad = PadSnapshot::default();
                if keyboard {
                    controls.key_event(ArrowUp, up);
                    controls.key_event(Enter, select);
                } else {
                    pad.dpad_up = up;
                    pad.south = select;
                }
                let pad = controls.select_pad(&[(1, pad)]);
                let (input, look, actions) = controls.frame_with_pad(pad, 0.1, Default::default());
                game.step_frame(0.1, input, look, actions);
            };
            for exit in [Confirm::Quit, Confirm::Leave] {
                step(&mut game, true, false);
                let row = game.menus.pause_focus;
                for _ in 0..8 {
                    step(&mut game, true, true);
                    assert_eq!((game.confirm, game.menus.confirm_choice), (Some(exit), 0));
                }
                step(&mut game, false, false);
                step(&mut game, false, true);
                step(&mut game, false, false);
                assert!(game.confirm.is_none() && !game.quit_requested);
                assert_eq!((game.screen, game.menus.pause_focus), (Screen::Pause, row));
            }
        }
    }

    #[test]
    fn back_from_afterglow_swallows_held_buttons_and_does_not_open_quit() {
        use crate::game::{GameSession, Screen, UiCommand};
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut rhythm = crate::rhythm::Rhythm::default();
        let focus = game.menus.title_focus;
        for keyboard in [false, true] {
            let mut controls = test_controls(HashSet::new());
            game.apply_command(UiCommand::OpenAfterglow);
            let dt = 1. / 60.;
            if keyboard {
                controls.key_event(KeyCode::Escape, true);
                controls.key_event(KeyCode::Enter, true);
            }
            let held = PadSnapshot {
                east: !keyboard,
                south: !keyboard,
                select: !keyboard,
                ..Default::default()
            };
            for frame in 0..4 {
                let pad = controls.select_pad(&[(0, held)]);
                let (input, look, mut actions) =
                    controls.frame_with_pad(pad, dt, InputOptions::default());
                if frame == 0 {
                    assert!(actions.confirm && actions.back);
                    rhythm.picker_input(&mut game, std::mem::take(&mut actions));
                    controls.disarm_after_modal();
                }
                assert!(!actions.confirm && !actions.back && !actions.feedback);
                game.step_frame(dt, input, look, actions);
                assert!(!game.afterglow_open && game.confirm.is_none());
                assert_eq!(
                    (game.screen, game.menus.title_focus),
                    (Screen::Title, focus)
                );
            }
        }
    }

    #[test]
    fn title_track_shortcuts_are_single_edges_without_menu_navigation() {
        use crate::game::{GameSession, Screen};
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        let focus = game.menus.title_focus;
        for (key, lt, rt) in [(BracketLeft, 1., 0.), (BracketRight, 0., 1.)] {
            for keyboard in [true, false] {
                let mut controls = test_controls(HashSet::new());
                let mut pad = PadSnapshot::default();
                if keyboard {
                    controls.key_event(key, true);
                } else {
                    pad.lt = lt;
                    pad.rt = rt;
                }
                for frame in 0..40 {
                    let pad = controls.select_pad(&[(0, pad)]);
                    let (input, look, a) =
                        controls.frame_with_pad(pad, 1. / 60., InputOptions::default());
                    assert_eq!(
                        [a.outfit_prev, a.outfit_next],
                        [frame == 0 && lt > 0., frame == 0 && rt > 0.]
                    );
                    assert!(!a.confirm && !a.slow_mo && !a.tab_prev && !a.tab_next);
                    game.step_frame(1. / 60., input, look, a);
                    assert_eq!(
                        (game.screen, game.menus.title_focus),
                        (Screen::Title, focus)
                    );
                }
            }
        }
    }

    #[test]
    fn held_triggers_do_not_rearm_when_a_modal_closes() {
        let mut controls = test_controls(HashSet::new());
        let poll = |controls: &mut Controls, value| {
            let pad = controls.select_pad(&[(
                0,
                PadSnapshot {
                    lt: value,
                    rt: value,
                    ..Default::default()
                },
            )]);
            let (_, _, actions) = controls.frame_with_pad(pad, 1. / 60., InputOptions::default());
            [actions.outfit_prev, actions.outfit_next]
        };
        assert_eq!(poll(&mut controls, 1.), [true; 2]);
        for samples in [
            [1., 1., 0.4, 0.8],
            [1., 0.4, 0.4, 0.8],
            [0.4, 0.4, 0.4, 0.8],
        ] {
            controls.disarm_after_modal();
            for value in samples {
                assert_eq!(poll(&mut controls, value), [false; 2], "{samples:?}");
            }
            assert_eq!(poll(&mut controls, 0.25), [false; 2]);
            assert_eq!(poll(&mut controls, 0.55), [true; 2]);
        }
    }

    #[test]
    fn map_menu_button_closes_without_abandoning_the_run() {
        use crate::game::{GameSession, Screen, UiCommand};
        let mut game = GameSession::new_sync(Default::default(), true).unwrap();
        game.drop_in_sync().unwrap();
        let index = game.settings.run.drop_index;
        let spawn = game.ride.start();
        game.apply_command(UiCommand::EnterMountainMap);
        game.apply_command(UiCommand::MapRun(index + 1));
        let mut controls = test_controls(HashSet::new());
        let pad = PadSnapshot {
            start: true,
            ..Default::default()
        };
        let (input, look, actions) =
            controls.frame_with_pad(pad, 1. / 60., InputOptions::default());
        game.step_frame(1. / 60., input, look, actions);
        assert_ne!(game.screen, Screen::MountainMap);
        assert_eq!(game.settings.run.drop_index, index);
        assert_eq!(game.ride.start(), spawn);
    }

    #[test]
    fn map_skier_is_a_separate_edge_from_routes_and_travel() {
        for keyboard in [false, true] {
            let mut controls = test_controls(HashSet::new());
            for (down, edge) in [(true, true), (true, false), (false, false), (true, true)] {
                if keyboard {
                    controls.key_event(KeyN, down);
                }
                let pad = PadSnapshot {
                    left_click: !keyboard && down,
                    ..Default::default()
                };
                let pad = controls.select_pad(&[(1, pad)]);
                let (_, _, a) = controls.frame_with_pad(pad, 1. / 60., InputOptions::default());
                assert_eq!(a.map_skier, edge);
                assert!(!a.map_start && !a.confirm && !a.camera_cycle && a.map_run == 0);
            }
        }
    }

    #[test]
    fn map_start_requires_a_fresh_press_and_does_not_repeat_on_snow() {
        use crate::game::{GameSession, Screen, UiCommand};
        let mut game = GameSession::new_sync(Default::default(), true).unwrap();
        game.drop_in_sync().unwrap();
        for pad in [false, true] {
            let mut controls = test_controls(HashSet::new());
            game.apply_command(UiCommand::EnterMountainMap);
            let mut press = |key, button| {
                let had_mark = game.map.on_mark();
                if !pad {
                    controls.key_event(key, true);
                }
                for held in [true, true, false] {
                    if !held && !pad {
                        controls.key_event(key, false);
                    }
                    let state = if pad && held {
                        button
                    } else {
                        PadSnapshot::default()
                    };
                    let state = controls.select_pad(&[(1, state)]);
                    let options = InputOptions {
                        riding: game.wants_active_haptics(),
                        ..Default::default()
                    };
                    let (input, look, actions) = controls.frame_with_pad(state, 1. / 60., options);
                    assert!(!actions.look_behind);
                    game.step_frame(1. / 60., input, look, actions);
                    if key == Enter {
                        assert_eq!(game.screen, Screen::MountainMap);
                        assert_eq!(game.map.on_mark(), !had_mark, "pad {pad}, held {held}");
                        assert_eq!(game.map.zoom, 1.);
                    }
                    if options.riding {
                        let ahead = game.last_snapshot.pelvis.forward();
                        assert!(game.view().direction.dot(ahead) > 0.);
                    }
                }
            };
            press(
                ArrowDown,
                PadSnapshot {
                    dpad_down: true,
                    ..Default::default()
                },
            );
            // Hold across frames to leave a mark, then click again to clear it.
            let stick = PadSnapshot {
                right_click: true,
                ..Default::default()
            };
            press(Enter, stick);
            press(Enter, stick);
            press(
                KeyG,
                PadSnapshot {
                    south: true,
                    ..Default::default()
                },
            );
            assert_eq!(game.screen, Screen::Skiing);
            assert_eq!(game.settings.run.drop_index, if pad { 2 } else { 1 });
        }
    }

    #[test]
    fn map_takes_one_click_and_create_stays_feedback() {
        let mut controls = test_controls(HashSet::new());
        let mut poll = |pad| {
            let selected = controls.select_pad(&[
                (
                    0,
                    PadSnapshot {
                        lx: 0.6,
                        ..Default::default()
                    },
                ),
                (5, pad),
            ]);
            controls
                .frame_with_pad(selected, 1. / 60., InputOptions::default())
                .2
        };
        for pad in [
            PadSnapshot {
                touchpad: true,
                ..Default::default()
            },
            PadSnapshot {
                dpad_left: true,
                ..Default::default()
            },
        ] {
            let a = poll(pad);
            assert!(a.mountain_map && !a.feedback && !a.pause);
            for _ in 0..60 {
                assert!(!poll(pad).mountain_map);
            }
            poll(PadSnapshot::default());
        }
        let a = poll(PadSnapshot {
            select: true,
            ..Default::default()
        });
        assert!(a.feedback && !a.mountain_map);
        controls.key_event(KeyM, true);
        controls.key_event(KeyM, false);
        let mut frame = || {
            controls
                .frame_with_pad(PadSnapshot::default(), 1. / 60., InputOptions::default())
                .2
        };
        assert!(frame().mountain_map);
        assert!(!frame().mountain_map);
    }

    #[test]
    fn lift_is_one_press_per_ride() {
        for keyboard in [true, false] {
            let mut c = test_controls(HashSet::new());
            for _ in 0..2 {
                for frame in 0..35 {
                    let held = frame < 30;
                    if keyboard {
                        c.key_event(KeyL, held);
                    }
                    let pad = PadSnapshot {
                        dpad_right: !keyboard && held,
                        ..Default::default()
                    };
                    let pad = c.select_pad(&[(5, pad)]);
                    let a = c.frame_with_pad(pad, 1. / 60., InputOptions::default()).2;
                    assert_eq!(a.lift, frame == 0);
                    assert!(!a.mountain_map);
                }
            }
        }
    }

    #[test]
    fn a_raw_touchpad_click_opens_the_map_when_standard_buttons_stay_up() {
        let mut c = test_controls(HashSet::new());
        for (code, opens) in [
            (14, false),
            (13, true),
            (13, false),
            (12, false),
            (13, true),
        ] {
            let mut raw = [false; 15];
            raw[code] = true;
            let index = sony_click(Some(0x054c), Some(0x0ce6)).unwrap();
            let snap = PadSnapshot {
                touchpad: raw[index],
                ..Default::default()
            };
            let selected = c.select_pad(&[(1, snap)]);
            let nav = c
                .frame_with_pad(selected, 1. / 240., InputOptions::default())
                .2;
            assert_eq!(nav.mountain_map, opens);
        }
    }

    #[test]
    fn windows_map_matches_only_the_sony_click() {
        for id in [0x05c4, 0x09cc, 0x0ba0, 0x0ce6, 0x0df2] {
            let click = |code| windows_touchpad(Some(0x054c), Some(id), code);
            assert!(click(13));
            assert!(!click(8) && !click(9) && !click(12) && !click(14) && !click(0x1000d));
        }
        assert!(!windows_touchpad(Some(0x054c), Some(0x0e5f), 13));
        assert!(!windows_touchpad(Some(0x045e), Some(0x0ce6), 13));
        assert!(!windows_touchpad(None, None, 13));
    }

    #[test]
    fn pause_pin_shortcut_only_fires_on_a_fresh_press_even_across_resume() {
        use crate::game::{GameSession, Screen, UiCommand};
        for key in [Some(KeyP), Some(KeyY), None] {
            let mut game = GameSession::new_sync(Default::default(), false).unwrap();
            game.apply_command(UiCommand::DropTestHill);
            let mut controls = test_controls(HashSet::new());
            let mut step = |game: &mut GameSession, held: bool| {
                let mut pad = PadSnapshot::default();
                if let Some(key) = key {
                    controls.key_event(key, held);
                } else {
                    pad.north = held;
                }
                let dt = 1. / 60.;
                let pad = controls.select_pad(&[(1, pad)]);
                let (input, look, actions) =
                    controls.frame_with_pad(pad, dt, InputOptions::default());
                game.step_frame(dt, input, look, actions);
                assert_eq!(
                    controls.last_device() == InputDevice::KeyboardMouse,
                    key.is_some()
                );
            };
            step(&mut game, true);
            let pin = game.ride.pin().unwrap();
            game.apply_command(UiCommand::Pause);
            step(&mut game, true);
            assert_eq!(game.ride.pin(), Some(pin));
            step(&mut game, false);
            step(&mut game, true);
            step(&mut game, true);
            assert_eq!(game.ride.pin(), None);
            assert_eq!((game.screen, game.menus.pause_focus), (Screen::Pause, 0));
            step(&mut game, false);
            step(&mut game, true);
            assert_eq!(game.ride.pin(), Some(pin));
            step(&mut game, false);
            step(&mut game, true);
            game.apply_command(UiCommand::Resume);
            step(&mut game, true);
            assert_eq!(game.ride.pin(), None);
            step(&mut game, false);
            step(&mut game, true);
            assert!(game.ride.pin().is_some());
        }
    }

    #[test]
    fn keyboard_and_gamepad_choose_a_run_without_a_held_press_dropping_in() {
        exercise_picker(crate::settings::TEST_HILL);
    }

    #[test]
    #[ignore = "loads the mountain and bakes weather for both input devices"]
    fn keyboard_and_gamepad_choose_a_line_on_the_mountain() {
        exercise_picker(firn_world::HOME);
    }

    fn exercise_picker(place: &str) {
        use crate::{
            game::{GameSession, Guide, OverviewTab, Screen, UiCommand, wardrobe::Tab},
            settings::UserSettings,
        };
        for device in [InputDevice::Gamepad, InputDevice::KeyboardMouse] {
            let mut controls = test_controls(HashSet::new());
            let mut settings = UserSettings::default();
            settings.choose_place(place);
            let mut game = GameSession::new_sync(settings, false).unwrap();
            let mut press = |game: &mut GameSession, key| {
                let mut pad = PadSnapshot::default();
                if device == InputDevice::KeyboardMouse {
                    controls.key_event(key, true);
                } else {
                    match key {
                        ArrowDown => pad.dpad_down = true,
                        ArrowRight => pad.dpad_right = true,
                        ArrowLeft => pad.dpad_left = true,
                        ArrowUp => pad.ly = 1.,
                        Enter if game.screen == Screen::MountainMap && !game.choosing_run() => {
                            pad.right_click = true
                        }
                        Enter => pad.south = true,
                        Escape => pad.east = true,
                        KeyE => pad.rb = true,
                        KeyQ => pad.lb = true,
                        KeyX | KeyT => pad.west = true,
                        KeyY | KeyO => pad.north = true,
                        KeyC => pad.dpad_up = true,
                        KeyM => pad.touchpad = true,
                        BracketRight | Space => pad.rt = 1.,
                        _ => unreachable!(),
                    }
                }
                // Hold across screen changes, then release. A new screen must
                // not hear another button edge from that same press.
                for (index, snapshot) in [pad, pad, PadSnapshot::default()].into_iter().enumerate()
                {
                    if index == 2 && device == InputDevice::KeyboardMouse {
                        controls.key_event(key, false);
                    }
                    let dt = 1. / 60.;
                    let selected = controls.select_pad(&[(1, snapshot)]);
                    let (input, look, actions) =
                        controls.frame_with_pad(selected, dt, InputOptions::default());
                    game.step_frame(dt, input, look, actions);
                    assert_eq!(controls.last_device(), device);
                }
            };
            assert_eq!(
                game.title_items()[game.menus.title_focus].command,
                UiCommand::DropIn
            );
            let map_pos = game
                .title_items()
                .iter()
                .position(|i| i.command == UiCommand::EnterMountainMap)
                .unwrap();
            for _ in 0..map_pos {
                press(&mut game, ArrowDown);
            }
            press(&mut game, Enter);
            assert_eq!(game.screen, Screen::MountainMap);
            let initial_run = game.map.selected;
            press(&mut game, ArrowDown);
            assert_ne!(initial_run, game.map.selected);
            press(&mut game, KeyX);
            if place != crate::settings::TEST_HILL {
                crate::capture::menus::wait_for_place(&mut game).unwrap();
            }
            assert_eq!(game.screen, Screen::Overview);
            let choice = game.settings.run.drop_index;
            assert_eq!(game.menus.overview_tab, OverviewTab::Conditions);
            while game.settings.run.weather_index < game.custom_weather_index() {
                let previous = game.settings.run.weather_index;
                press(&mut game, ArrowDown);
                assert_eq!(game.settings.run.weather_index, previous + 1);
            }
            press(&mut game, ArrowDown);
            let seed = game.settings.run.custom_weather.seed;
            press(&mut game, ArrowRight);
            assert_eq!(game.settings.run.custom_weather.seed, seed.wrapping_add(1));
            press(&mut game, KeyE);
            assert_eq!(game.menus.overview_tab, OverviewTab::GearAndLight);
            let light = game.settings.run.time_of_day;
            let ski = game.settings.ski;
            let kit = game.settings.look;
            press(&mut game, ArrowDown);
            assert_eq!(game.menus.gear_row, crate::game::GearRow::Poles);
            press(&mut game, ArrowRight);
            assert_ne!(game.settings.look, kit);
            assert_eq!(game.settings.ski, ski);
            press(&mut game, ArrowLeft);
            assert_eq!(game.settings.look, kit);
            press(&mut game, BracketRight);
            assert_eq!(game.wardrobe.as_ref().unwrap().tab, Tab::POLES);
            press(&mut game, ArrowLeft);
            assert!(!game.settings.look.has_poles());
            press(&mut game, KeyY);
            assert_eq!(game.settings.look, kit);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Overview);
            assert_eq!(game.menus.gear_row, crate::game::GearRow::Poles);
            press(&mut game, ArrowDown);
            assert_eq!(
                game.settings.run.time_of_day, light,
                "changing rows keeps the light"
            );
            press(&mut game, ArrowRight);
            assert_ne!(game.settings.run.time_of_day, light);
            assert_eq!(game.settings.ski, ski);
            let next_light = game.settings.run.time_of_day;
            press(&mut game, ArrowUp);
            assert_eq!(game.menus.gear_row, crate::game::GearRow::Poles);
            press(&mut game, ArrowUp);
            press(&mut game, ArrowLeft);
            assert_ne!(game.settings.ski, ski);
            assert_eq!(game.settings.run.time_of_day, next_light);
            press(&mut game, ArrowRight);
            assert_eq!(game.settings.ski, ski);
            press(&mut game, KeyQ);
            press(&mut game, KeyX);
            assert!(matches!(game.screen, Screen::Settings { .. }));
            press(&mut game, ArrowDown);
            let row = game.menus.options_focus;
            press(&mut game, KeyX);
            assert!(game.confirm.is_some());
            assert_eq!(game.menus.confirm_choice, 0);
            press(&mut game, Enter);
            assert!(game.confirm.is_none());
            assert_eq!(game.menus.options_focus, row);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Overview);
            assert_eq!(game.settings.run.drop_index, choice);
            assert_eq!(game.menus.overview_tab, OverviewTab::Conditions);
            press(&mut game, KeyQ);
            press(&mut game, KeyY);
            assert!(game.scout_from_overview);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Overview);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::MountainMap);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Title);
            assert_eq!(game.menus.title_focus, map_pos);
            game.apply_command(UiCommand::OpenControls);
            assert_eq!(game.menus.guide, Guide::Basics);
            press(&mut game, ArrowRight);
            assert_eq!(game.menus.guide, Guide::Skiing);
            press(&mut game, KeyE);
            assert_eq!(game.menus.guide, Guide::Tricks);
            press(&mut game, ArrowLeft);
            assert_eq!(game.menus.guide, Guide::Skiing);
            press(&mut game, KeyQ);
            press(&mut game, KeyQ);
            assert_eq!(game.menus.guide, Guide::Camera);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Title);
            check_together(&mut game, &mut press);
            game.apply_command(UiCommand::OpenWardrobe);
            let original = game.settings.look;
            check_wardrobe(&mut game, &mut press);
            assert_eq!(game.settings.look, original);
            press(&mut game, KeyE);
            assert_eq!(game.wardrobe.as_ref().unwrap().tab, Tab::Body);
            press(&mut game, KeyX);
            assert_ne!(game.settings.look, original);
            press(&mut game, KeyY);
            assert_eq!(game.settings.look, original);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Title);
            for _ in 0..map_pos {
                press(&mut game, ArrowUp);
            }
            press(&mut game, Enter);
            crate::capture::menus::wait_for_place(&mut game).unwrap();
            assert_eq!(game.screen, Screen::Skiing);
            assert_eq!(game.ride.place(), game.settings.run.place);
            assert_eq!(game.settings.run.drop_index, choice);
            check_playback(&mut game, &mut press);
            check_map(&mut game, &mut press);
            game.focus_lost();
            press(&mut game, ArrowDown);
            press(&mut game, ArrowDown);
            let tick = game.last_snapshot.tick;
            let setup = game.setup_summary();
            press(&mut game, Enter);
            assert_eq!(game.screen, Screen::Overview);
            press(&mut game, KeyE);
            press(&mut game, ArrowRight);
            assert_ne!(game.setup_summary(), setup);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Pause);
            assert_eq!(game.last_snapshot.tick, tick);
            assert_eq!(game.setup_summary(), setup);
            assert_eq!(
                game.pause_items()[game.menus.pause_focus].command,
                UiCommand::GoOverview
            );
            press(&mut game, ArrowDown);
            press(&mut game, Enter);
            assert_eq!(game.screen, Screen::MountainMap);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Pause);
            assert_eq!(
                game.pause_items()[game.menus.pause_focus].command,
                UiCommand::EnterMountainMap
            );
            let tick = game.last_snapshot.tick;
            for _ in 0..4 {
                press(&mut game, ArrowDown);
            }
            assert_eq!(
                game.pause_items()[game.menus.pause_focus].command,
                UiCommand::OpenControls
            );
            press(&mut game, Enter);
            assert!(matches!(game.screen, Screen::Controls { .. }));
            assert_eq!(game.menus.guide, Guide::Basics);
            press(&mut game, KeyE);
            assert_eq!(game.menus.guide, Guide::Skiing);
            press(&mut game, Escape);
            assert_eq!(game.screen, Screen::Pause);
            assert_eq!(
                game.pause_items()[game.menus.pause_focus].command,
                UiCommand::OpenControls
            );
            assert_eq!(game.last_snapshot.tick, tick);
            check_settings_path(&mut game, press, device);
        }
    }

    fn check_together(
        game: &mut crate::game::GameSession,
        press: &mut impl FnMut(&mut crate::game::GameSession, KeyCode),
    ) {
        use crate::game::{
            Screen, UiCommand,
            lobby::{Action, JOIN},
        };
        game.apply_command(UiCommand::OpenTogether);
        let chosen =
            |game: &crate::game::GameSession| game.friends_menu()[game.lobby.focus].command.clone();
        assert_eq!(chosen(game), UiCommand::Together(Action::CreateAndCopy));
        press(game, ArrowDown);
        assert_eq!(chosen(game), UiCommand::Together(Action::InternetJoin));
        press(game, ArrowDown);
        press(game, Enter);
        assert_eq!(chosen(game), UiCommand::Together(Action::Host));
        press(game, ArrowDown);
        assert_eq!(chosen(game), UiCommand::Together(Action::Address));
        press(game, Enter);
        assert!(game.lobby.entering && game.lobby.address.is_empty());
        press(game, ArrowRight);
        press(game, Enter);
        assert_eq!(game.lobby.address, "2");
        press(game, KeyX);
        assert!(game.lobby.address.is_empty());
        press(game, ArrowUp);
        assert_eq!(game.lobby.focus, JOIN);
        press(game, Enter);
        assert!(game.lobby.error.is_some());
        assert!(!game.lobby.update(&mut None, |_| unreachable!()));
        press(game, Escape);
        assert_eq!(chosen(game), UiCommand::Together(Action::Address));
        assert!(!game.lobby.entering);
        press(game, Escape);
        assert_eq!(chosen(game), UiCommand::Together(Action::Network));
        press(game, Escape);
        assert_eq!(game.screen, Screen::Title);
    }

    fn check_wardrobe(
        game: &mut crate::game::GameSession,
        press: &mut impl FnMut(&mut crate::game::GameSession, KeyCode),
    ) {
        use crate::{
            character::look::Part,
            game::wardrobe::{FacePage, Feature, Row, Tab},
        };
        let focus = |g: &crate::game::GameSession| {
            let room = g.wardrobe.as_ref().unwrap();
            (room.tab, room.tab.rows()[room.row])
        };
        press(game, ArrowUp);
        assert_eq!(focus(game), (Tab::Looks, Row::Share));
        press(game, Enter);
        assert_eq!(focus(game), (Tab::Share, Row::Copy));
        press(game, ArrowRight);
        assert_eq!(focus(game), (Tab::Share, Row::Paste));
        press(game, Escape);
        assert_eq!(focus(game), (Tab::Looks, Row::Share));
        press(game, KeyE);
        assert_eq!(focus(game), (Tab::Body, Row::Piece));
        press(game, KeyE);
        assert_eq!(focus(game), (Tab::Sculpt(FacePage::Shape), Row::Piece));
        let before_roll = game.settings.look;
        press(game, KeyX);
        assert_ne!(game.settings.look.features(), before_roll.features());
        press(game, KeyY);
        assert_eq!(game.settings.look, before_roll);
        press(game, ArrowRight);
        assert_eq!(focus(game), (Tab::Sculpt(FacePage::Jaw), Row::Piece));
        press(game, ArrowRight);
        assert_eq!(focus(game), (Tab::Sculpt(FacePage::Brows), Row::Piece));
        press(game, ArrowRight);
        press(game, Enter);
        assert_eq!(
            focus(game),
            (Tab::Sculpt(FacePage::Eyes), Row::Sculpt(Feature::Spacing))
        );
        let original = game.settings.look;
        press(game, ArrowRight);
        assert_eq!(
            game.settings.look.sculpt.place(Feature::Spacing as usize),
            Some(1)
        );
        press(game, Enter);
        assert!(game.wardrobe.as_ref().unwrap().side_on());
        press(game, KeyX);
        assert_eq!(game.settings.look, original);
        press(game, KeyY);
        assert_eq!(
            game.settings.look.sculpt.place(Feature::Spacing as usize),
            Some(1)
        );
        press(game, KeyY);
        assert_eq!(game.settings.look, original);
        press(game, KeyE);
        assert_eq!(focus(game), (Tab::Part(Part::Jacket), Row::Piece));
        press(game, ArrowRight);
        assert_eq!(focus(game), (Tab::Part(Part::Trousers), Row::Piece));
        press(game, Enter);
        assert_eq!(focus(game), (Tab::Part(Part::Trousers), Row::Style));
        press(game, KeyE);
        assert_eq!(focus(game), (Tab::Part(Part::Skis), Row::Piece));
        press(game, KeyQ);
        assert_eq!(focus(game), (Tab::Part(Part::Trousers), Row::Piece));
        press(game, KeyQ);
        assert_eq!(focus(game), (Tab::Sculpt(FacePage::Eyes), Row::Piece));
        press(game, KeyQ);
        press(game, KeyQ);
        assert_eq!(focus(game).0, Tab::Looks);
    }

    fn check_map(
        game: &mut crate::game::GameSession,
        press: &mut impl FnMut(&mut crate::game::GameSession, KeyCode),
    ) {
        use crate::game::Screen;
        press(game, KeyM);
        assert_eq!(game.screen, Screen::MountainMap);
        let drop = game.settings.run.drop_index;
        let tick = game.ride.snapshot().tick;
        let next = (game.map.selected + 1) % game.mapped_place().lines.len();
        press(game, ArrowDown);
        assert_eq!(game.map.preview_run(), next);
        press(game, Enter);
        assert!(game.map.on_mark());
        assert_eq!(game.map.zoom, 1., "holding Mark also zoomed the map");
        press(game, Enter);
        assert!(game.map.waypoint.is_none());
        let overlay = game.overlay;
        press(game, KeyY);
        assert_eq!(game.overlay, overlay.cycle());
        press(game, KeyQ);
        assert!(game.map.zoom > 1.);
        press(game, KeyQ);
        assert_eq!(game.map.zoom, 1.);
        press(game, Space);
        assert!(game.map.zoom > 1. && game.map.waypoint.is_none());
        assert_eq!(game.settings.run.drop_index, drop);
        assert_eq!(game.ride.snapshot().tick, tick);
        press(game, KeyM);
        assert_eq!(game.screen, Screen::Skiing);
    }

    fn check_playback(
        game: &mut crate::game::GameSession,
        press: &mut impl FnMut(&mut crate::game::GameSession, KeyCode),
    ) {
        use crate::game::{Screen, UiCommand};
        let idle = |g: &mut crate::game::GameSession, frames| {
            for _ in 0..frames {
                g.step_frame(
                    1. / 60.,
                    Default::default(),
                    DVec2::ZERO,
                    Default::default(),
                );
            }
        };
        idle(game, 110);
        let tick = game.ride.snapshot().tick;
        game.apply_command(UiCommand::EnterReplay);
        idle(game, 170);
        assert_eq!(game.replay.playback.opacity(false), 0.);
        press(game, Enter);
        assert!(game.replay.player.as_ref().unwrap().is_paused());
        assert_eq!(game.replay.playback.opacity(false), 1.);
        let at = game.replay.player.as_ref().unwrap().replay_time();
        press(game, ArrowLeft);
        assert!(game.replay.player.as_ref().unwrap().replay_time() < at);
        press(game, KeyT);
        assert!(game.replay.player.as_ref().unwrap().manual_slow_motion());
        press(game, KeyO);
        assert!(game.replay.player.as_ref().unwrap().is_free_orbit());
        let eye = game.last_view.eye;
        // The button is still held on the frame after pausing. It sends
        // a pole push as it would on skis but no second confirm edge.
        game.step_frame(
            1. / 60.,
            InputFrame {
                buttons: Buttons::POLE_PUSH,
                ..Default::default()
            },
            DVec2::ZERO,
            Default::default(),
        );
        assert_eq!(
            game.last_view.eye, eye,
            "holding Pause moved the orbit camera"
        );
        press(game, KeyC);
        assert!(!game.replay.player.as_ref().unwrap().is_free_orbit());
        assert!(game.replay.camera.is_some());
        assert_eq!(game.ride.snapshot().tick, tick);
        press(game, Escape);
        assert_eq!(game.screen, Screen::Skiing);
    }

    fn check_settings_path(
        game: &mut crate::game::GameSession,
        mut press: impl FnMut(&mut crate::game::GameSession, KeyCode),
        device: InputDevice,
    ) {
        use crate::{
            camera::Mode,
            game::{Screen, UiCommand},
            options::{OptionId, OptionsTab},
            settings::{CameraPreset, GraphicsTier, Resolution},
        };
        let tick = game.last_snapshot.tick;
        let focused = |game: &crate::game::GameSession| {
            game.menus.options_tab.options()[game.menus.options_focus]
        };
        press(game, ArrowDown);
        assert_eq!(
            game.pause_items()[game.menus.pause_focus].command,
            UiCommand::OpenSettings
        );
        press(game, Enter);
        assert_eq!(game.menus.options_tab, OptionsTab::Interface);
        press(game, KeyE);
        press(game, KeyY);
        assert!(matches!(game.screen, Screen::Controls { .. }));
        assert_eq!(game.menus.guide, crate::game::Guide::Skiing);
        press(game, Escape);
        assert_eq!(game.menus.options_tab, OptionsTab::Controls);
        press(game, KeyE);
        assert_eq!(focused(game), OptionId::Camera);
        press(game, KeyY);
        assert!(game.settings_preview);
        let eye = game.view().eye;
        press(game, ArrowRight);
        press(game, ArrowRight);
        assert_eq!(game.settings.view.camera, CameraPreset::First);
        assert_ne!(game.view().eye, eye);
        press(game, ArrowDown);
        press(game, ArrowRight);
        assert_eq!(game.settings.view.fov, 58.);
        press(game, Escape);
        assert!(!game.settings_preview);
        assert_eq!(focused(game), OptionId::FieldOfView);
        press(game, ArrowDown);
        press(game, ArrowDown);
        press(game, Enter);
        assert!(game.settings.ui.reduced_motion);
        press(game, ArrowDown);
        assert_eq!(focused(game), OptionId::Camera);
        press(game, KeyE);
        assert_eq!(game.menus.options_tab, OptionsTab::Display);
        press(game, ArrowUp);
        assert_eq!(focused(game), OptionId::ShowFps);
        #[cfg(not(target_arch = "wasm32"))]
        {
            press(game, ArrowRight);
            assert!(game.settings.ui.show_fps && game.settings.ui.fps_only);
            press(game, ArrowRight);
            assert!(game.settings.ui.show_fps && !game.settings.ui.fps_only);
            press(game, Enter);
            assert!(!game.settings.ui.show_fps);
            press(game, ArrowUp);
            assert_eq!(focused(game), OptionId::BuildLabel);
            press(game, Enter);
            assert!(game.settings.ui.build_label_menus_only);
            press(game, Enter);
            assert!(!game.settings.ui.build_label_menus_only);
        }
        press(game, ArrowUp);
        assert_eq!(focused(game), OptionId::Resolution);
        for scale in [1., 0.99, 0.98, 0.97] {
            press(game, ArrowLeft);
            assert_eq!(game.render_cfg.scale, scale);
            assert!(!game.render_cfg.dynamic);
        }
        press(game, KeyX);
        press(game, ArrowRight);
        press(game, Enter);
        assert_eq!(game.settings.picture.resolution, Resolution::Automatic);
        assert!(game.render_cfg.dynamic && game.settings.ui.reduced_motion);
        press(game, KeyE);
        press(game, ArrowLeft);
        press(game, ArrowLeft);
        assert_eq!(game.settings.picture.tier, GraphicsTier::Low);
        press(game, ArrowDown);
        assert_eq!(focused(game), OptionId::Particles);
        press(game, ArrowLeft);
        assert_eq!(game.render_cfg.graphics.particles, 0.95);
        press(game, KeyE);
        assert_eq!(game.menus.options_tab, OptionsTab::Audio);
        press(game, ArrowUp);
        #[cfg(target_os = "macos")]
        {
            assert_eq!(focused(game), OptionId::SpatialAudio);
            let before = game.settings.volumes.spatial;
            press(game, Enter);
            assert_ne!(game.settings.volumes.spatial, before);
            press(game, Enter);
            assert_eq!(game.settings.volumes.spatial, before);
            press(game, ArrowUp);
        }
        assert_eq!(focused(game), OptionId::UiVolume);
        press(game, Escape);
        assert_eq!(game.screen, Screen::Pause);
        assert_eq!(game.last_snapshot.tick, tick);
        press(game, Escape);
        assert_eq!(game.screen, Screen::Skiing);
        let cycle = if device == InputDevice::KeyboardMouse {
            KeyC
        } else {
            KeyE
        };
        for mode in [
            Mode::Ski,
            Mode::Drone,
            Mode::Action,
            Mode::Chase,
            Mode::Helmet,
        ] {
            press(game, cycle);
            assert_eq!(game.camera.mode, mode);
        }
    }

    #[test]
    fn switch_uses_v_or_down_on_snow_only() {
        for device in [InputDevice::KeyboardMouse, InputDevice::Gamepad] {
            let mut controls = test_controls(HashSet::new());
            for (riding, held) in [(false, true), (true, false), (true, true), (true, false)] {
                let mut pad = PadSnapshot::default();
                if device == InputDevice::KeyboardMouse {
                    controls.key_event(KeyV, held);
                } else {
                    pad.dpad_down = held;
                }
                let pad = controls.select_pad(&[(1, pad)]);
                let options = InputOptions {
                    riding,
                    ..Default::default()
                };
                let (input, _, _) = controls.frame_with_pad(pad, 1. / 60., options);
                assert_eq!(input.buttons.has(Buttons::SWITCH), riding && held);
                assert_eq!(controls.last_device(), device);
            }
        }
    }

    #[test]
    fn crash_look_uses_the_right_stick_without_moving_the_skier() {
        for layout in [SkiControls::Classic, SkiControls::Advanced] {
            let mut controls = test_controls(HashSet::new());
            let pad = PadSnapshot {
                lx: -0.7,
                rx: 1.,
                ry: -0.55,
                ..Default::default()
            };
            let mut read = |crash_look, lb| {
                controls.axes_from(
                    PadSnapshot { lb, ..pad },
                    InputOptions {
                        riding: true,
                        layout,
                        crash_look,
                        ..Default::default()
                    },
                    1. / 60.,
                )
            };
            let (body, still) = read(false, false);
            assert_eq!(still, DVec2::ZERO);
            assert!(body.body() < -0.4);
            let (ski, look) = read(true, false);
            assert_eq!(ski.steer, body.steer);
            assert_eq!((ski.side, ski.body), (0, 0));
            assert_eq!(look.x, 1.);
            assert!((look.y + 0.5).abs() < 1e-6);
            assert_eq!(read(true, true), (ski, look));
            assert_eq!(read(false, true), (ski, look));
        }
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
            controls.note_crouch(riding, 0.1);
            controls
                .axes_from(PadSnapshot::default(), riding, 1. / 60.)
                .0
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

        // 19 of the 134 long flights that the player skied with keys on 26 December began with W
        // or S down for up to 0.35 s, all of them after a pop. No flip came for as long as it
        // was held. Who has been braking for longer, or without a pop, goes on braking.
        for (pop, before, then) in [
            (Space, 2, (0., 0., -1.)),
            (Space, 5, (0., 1., 0.)),
            (KeyE, 2, (0., 1., 0.)),
        ] {
            fly(&[pop], false, false);
            for _ in 0..before {
                assert_eq!(sticks(fly(&[KeyS], false, false)), (0., 1., 0.));
            }
            assert_eq!(sticks(fly(&[KeyS], true, true)), then);
        }
    }

    #[test]
    fn a_key_pressed_in_the_crouch_waits_for_the_flight_to_prove_long_enough() {
        // Frames of 0.1 s: crouched with the key, then let go on the snow, then in the air.
        let ride =
            |crouch: KeyCode, key: KeyCode, pad: PadSnapshot, frames: [usize; 2], soaring| {
                let mut c = test_controls(HashSet::new());
                let mut step = |keys: &[KeyCode], aloft| {
                    c.prev_keys = std::mem::take(&mut c.keys);
                    c.keys = keys.iter().copied().collect();
                    let riding = InputOptions {
                        riding: true,
                        aloft,
                        soaring: aloft && soaring,
                        ..Default::default()
                    };
                    c.note_air_keys(riding, 0.1);
                    c.note_crouch(riding, 0.1);
                    let f = c.axes_from(pad, riding, 0.1).0;
                    (f.go(), f.slow(), f.stance())
                };
                step(&[crouch], false);
                for _ in 0..frames[0] {
                    step(&[crouch, key], false);
                }
                for _ in 0..frames[1] {
                    let (_, _, stance) = step(&[key], false);
                    assert_eq!(stance, 0., "flipped on the snow");
                }
                step(&[key], true)
            };
        let none = PadSnapshot::default();
        let brake = (0., 1., 0.);
        // By take-off the key is 0.5 s old.
        assert_eq!(ride(Space, KeyS, none, [1, 3], true), (0., 0., -1.));
        assert_eq!(ride(Space, KeyW, none, [1, 3], true), (0., 0., 1.));
        // A short flight, a brake from before the pop and one without a pop.
        assert_eq!(ride(Space, KeyS, none, [1, 3], false), brake);
        assert_eq!(ride(Space, KeyS, none, [4, 1], true), brake);
        assert_eq!(ride(KeyE, KeyS, none, [1, 3], true), brake);
        // The pop has gone stale.
        assert_eq!(ride(Space, KeyS, none, [1, 5], true), brake);
        assert_eq!(ride(Space, ShiftLeft, none, [1, 3], true), brake);
        let trigger = PadSnapshot { lt: 1., ..none };
        assert_eq!(ride(Space, KeyE, trigger, [1, 3], true), brake);
    }

    #[test]
    fn focus_loss_clears_keys_and_requires_button_release() {
        let mut c = test_controls(HashSet::from([KeyW, KeyD, Space]));
        let held = PadSnapshot {
            west: true,
            ..Default::default()
        };
        c.select_pad(&[(2, held)]);
        c.key_event(KeyP, true);
        c.key_event(KeyP, false);
        c.clear_on_focus_loss();
        assert!(c.keys.is_empty());
        assert!(!c.select_pad(&[(2, held)]).west);
        // A stick resting off centre does not count as held.
        let drifting = PadSnapshot {
            lx: 0.2,
            ..Default::default()
        };
        c.select_pad(&[(2, drifting)]);
        assert!(c.select_pad(&[(2, held)]).west);
        // Discard the previous tap, then deliver a new tap between redraws once.
        let poll = |c: &mut Controls| c.poll_frame(0.01, InputOptions::default());
        assert_eq!(poll(&mut c).0, InputFrame::default());
        c.key_event(KeyP, true);
        c.key_event(KeyP, false);
        let sample = poll(&mut c);
        assert!(sample.0.buttons.has(Buttons::SET_PIN) && sample.2.action_y);
        assert_eq!(poll(&mut c).0, InputFrame::default());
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
                out = c.axes_from(pad, InputOptions::default(), 1. / 60.).0;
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
}
