//! What the player chooses about the window and how often it is drawn.

use serde::{Deserialize, Serialize};

/// The keys of the window in the saved settings. The browser owns its own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub fullscreen: bool,
    /// Whether pictures wait for the screen. Saved as an option on every player's disk.
    pub vsync: Option<bool>,
    pub frame_rate: FrameRate,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            fullscreen: false,
            vsync: Some(true),
            frame_rate: FrameRate::default(),
        }
    }
}

/// The most frames a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedRate")]
pub enum FrameRate {
    #[default]
    Display,
    Fps(u16),
}

#[derive(Deserialize)]
enum SavedRate {
    #[serde(alias = "Unlimited")]
    Display,
    Sixty,
    Fps(u16),
}

impl From<SavedRate> for FrameRate {
    fn from(rate: SavedRate) -> Self {
        match rate {
            SavedRate::Display => Self::Display,
            SavedRate::Sixty => Self::Fps(60),
            SavedRate::Fps(n) => Self::Fps(n.max(1)),
        }
    }
}
