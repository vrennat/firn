//! Player input, stamped once per tick. Robot skiers produce the same struct.

use serde::{Deserialize, Serialize};

use crate::math::smoothstep;

/// One tick of input. Stored as integers so a recording replays exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub body: i16,
    /// Right stick sideways. Positive is right. SLIDE assigns it to the
    /// skis on snow. Otherwise it shifts the body or picks a move in the air.
    #[serde(default)]
    pub side: i16,
    /// Requested shift in support, positive towards the right boot.
    #[serde(default)]
    pub pressure: i16,
    /// Opposed ankle roll. Positive adds rightward roll to the left ski.
    #[serde(default)]
    pub split: i16,
    /// Difference in ski lead, positive puts the left ski forward.
    #[serde(default)]
    pub lead: i16,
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
    /// A player restart goes to the selected drop unless pinned. Older
    /// recordings and recovery pilots can still ask the terrain for a retry.
    pub const RUN_START: Self = Self(256);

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

    /// Separate feet. The solver limits both requests at the point of contact.
    pub fn with_feet(self, pressure: f64, split: f64, lead: f64) -> Self {
        Self {
            pressure: axis(pressure),
            split: axis(split),
            lead: axis(lead),
            ..self
        }
    }

    pub fn pressure(&self) -> f64 {
        f64::from(self.pressure) / 32_767.0
    }

    pub fn lead(&self) -> f64 {
        f64::from(self.lead) / 32_767.0
    }

    pub fn split(&self) -> f64 {
        f64::from(self.split) / 32_767.0
    }

    /// Input logged before 2026-12-24, when the right trigger stretched the legs and
    /// the left one with the stick forward was the tuck.
    pub fn from_old(steer: i16, stance: i16, right: u16, left: u16, buttons: Buttons) -> Self {
        let old = Self {
            steer,
            stance,
            slow: left,
            buttons,
            ..Self::default()
        };
        let tuck = old.slow() * smoothstep(0.2, 0.6, old.stance());
        let new = Self::from_axes(0.0, 0.0, tuck, old.slow() - tuck, buttons)
            .with_body(f64::from(right) / 65_535.0, 0.0);
        Self {
            steer,
            stance,
            ..new
        }
    }

    /// Five entries predate the body stick. Seven include it. Ten add foot
    /// pressure, ankle roll and ski lead in that order.
    pub fn from_log(numbers: &[i64]) -> Option<Self> {
        let axis = |v: i64| i16::try_from(v).ok();
        let bits = |v: i64| u16::try_from(v).ok();
        let (&[steer, stance, right, left, buttons], rest) = numbers.split_first_chunk()?;
        let (steer, stance) = (axis(steer)?, axis(stance)?);
        let (right, left) = (bits(right)?, bits(left)?);
        let buttons = Buttons(bits(buttons)?);
        let (body, side, pressure, split, lead) = match *rest {
            [] => return Some(Self::from_old(steer, stance, right, left, buttons)),
            [body, side] => (body, side, 0, 0, 0),
            [body, side, pressure, split, lead] => (body, side, pressure, split, lead),
            _ => return None,
        };
        Some(Self {
            steer,
            stance,
            go: right,
            slow: left,
            buttons,
            body: axis(body)?,
            side: axis(side)?,
            pressure: axis(pressure)?,
            split: axis(split)?,
            lead: axis(lead)?,
        })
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
            steer: self.steer.saturating_neg(),
            side: self.side.saturating_neg(),
            pressure: self.pressure.saturating_neg(),
            lead: self.lead.saturating_neg(),
            // Mirroring swaps feet AND roll direction. Split keeps its sign.
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_and_mirrors_keep_both_feet() {
        let old = [123, 12, 111, 211, 1, -42, 19];
        let read = |feet: &[i64]| InputFrame::from_log(&[&old[..], feet].concat());
        assert_eq!(read(&[]).unwrap().pressure(), 0.);
        let f = read(&[-32767, 32767, 16384]).unwrap();
        assert_eq!(f, read(&[]).unwrap().with_feet(-2., 1.5, 0.5));
        assert_eq!((f.mirrored().pressure(), f.mirrored().split()), (1., 1.));
        assert_eq!(f.mirrored().mirrored(), f);
        assert!(read(&[123]).is_none());
        assert_eq!(f.mirrored().lead, -16384);
        assert!(read(&[32768, 0, 0]).is_none());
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
    fn old_logs_keep_their_meaning() {
        let read = |n: &[i64]| InputFrame::from_log(n).unwrap();
        // Left trigger and stick forward was the tuck, alone it was the brake.
        let tuck = read(&[0, 32_767, 0, 65_535, 0]);
        assert_eq!((tuck.go(), tuck.slow()), (1.0, 0.0));
        let brake = read(&[9_000, 0, 0, 65_535, 0]);
        assert_eq!((brake.go(), brake.slow(), brake.steer), (0.0, 1.0, 9_000));
        // The right one stretched the legs.
        let tall = read(&[0, 0, 65_535, 0, 0]);
        assert_eq!((tall.go(), tall.body()), (0.0, 1.0));
        let new = read(&[1, 2, 3, 4, 1, -32_767, 5]);
        assert_eq!((new.go, new.slow, new.body(), new.side), (3, 4, -1.0, 5));
        assert_eq!(new.go(), 1.0, "the button goes as the whole trigger does");
        assert!(InputFrame::from_log(&[1, 2, 3, 4]).is_none());
        assert!(InputFrame::from_log(&[70_000, 2, 3, 4, 5]).is_none());
    }
}
