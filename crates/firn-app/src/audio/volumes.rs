//! How loud the player wants each part of the sound.

use serde::{Deserialize, Serialize};

/// Group volume multipliers (`0.0..=1.0`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Volumes {
    pub master: f32,
    pub music: f32,
    pub snow: f32,
    pub wind: f32,
    pub ambience: f32,
    pub ui: f32,
    /// Fixed spatial mix for headphones. Speakers and older settings use stereo.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spatial: bool,
}

impl Default for Volumes {
    fn default() -> Self {
        Self {
            master: 0.90,
            music: 1.00,
            snow: 1.00,
            wind: 0.90,
            ambience: 0.85,
            ui: 0.80,
            spatial: false,
        }
    }
}

impl Volumes {
    pub fn sanitized(self) -> Self {
        let clamp = |v: f32, d: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { d };
        let def = Self::default();
        Self {
            master: clamp(self.master, def.master),
            music: clamp(self.music, def.music),
            snow: clamp(self.snow, def.snow),
            wind: clamp(self.wind, def.wind),
            ambience: clamp(self.ambience, def.ambience),
            ui: clamp(self.ui, def.ui),
            spatial: self.spatial,
        }
    }

    /// Both music players run outside the mountain sound mixer.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn music_gain(self) -> f32 {
        if self.master.is_finite() && self.music.is_finite() {
            self.master.clamp(0., 1.) * self.music.clamp(0., 1.)
        } else {
            0.
        }
    }

    pub fn to_mix(self, paused: bool) -> crate::audio::MixVolumes {
        let s = self.sanitized();
        crate::audio::MixVolumes {
            master: s.master,
            snow: s.snow,
            wind: s.wind,
            ambience: s.ambience,
            ui: s.ui,
            spatial: s.spatial,
            paused,
        }
    }
}
