//! Player input, stamped once per tick. Robot skiers produce the same struct.

use serde::{Deserialize, Serialize};

/// One tick of input. Stored as integers so a recording replays exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputFrame {
    /// Left stick sideways. Positive turns right.
    pub steer: i16,
    /// Left stick up-down. Positive leans forward.
    pub stance: i16,
    /// Right trigger: push off when slow, tuck when fast.
    pub go: u16,
    /// Left trigger: slow down and stop.
    pub slow: u16,
    pub buttons: Buttons,
    /// Right stick up-down. Positive stands tall, negative crouches. Letting go of a
    /// crouch pops.
    pub body: i16,
    /// Right stick sideways. Positive is right. SLIDE assigns it to the
    /// skis on snow. Otherwise it shifts the body or picks a move in the air.
    pub side: i16,
    /// Requested shift in support, positive towards the right boot.
    pub pressure: i16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buttons(pub u16);

impl Buttons {
    /// Go, as with the whole right trigger.
    pub const POLE_PUSH: Self = Self(1);
    pub const RESTART: Self = Self(2);
    pub const SET_PIN: Self = Self(4);
    /// Tap while sliding to turn the skis around on the snow.
    pub const SWITCH: Self = Self(8);
    /// The independent spin control is engaged, distinct from steering over a lip.
    pub const AIR_SPIN: Self = Self(16);
    /// The skier left the poles behind. Kept on tape so pushes and hard
    /// stops do not depend on the wardrobe when the run is played back.
    pub const NO_POLES: Self = Self(32);
    /// The pivot stick points the skis across the path. On this tick it
    /// cannot also throw the body sideways or reach for a grab.
    pub const SLIDE: Self = Self(64);
    /// The crouch also tucks at speed, without requesting a pole push.
    pub const TUCK: Self = Self(128);
    /// A player restart goes to the selected drop unless pinned. A pilot can
    /// leave this out and ask the terrain for a retry.
    pub const RUN_START: Self = Self(256);
    /// Reserved input bits in recordings. Pressure for a carve is now
    /// measured on the skier and never requested by these buttons.
    pub const MEDIUM_TURN: Self = Self(4096);
    pub const LOAD: Self = Self(512);
    pub const RELEASE_LOAD: Self = Self(1024);
    /// A push that was sideways before either axis was filtered at the lip.
    /// A diagonal with its stance filtered away still asks for a combined trick.
    pub const SIDE_SPIN: Self = Self(2048);

    /// One bumper selects a hand. With neither hand requested the pad
    /// stick only moves the body. Both together are reserved.
    pub const GRAB_LEFT: Self = Self(16384);
    pub const GRAB_RIGHT: Self = Self(32768);
    pub const NO_GRAB: Self = Self(Self::GRAB_LEFT.0 | Self::GRAB_RIGHT.0);

    pub fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

fn axis(v: f64) -> i16 {
    libm::round(v.clamp(-1.0, 1.0) * 32_767.0) as i16
}

impl InputFrame {
    /// Builds a frame from values in `[-1, 1]` (sticks) and `[0, 1]` (triggers).
    pub fn from_axes(steer: f64, stance: f64, go: f64, slow: f64, buttons: Buttons) -> Self {
        let trigger = |v: f64| libm::round(v.clamp(0.0, 1.0) * 65_535.0) as u16;
        Self {
            steer: axis(steer),
            stance: axis(stance),
            go: trigger(go),
            slow: trigger(slow),
            buttons,
            ..Self::default()
        }
    }

    /// The same with the right stick there, both ways in `[-1, 1]`.
    pub fn with_body(self, body: f64, side: f64) -> Self {
        Self {
            body: axis(body),
            side: axis(side),
            ..self
        }
    }

    /// The same with weight moved between the feet. The solver limits the request at
    /// the point of contact.
    pub fn with_pressure(self, pressure: f64) -> Self {
        Self {
            pressure: axis(pressure),
            ..self
        }
    }

    pub fn pressure(&self) -> f64 {
        f64::from(self.pressure) / 32_767.0
    }

    /// Seven numbers in the order of the fields, and the pressure when there was any.
    /// Older logs have two more after it, which mean nothing now.
    pub fn from_log(numbers: &[i64]) -> Option<Self> {
        let axis = |v: i64| i16::try_from(v).ok();
        let bits = |v: i64| u16::try_from(v).ok();
        let (&[steer, stance, go, slow, buttons, body, side], feet) =
            numbers.split_first_chunk()?;
        let pressure = match *feet {
            [] => 0,
            [pressure] | [pressure, _, _] => pressure,
            _ => return None,
        };
        Some(Self {
            steer: axis(steer)?,
            stance: axis(stance)?,
            go: bits(go)?,
            slow: bits(slow)?,
            buttons: Buttons(bits(buttons)?),
            body: axis(body)?,
            side: axis(side)?,
            pressure: axis(pressure)?,
        })
    }

    /// Mark the mapped request before either axis can be filtered at takeoff.
    /// Below the stance dead zone a little thumb drift is still sideways.
    pub fn with_side_spin(mut self) -> Self {
        if self.steer != 0 && self.stance().abs() < 0.2 {
            self.buttons = self.buttons.with(Buttons::SIDE_SPIN);
        }
        self
    }

    pub fn steer(&self) -> f64 {
        f64::from(self.steer) / 32_767.0
    }
    pub fn stance(&self) -> f64 {
        f64::from(self.stance) / 32_767.0
    }
    /// How much the skier should go, by the trigger or the button.
    pub fn go(&self) -> f64 {
        if self.buttons.has(Buttons::POLE_PUSH) {
            1.0
        } else {
            f64::from(self.go) / 65_535.0
        }
    }
    pub fn slow(&self) -> f64 {
        f64::from(self.slow) / 65_535.0
    }
    pub fn body(&self) -> f64 {
        f64::from(self.body) / 32_767.0
    }
    pub fn side(&self) -> f64 {
        if self.buttons.has(Buttons::SLIDE) {
            0.0
        } else {
            f64::from(self.side) / 32_767.0
        }
    }
    /// Requested ski angle across the path, expressed as a stick fraction.
    pub fn slide(&self) -> f64 {
        if self.buttons.has(Buttons::SLIDE) {
            f64::from(self.side) / 32_767.0
        } else {
            0.0
        }
    }

    /// The same input reflected left to right.
    pub fn mirrored(&self) -> Self {
        Self {
            buttons: if self.buttons.has(Buttons::GRAB_LEFT)
                != self.buttons.has(Buttons::GRAB_RIGHT)
            {
                Buttons(self.buttons.0 ^ Buttons::NO_GRAB.0)
            } else {
                self.buttons
            },
            steer: self.steer.saturating_neg(),
            side: self.side.saturating_neg(),
            pressure: self.pressure.saturating_neg(),
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_and_mirrors_keep_the_pressure() {
        let hands = [123, 12, 111, 211, 1, -42, 19];
        let read = |feet: &[i64]| InputFrame::from_log(&[&hands[..], feet].concat());
        assert_eq!(read(&[]).unwrap().pressure(), 0.);
        let f = read(&[-32767]).unwrap();
        assert_eq!(f, read(&[]).unwrap().with_pressure(-2.));
        assert_eq!(f, read(&[-32767, 32767, 16384]).unwrap(), "an older log");
        assert_eq!(f.mirrored().pressure(), 1.);
        assert_eq!(f.mirrored().mirrored(), f);
        assert!(read(&[32768]).is_none());
        assert!(read(&[0, 0]).is_none());
        assert!(read(&[0, 0, 0, 0]).is_none());
    }

    #[test]
    fn a_pivot_uses_the_recorded_stick_without_also_making_a_grab() {
        let frame =
            InputFrame::from_log(&[12_000, 0, 0, 0, i64::from(Buttons::SLIDE.0), 0, -24_000])
                .unwrap();
        assert!(frame.slide() < -0.7);
        assert_eq!(frame.side(), 0.);
        assert_eq!(frame.mirrored().slide(), -frame.slide());
        let plain = InputFrame {
            buttons: Buttons::default(),
            ..frame
        };
        assert_eq!(plain.slide(), 0.);
        assert_eq!(plain.side(), frame.slide());
    }

    #[test]
    fn a_log_keeps_every_number_in_its_place() {
        let read = InputFrame::from_log;
        let f = read(&[1, 2, 3, 4, 1, -32_767, 5]).unwrap();
        assert_eq!((f.steer, f.stance, f.go, f.slow), (1, 2, 3, 4));
        assert_eq!((f.body(), f.side), (-1.0, 5));
        assert_eq!(f.go(), 1.0, "the button goes as the whole trigger does");
        assert!(read(&[1, 2, 3, 4]).is_none());
        assert!(read(&[1, 2, 3, 4, 5]).is_none());
        assert!(read(&[70_000, 2, 3, 4, 5, 0, 0]).is_none());
    }
}
