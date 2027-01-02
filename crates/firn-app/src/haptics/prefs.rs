//! What the player chooses about the rumble.

use serde::{Deserialize, Serialize};

use crate::settings::within;

/// The keys of the rumble in the saved settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub rumble: f32,
    /// Scales resistance and vibration at the triggers alone.
    pub adaptive_triggers: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            rumble: 0.85,
            adaptive_triggers: 1.0,
        }
    }
}

impl Prefs {
    pub fn sanitized(self) -> Self {
        Self {
            rumble: within(self.rumble, 0.85, 0.0, 1.0),
            adaptive_triggers: within(self.adaptive_triggers, 1.0, 0.0, 1.0),
        }
    }
}
