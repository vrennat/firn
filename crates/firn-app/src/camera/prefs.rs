//! What the player chooses about the camera.

use serde::{Deserialize, Serialize};

use crate::settings::within;

/// The keys of the camera in the saved settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub camera: CameraPreset,
    pub fov: f32,
    /// 0 to 1.
    pub motion_blur: f32,
    pub camera_shake: f32,
    /// How much a wide lens bends the picture near its edge, 0 to 1.
    pub lens_curve: f32,
    pub lens_snow: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            camera: CameraPreset::Action,
            fov: 57.0,
            motion_blur: 1.0,
            camera_shake: 1.0,
            lens_curve: 1.0,
            lens_snow: 1.0,
        }
    }
}

impl Prefs {
    pub fn sanitized(self) -> Self {
        let share = |v| within(v, 1.0, 0.0, 1.0);
        Self {
            camera: self.camera,
            fov: within(self.fov, 57.0, 42.0, 95.0),
            motion_blur: share(self.motion_blur),
            camera_shake: share(self.camera_shake),
            lens_curve: share(self.lens_curve),
            lens_snow: share(self.lens_snow),
        }
    }
}

/// Preferred skiing camera mode persisted in user settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraPreset {
    #[default]
    Action,
    Chase,
    /// On the helmet. Keeps the name it was first saved under.
    #[serde(alias = "Chest")]
    First,
    Ski,
    Drone,
}

impl CameraPreset {
    /// Every view, in the order of Settings, the camera button and replay.
    pub const ALL: [Self; 5] = [
        Self::Action,
        Self::Chase,
        Self::First,
        Self::Ski,
        Self::Drone,
    ];

    /// [`Self::label`] of [`Self::ALL`].
    pub const LABELS: [&'static str; Self::ALL.len()] = {
        let mut labels = [""; Self::ALL.len()];
        let mut i = 0;
        while i < labels.len() {
            labels[i] = Self::ALL[i].label();
            i += 1;
        }
        labels
    };

    pub const fn label(self) -> &'static str {
        match self {
            Self::Action => "Action cam",
            Self::Chase => "Chase",
            Self::First => "Helmet",
            Self::Ski => "Ski height",
            Self::Drone => "Drone",
        }
    }
}
