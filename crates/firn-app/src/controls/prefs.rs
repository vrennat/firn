//! What the player chooses about the controls.

use serde::{Deserialize, Serialize};

use crate::settings::within;

/// The keys of the controls in the saved settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub invert_look_x: bool,
    pub invert_look_y: bool,
    pub look_sensitivity: f32,
    /// Stick travel ignored around the centre, as a fraction of full travel.
    pub stick_deadzone: f32,
    pub ski_controls: SkiControls,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            invert_look_x: false,
            invert_look_y: false,
            look_sensitivity: 1.0,
            stick_deadzone: 0.10,
            ski_controls: SkiControls::Classic,
        }
    }
}

impl Prefs {
    pub fn sanitized(mut self) -> Self {
        self.look_sensitivity = within(self.look_sensitivity, 1.0, 0.25, 2.0);
        self.stick_deadzone = within(self.stick_deadzone, 0.10, 0.02, 0.40);
        self
    }
}

/// Gamepad layout while skiing. Menus, the map, replay and the keyboard keep
/// their bindings in every layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkiControls {
    #[default]
    Classic,
    // Names that saved settings may still hold.
    #[serde(
        alias = "Carve",
        alias = "TwoFeet",
        alias = "TwinEdges",
        alias = "TriggerTurns"
    )]
    Advanced,
}
