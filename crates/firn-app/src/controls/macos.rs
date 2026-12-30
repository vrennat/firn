//! Controllers on a Mac, read through Apple's `GameController` framework.
//!
//! macOS switches a Bluetooth DualSense to a report format that the generic
//! reader in `gilrs` cannot parse: the pad shows as connected but never moves.
//! Apple's framework reads every pad that macOS supports.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSArray, NSString};

use super::PadSnapshot;

#[link(name = "GameController", kind = "framework")]
unsafe extern "C" {}

/// `GCSystemGestureStateDisabled`: a press goes to the game, not to macOS.
const GESTURE_DISABLED: isize = 2;

/// Reads a nullable object property, by name.
macro_rules! part {
    ($of:expr, $name:ident) => {{
        // SAFETY: every use names a property that returns a nullable object and
        // that the receiver's profile supports. Check Sony profiles before reading the click.
        let it: Option<Retained<AnyObject>> = unsafe { msg_send![&*$of, $name] };
        it
    }};
}

/// Whether a Shift key is down right now, whatever events have arrived.
pub fn shift_held() -> bool {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags};
    NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Shift)
}

pub(super) struct MacPads {
    class: &'static AnyClass,
    /// Name and gesture settings are read once per connection, not per frame.
    known: Vec<(usize, String)>,
}

impl MacPads {
    pub(super) fn new() -> Option<Self> {
        let class = AnyClass::get(c"GCController")?;
        // The shell already ignores input while its window is in the background.
        // Without this, macOS also withholds it from a program that is not
        // inside an app bundle.
        // SAFETY: a class property taking a BOOL, since macOS 11.3.
        unsafe {
            let _: () = msg_send![class, setShouldMonitorBackgroundEvents: true];
        }
        Some(Self {
            class,
            known: Vec::new(),
        })
    }

    pub(super) fn name(&self, id: usize) -> Option<&str> {
        self.known
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, name)| name.as_str())
    }

    /// State of every connected pad, with an id that lasts while it is connected.
    pub(super) fn poll(&mut self) -> Vec<(usize, PadSnapshot)> {
        // SAFETY: `+controllers` returns a non-null array of `GCController`.
        let list: Retained<NSArray<AnyObject>> = unsafe { msg_send![self.class, controllers] };
        let mut pads = Vec::new();
        for controller in list.iter() {
            let id = Retained::as_ptr(&controller) as usize;
            let Some(pad) = part!(controller, extendedGamepad) else {
                continue;
            };
            if self.name(id).is_none() {
                if let Some(select) = part!(pad, buttonOptions) {
                    // SAFETY: an NSInteger enum property of every controller
                    // element, since macOS 11.
                    unsafe {
                        let _: () =
                            msg_send![&*select, setPreferredSystemGestureState: GESTURE_DISABLED];
                    }
                }
                let name = if dualsense(&pad) {
                    "DualSense Wireless Controller".to_owned()
                } else {
                    vendor_name(&controller).unwrap_or_else(|| "Game Controller".to_owned())
                };
                self.known.push((id, name));
            }
            pads.push((id, snapshot(&pad)));
        }
        self.known
            .retain(|(key, _)| pads.iter().any(|(id, _)| id == key));
        pads
    }
}

pub(crate) fn dualsense(pad: &AnyObject) -> bool {
    has_profile(pad, c"GCDualSenseGamepad")
}

fn has_profile(pad: &AnyObject, profile: &std::ffi::CStr) -> bool {
    let Some(class) = AnyClass::get(profile) else {
        return false;
    };
    // SAFETY: every Objective-C object answers `isKindOfClass:`.
    let fits: Bool = unsafe { msg_send![pad, isKindOfClass: class] };
    fits.as_bool()
}

pub(crate) fn vendor_name(ctrl: &AnyObject) -> Option<String> {
    let ns: Option<Retained<NSString>> = {
        // SAFETY: `ctrl` conforms to `GCDevice` which provides nullable `vendorName` (`NSString*`).
        unsafe { msg_send![ctrl, vendorName] }
    };
    ns.map(|name| name.to_string())
}

fn value(part: Option<Retained<AnyObject>>) -> f64 {
    part.map_or(0.0, |p| {
        // SAFETY: called with axis and button inputs only. Both have a `float`
        // property `value`.
        let v: f32 = unsafe { msg_send![&*p, value] };
        f64::from(v)
    })
}

fn pressed(button: Option<Retained<AnyObject>>) -> bool {
    button.is_some_and(|b| {
        // SAFETY: called with button inputs only. `isPressed` returns a BOOL.
        unsafe { msg_send![&*b, isPressed] }
    })
}

/// `pad` is a `GCExtendedGamepad`.
fn snapshot(pad: &AnyObject) -> PadSnapshot {
    let stick = |s: Option<Retained<AnyObject>>| {
        s.map_or((0.0, 0.0), |s| {
            (value(part!(s, xAxis)), value(part!(s, yAxis)))
        })
    };
    let (lx, ly) = stick(part!(pad, leftThumbstick));
    let (rx, ry) = stick(part!(pad, rightThumbstick));
    let mut snap = PadSnapshot {
        lx,
        ly,
        rx,
        ry,
        rt: value(part!(pad, rightTrigger)),
        lt: value(part!(pad, leftTrigger)),
        south: pressed(part!(pad, buttonA)),
        east: pressed(part!(pad, buttonB)),
        west: pressed(part!(pad, buttonX)),
        north: pressed(part!(pad, buttonY)),
        lb: pressed(part!(pad, leftShoulder)),
        rb: pressed(part!(pad, rightShoulder)),
        start: pressed(part!(pad, buttonMenu)),
        left_click: pressed(part!(pad, leftThumbstickButton)),
        right_click: pressed(part!(pad, rightThumbstickButton)),
        select: pressed(part!(pad, buttonOptions)),
        touchpad: (dualsense(pad) || has_profile(pad, c"GCDualShockGamepad"))
            && pressed(part!(pad, touchpadButton)),
        ..PadSnapshot::default()
    };
    if let Some(cross) = part!(pad, dpad) {
        snap.dpad_up = pressed(part!(cross, up));
        snap.dpad_down = pressed(part!(cross, down));
        snap.dpad_left = pressed(part!(cross, left));
        snap.dpad_right = pressed(part!(cross, right));
    }
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apple's own stand-in for a pad, whose parts can be set by hand.
    #[test]
    fn every_part_of_a_pad_reaches_the_snapshot() {
        let class = AnyClass::get(c"GCController").unwrap();
        // SAFETY: returns a new snapshot controller, since macOS 10.15.
        let controller: Retained<AnyObject> =
            unsafe { msg_send![class, controllerWithExtendedGamepad] };
        let pad = part!(controller, extendedGamepad).unwrap();
        assert_eq!(snapshot(&pad).buttons(), [false; 15]);
        assert_eq!(snapshot(&pad).axes(), [0.0; 6]);

        let set = |part: Option<Retained<AnyObject>>, to: f32| {
            // SAFETY: axis and button inputs of a snapshot controller take a float.
            unsafe {
                let _: () = msg_send![&*part.unwrap(), setValue: to];
            }
        };
        let (left, right) = (
            part!(pad, leftThumbstick).unwrap(),
            part!(pad, rightThumbstick).unwrap(),
        );
        set(part!(left, xAxis), 0.5);
        set(part!(left, yAxis), -0.25);
        set(part!(right, xAxis), -0.75);
        set(part!(right, yAxis), 1.0);
        set(part!(pad, rightTrigger), 0.6);
        set(part!(pad, leftTrigger), 0.3);
        let s = snapshot(&pad);
        assert_eq!(
            s.axes().map(|a| (a * 100.0).round()),
            [50., -25., -75., 100., 60., 30.]
        );

        // Both in the order of `PadSnapshot::buttons`.
        let buttons = [
            part!(pad, buttonA),
            part!(pad, buttonB),
            part!(pad, buttonX),
            part!(pad, buttonY),
            part!(pad, leftShoulder),
            part!(pad, rightShoulder),
            part!(pad, buttonMenu),
            part!(pad, leftThumbstickButton),
            part!(pad, rightThumbstickButton),
            part!(pad, buttonOptions),
        ];
        let only = |i: usize| std::array::from_fn(|k| k == i);
        for (i, button) in buttons.into_iter().enumerate() {
            set(button.clone(), 1.0);
            assert_eq!(snapshot(&pad).buttons(), only(i), "button {i}");
            set(button, 0.0);
        }
        let cross = part!(pad, dpad).unwrap();
        for (i, (x, y)) in [(0.0, 1.0), (0.0, -1.0), (-1.0, 0.0), (1.0, 0.0)]
            .into_iter()
            .enumerate()
        {
            let (x, y): (f32, f32) = (x, y);
            // SAFETY: a method of direction pads taking two floats, since macOS 10.15.
            unsafe {
                let _: () = msg_send![&*cross, setValueForXAxis: x, yAxis: y];
            }
            assert_eq!(snapshot(&pad).buttons(), only(10 + i), "direction {i}");
        }
    }
}
