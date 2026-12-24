//! Haptics mix and quiet-language configuration loaded from `data/haptics.ron`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::triggers::TriggerConfig;

/// Embedded default configuration matching `data/haptics.ron`.
pub const DEFAULT_HAPTICS_RON: &str = include_str!("../../../../data/haptics.ron");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HapticsConfig {
    /// User-facing strength multiplier in `0.0..=1.0`.
    pub strength: f32,
    /// Soft ceiling on the long-term average rumble so silence remains meaningful.
    pub average_cap: f32,
    /// Time window for the rolling quiet-language average tracker, s.
    pub average_window_s: f32,
    /// Rapid fade-out time constant when becoming airborne, ms.
    pub airborne_cut_ms: f32,
    /// Output smoothing time constant for continuous beds, ms.
    pub smooth_ms: f32,
    pub edge_bite: EdgeBiteConfig,
    pub ice_chatter: IceChatterConfig,
    pub corduroy: CorduroyConfig,
    pub grip_warning: GripWarningConfig,
    pub powder: PowderConfig,
    pub impacts: HapticImpactsConfig,
    pub triggers: TriggerConfig,
}

impl Default for HapticsConfig {
    fn default() -> Self {
        Self {
            strength: 0.85,
            average_cap: 0.24,
            average_window_s: 6.0,
            airborne_cut_ms: 25.0,
            smooth_ms: 18.0,
            edge_bite: EdgeBiteConfig::default(),
            ice_chatter: IceChatterConfig::default(),
            corduroy: CorduroyConfig::default(),
            grip_warning: GripWarningConfig::default(),
            powder: PowderConfig::default(),
            impacts: HapticImpactsConfig::default(),
            triggers: TriggerConfig::default(),
        }
    }
}

impl HapticsConfig {
    pub fn from_ron(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src)
    }

    pub fn load_or_default(path: impl AsRef<Path>) -> Self {
        match std::fs::read_to_string(path.as_ref()) {
            Ok(text) => match Self::from_ron(&text) {
                Ok(cfg) => cfg,
                Err(err) => {
                    log::warn!(
                        "haptics config parse failed for {}: {err}; using defaults",
                        path.as_ref().display()
                    );
                    Self::default()
                }
            },
            Err(_) => Self::from_ron(DEFAULT_HAPTICS_RON).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeBiteConfig {
    /// Side force below this stays quiet so gentle straight cruising rests the hands, N.
    pub side_force_threshold_n: f32,
    /// Side force at which edge bite reaches full continuous scale, N.
    pub side_force_full_n: f32,
    /// Reference normal load scaling edge authority, N.
    pub load_reference_n: f32,
    pub low_gain: f32,
    pub high_gain: f32,
    pub exponent: f32,
}

impl Default for EdgeBiteConfig {
    fn default() -> Self {
        Self {
            side_force_threshold_n: 85.0,
            side_force_full_n: 900.0,
            load_reference_n: 900.0,
            low_gain: 0.34,
            high_gain: 0.20,
            exponent: 1.35,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IceChatterConfig {
    pub hardness_threshold: f32,
    pub slip_threshold_ms: f32,
    pub high_gain: f32,
    pub low_gain: f32,
    /// Spatial chatter period along the ice surface, m.
    pub spacing_m: f32,
    pub min_hz: f32,
    pub max_hz: f32,
}

impl Default for IceChatterConfig {
    fn default() -> Self {
        Self {
            hardness_threshold: 0.72,
            slip_threshold_ms: 0.25,
            high_gain: 0.48,
            low_gain: 0.14,
            spacing_m: 0.38,
            min_hz: 16.0,
            max_hz: 46.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CorduroyConfig {
    /// Matches `firn_sim::snow::CORDUROY_SPACING` (0.025 m).
    pub rib_spacing_m: f32,
    pub min_speed_ms: f32,
    pub high_gain: f32,
    pub pulse_depth: f32,
}

impl Default for CorduroyConfig {
    fn default() -> Self {
        Self {
            rib_spacing_m: 0.025,
            min_speed_ms: 2.0,
            high_gain: 0.11,
            pulse_depth: 0.55,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GripWarningConfig {
    /// `grip_used` fraction where warning flutter begins (`0.0..1.0`).
    pub onset: f32,
    pub high_gain: f32,
    pub low_gain: f32,
    pub flutter_min_hz: f32,
    pub flutter_max_hz: f32,
}

impl Default for GripWarningConfig {
    fn default() -> Self {
        Self {
            onset: 0.72,
            high_gain: 0.52,
            low_gain: 0.12,
            flutter_min_hz: 18.0,
            flutter_max_hz: 36.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowderConfig {
    pub sinkage_threshold_m: f32,
    pub sinkage_full_m: f32,
    pub low_gain: f32,
    pub high_gain: f32,
    pub swell_hz: f32,
}

impl Default for PowderConfig {
    fn default() -> Self {
        Self {
            sinkage_threshold_m: 0.04,
            sinkage_full_m: 0.32,
            low_gain: 0.36,
            high_gain: 0.04,
            swell_hz: 0.75,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HapticImpactsConfig {
    pub crust_break_high: f32,
    pub crust_break_low: f32,
    pub crust_break_ms: f32,
    pub landing_low_gain: f32,
    pub landing_high_gain: f32,
    pub landing_speed_ref_ms: f32,
    pub landing_ms: f32,
    pub obstacle_low_gain: f32,
    pub obstacle_high_gain: f32,
    pub obstacle_speed_ref_ms: f32,
    pub obstacle_ms: f32,
    pub crash_low_gain: f32,
    pub crash_high_gain: f32,
    pub crash_energy_ref_j: f32,
    pub crash_ms: f32,
    pub body_impact_low: f32,
    pub body_impact_high: f32,
    pub body_impact_ms: f32,
    pub binding_release_high: f32,
    pub binding_release_ms: f32,
    pub pole_push_low: f32,
    pub pole_push_high: f32,
    pub pole_push_ms: f32,
}

impl Default for HapticImpactsConfig {
    fn default() -> Self {
        Self {
            crust_break_high: 0.62,
            crust_break_low: 0.28,
            crust_break_ms: 70.0,
            landing_low_gain: 0.88,
            landing_high_gain: 0.34,
            landing_speed_ref_ms: 7.0,
            landing_ms: 145.0,
            obstacle_low_gain: 0.92,
            obstacle_high_gain: 0.76,
            obstacle_speed_ref_ms: 12.0,
            obstacle_ms: 185.0,
            crash_low_gain: 0.95,
            crash_high_gain: 0.60,
            crash_energy_ref_j: 4500.0,
            crash_ms: 280.0,
            body_impact_low: 0.55,
            body_impact_high: 0.25,
            body_impact_ms: 110.0,
            binding_release_high: 0.42,
            binding_release_ms: 48.0,
            pole_push_low: 0.14,
            pole_push_high: 0.18,
            pole_push_ms: 42.0,
        }
    }
}
