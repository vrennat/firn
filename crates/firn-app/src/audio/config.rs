//! Audio synthesis and mix configuration loaded from `data/audio.ron`.
//!
//! Every struct implements `Default` and carries `#[serde(default)]` so partial
//! or evolving `.ron` files load cleanly without breaking older tunings.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Default embedded configuration matching `data/audio.ron`.
pub const DEFAULT_AUDIO_RON: &str = include_str!("../../../../data/audio.ron");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub master_gain: f32,
    pub snow_gain: f32,
    pub wind_gain: f32,
    pub ambience_gain: f32,
    pub ui_gain: f32,
    /// Snow voice fade-out time constant when becoming airborne, ms.
    pub airborne_cut_ms: f32,
    /// Snow voice fade-in time constant on touchdown, ms.
    pub airborne_recover_ms: f32,
    /// General continuous parameter smoothing time constant, ms.
    pub param_smooth_ms: f32,
    pub edge: EdgeConfig,
    pub glide: GlideConfig,
    pub powder: PowderConfig,
    pub crust_wet: CrustWetConfig,
    pub wind: WindConfig,
    pub impacts: ImpactsConfig,
    pub ambience: AmbienceConfig,
    pub ui: UiConfig,
    pub master: MasterConfig,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            master_gain: 0.90,
            snow_gain: 1.0,
            wind_gain: 0.92,
            ambience_gain: 0.42,
            ui_gain: 0.72,
            airborne_cut_ms: 42.0,
            airborne_recover_ms: 28.0,
            param_smooth_ms: 16.0,
            edge: EdgeConfig::default(),
            glide: GlideConfig::default(),
            powder: PowderConfig::default(),
            crust_wet: CrustWetConfig::default(),
            wind: WindConfig::default(),
            impacts: ImpactsConfig::default(),
            ambience: AmbienceConfig::default(),
            ui: UiConfig::default(),
            master: MasterConfig::default(),
        }
    }
}

impl AudioConfig {
    /// Parses a RON string into an [`AudioConfig`].
    pub fn from_ron(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src)
    }

    /// Loads `data/audio.ron` from `path`, falling back to the embedded default
    /// if the file cannot be read or parsed.
    pub fn load_or_default(path: impl AsRef<Path>) -> Self {
        match std::fs::read_to_string(path.as_ref()) {
            Ok(text) => match Self::from_ron(&text) {
                Ok(cfg) => cfg,
                Err(err) => {
                    log::warn!(
                        "audio config parse failed for {}: {err}; using defaults",
                        path.as_ref().display()
                    );
                    Self::default()
                }
            },
            Err(_) => Self::from_ron(DEFAULT_AUDIO_RON).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeConfig {
    pub carve_gain: f32,
    pub scrape_gain: f32,
    pub flutter_gain: f32,
    pub ice_chatter_gain: f32,
    pub rock_grind_gain: f32,
    pub carve_base_hz: f32,
    pub carve_speed_hz: f32,
    pub carve_force_hz: f32,
    pub carve_q: f32,
    pub scrape_base_hz: f32,
    pub scrape_speed_hz: f32,
    pub scrape_q: f32,
    pub flutter_threshold: f32,
    pub flutter_rate_min_hz: f32,
    pub flutter_rate_max_hz: f32,
    pub flutter_tone_hz: f32,
    pub ice_chatter_min_hz: f32,
    pub ice_chatter_max_hz: f32,
    pub ice_res_a_hz: f32,
    pub ice_res_b_hz: f32,
    pub ice_res_q: f32,
}

impl Default for EdgeConfig {
    fn default() -> Self {
        Self {
            carve_gain: 0.44,
            scrape_gain: 0.48,
            flutter_gain: 0.44,
            ice_chatter_gain: 0.78,
            rock_grind_gain: 0.64,
            carve_base_hz: 780.0,
            carve_speed_hz: 95.0,
            carve_force_hz: 280.0,
            carve_q: 1.45,
            scrape_base_hz: 560.0,
            scrape_speed_hz: 44.0,
            scrape_q: 1.25,
            flutter_threshold: 0.75,
            flutter_rate_min_hz: 24.0,
            flutter_rate_max_hz: 42.0,
            flutter_tone_hz: 1280.0,
            ice_chatter_min_hz: 18.0,
            ice_chatter_max_hz: 54.0,
            ice_res_a_hz: 1180.0,
            ice_res_b_hz: 2380.0,
            ice_res_q: 4.6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlideConfig {
    pub base_gain: f32,
    pub corduroy_gain: f32,
    pub corduroy_spacing_m: f32,
    pub corduroy_max_hz: f32,
    pub base_cutoff_hz: f32,
    pub speed_cutoff_hz: f32,
}

impl Default for GlideConfig {
    fn default() -> Self {
        Self {
            base_gain: 0.28,
            corduroy_gain: 0.16,
            corduroy_spacing_m: 0.025,
            corduroy_max_hz: 920.0,
            base_cutoff_hz: 620.0,
            speed_cutoff_hz: 75.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowderConfig {
    pub rush_gain: f32,
    pub whump_gain: f32,
    pub muffle_strength: f32,
    pub rush_base_hz: f32,
    pub rush_speed_hz: f32,
    pub billow_rate_hz: f32,
    pub whump_freq_hz: f32,
    pub whump_load_threshold: f32,
}

impl Default for PowderConfig {
    fn default() -> Self {
        Self {
            rush_gain: 0.88,
            whump_gain: 0.62,
            muffle_strength: 0.70,
            rush_base_hz: 175.0,
            rush_speed_hz: 14.0,
            billow_rate_hz: 0.85,
            whump_freq_hz: 62.0,
            whump_load_threshold: 520.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrustWetConfig {
    pub crust_gain: f32,
    pub crust_break_gain: f32,
    pub crust_grain_rate_hz: f32,
    pub wet_gain: f32,
    pub wet_center_hz: f32,
}

impl Default for CrustWetConfig {
    fn default() -> Self {
        Self {
            crust_gain: 0.52,
            crust_break_gain: 0.56,
            crust_grain_rate_hz: 24.0,
            wet_gain: 0.46,
            wet_center_hz: 1320.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindConfig {
    pub gain: f32,
    pub speed_threshold_ms: f32,
    pub fast_rush_threshold_ms: f32,
    pub fast_rush_gain: f32,
    pub helmet_low_hz: f32,
    pub helmet_high_hz: f32,
    pub helmet_res_gain: f32,
    pub gust_rate_hz: f32,
    pub stereo_width: f32,
}

impl Default for WindConfig {
    fn default() -> Self {
        Self {
            gain: 0.58,
            speed_threshold_ms: 2.0,
            fast_rush_threshold_ms: 20.0,
            fast_rush_gain: 0.48,
            helmet_low_hz: 265.0,
            helmet_high_hz: 890.0,
            helmet_res_gain: 0.24,
            gust_rate_hz: 0.35,
            stereo_width: 0.65,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImpactsConfig {
    pub landing_thud_gain: f32,
    pub landing_whoomph_gain: f32,
    pub landing_slap_gain: f32,
    pub pole_push_gain: f32,
    pub edge_change_gain: f32,
    pub binding_release_gain: f32,
    pub tree_hit_gain: f32,
    pub rock_hit_gain: f32,
    pub crash_gain: f32,
    pub body_impact_gain: f32,
}

impl Default for ImpactsConfig {
    fn default() -> Self {
        Self {
            landing_thud_gain: 0.85,
            landing_whoomph_gain: 0.65,
            landing_slap_gain: 0.78,
            pole_push_gain: 0.42,
            edge_change_gain: 0.16,
            binding_release_gain: 0.74,
            tree_hit_gain: 0.88,
            rock_hit_gain: 0.86,
            crash_gain: 0.92,
            body_impact_gain: 0.68,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmbienceConfig {
    pub wind_bed_gain: f32,
    pub rumble_gain: f32,
    pub tree_creak_gain: f32,
    pub creak_rate_hz: f32,
    pub altitude_whistle_hz: f32,
}

impl Default for AmbienceConfig {
    fn default() -> Self {
        Self {
            wind_bed_gain: 0.22,
            rumble_gain: 0.18,
            tree_creak_gain: 0.20,
            creak_rate_hz: 0.14,
            altitude_whistle_hz: 520.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub move_gain: f32,
    pub select_gain: f32,
    pub back_gain: f32,
    pub drop_gain: f32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            move_gain: 0.42,
            select_gain: 0.52,
            back_gain: 0.46,
            drop_gain: 0.62,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MasterConfig {
    pub comp_threshold: f32,
    pub comp_ratio: f32,
    pub comp_attack_ms: f32,
    pub comp_release_ms: f32,
    pub soft_clip_drive: f32,
    pub limiter_ceiling: f32,
    pub limiter_release_ms: f32,
}

impl Default for MasterConfig {
    fn default() -> Self {
        Self {
            comp_threshold: 0.52,
            comp_ratio: 3.0,
            comp_attack_ms: 12.0,
            comp_release_ms: 140.0,
            soft_clip_drive: 1.15,
            limiter_ceiling: 0.96,
            limiter_release_ms: 65.0,
        }
    }
}
