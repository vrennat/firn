//! Player input, stamped once per tick. Robot skiers produce the same struct.

use serde::{Deserialize, Serialize};

/// One tick of input. Stored as integers so a recording replays exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFrame {
    /// Left stick sideways. Positive turns right.
    pub steer: i16,
    /// Left stick up-down. Positive leans forward.
    pub stance: i16,
    pub right_trigger: u16,
    pub left_trigger: u16,
    pub buttons: Buttons,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buttons(pub u16);

impl Buttons {
    pub const POLE_PUSH: Self = Self(1);
    pub const RESTART: Self = Self(2);
    pub const SET_PIN: Self = Self(4);

    pub fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl InputFrame {
    /// Builds a frame from values in `[-1, 1]` (sticks) and `[0, 1]` (triggers).
    pub fn from_axes(steer: f64, stance: f64, right: f64, left: f64, buttons: Buttons) -> Self {
        let axis = |v: f64| libm::round(v.clamp(-1.0, 1.0) * 32_767.0) as i16;
        let trigger = |v: f64| libm::round(v.clamp(0.0, 1.0) * 65_535.0) as u16;
        Self {
            steer: axis(steer),
            stance: axis(stance),
            right_trigger: trigger(right),
            left_trigger: trigger(left),
            buttons,
        }
    }

    pub fn steer(&self) -> f64 {
        f64::from(self.steer) / 32_767.0
    }
    pub fn stance(&self) -> f64 {
        f64::from(self.stance) / 32_767.0
    }
    pub fn right(&self) -> f64 {
        f64::from(self.right_trigger) / 65_535.0
    }
    pub fn left(&self) -> f64 {
        f64::from(self.left_trigger) / 65_535.0
    }

    /// The same input reflected left to right.
    pub fn mirrored(&self) -> Self {
        Self {
            steer: -self.steer,
            ..*self
        }
    }
}

/// Trigger mapping (SPEC section 8.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlScheme {
    /// Right trigger extends the legs, left trigger shortens them.
    #[default]
    ExtendFlex,
    /// Right trigger crouches and pops, left trigger adds leg rotation.
    PopDrift,
}
