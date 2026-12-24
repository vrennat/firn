//! Mix and contact response. Rust fallbacks mirror the shipped RON for partial overrides.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Default embedded configuration matching `data/audio.ron`.
pub const DEFAULT_AUDIO_RON: &str = include_str!("../../../../data/audio.ron");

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
pub struct GlideConfig {
    pub base_gain: f32,
    pub full_speed: f32,
    pub full_load: f32,
    pub low_hz: f32,
    pub high_hz: f32,
}
impl Default for GlideConfig {
    fn default() -> Self {
        Self {
            base_gain: 0.55,
            full_speed: 30.0,
            full_load: 440.0,
            low_hz: 610.0,
            high_hz: 12600.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeConfig {
    pub carve_gain: f32,
    pub force_n: f32,
    pub scrape_gain: f32,
    pub slip_ms: f32,
    pub warning: f32,
    pub warning_gain: f32,
    pub chatter_depth: f32,
    pub chatter_ms: f32,
    pub push_gain: f32,
}
impl Default for EdgeConfig {
    fn default() -> Self {
        Self {
            carve_gain: 0.54,
            force_n: 690.0,
            scrape_gain: 0.92,
            slip_ms: 3.4,
            warning: 0.75,
            warning_gain: 0.94,
            chatter_depth: 0.84,
            chatter_ms: 16.0,
            push_gain: 0.69,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowderConfig {
    pub rush_gain: f32,
    pub cutoff_hz: f32,
    pub full_sink: f32,
    pub spray_rate: f32,
    pub spray_gain: f32,
    pub muffle: f32,
}
impl Default for PowderConfig {
    fn default() -> Self {
        Self {
            rush_gain: 0.76,
            cutoff_hz: 840.0,
            full_sink: 0.21,
            spray_rate: 12.0,
            spray_gain: 0.25,
            muffle: 0.87,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindConfig {
    pub gain: f32,
    pub onset: f32,
    pub full_speed: f32,
    pub pan: f32,
    pub width: f32,
}
impl Default for WindConfig {
    fn default() -> Self {
        Self {
            gain: 0.45,
            onset: 2.0,
            full_speed: 33.0,
            pan: 0.68,
            width: 0.38,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImpactsConfig {
    pub landing: f32,
    pub soft_threshold: f32,
    pub landing_speed: f32,
    pub pole: f32,
    pub edge: f32,
    pub release: f32,
    pub tree: f32,
    pub rock: f32,
    pub crash: f32,
    pub body: f32,
    pub body_low_hz: f32,
    pub body_high_hz: f32,
    pub slide: f32,
    pub scuff: f32,
    pub crust_spacing_m: f32,
    pub crust_flake: f32,
    pub crust: f32,
    pub side_pan: f32,
    pub impact_speed: f32,
    pub energy: f32,
    pub load_n: f32,
    pub minimum: f32,
}
impl Default for ImpactsConfig {
    fn default() -> Self {
        Self {
            landing: 0.87,
            soft_threshold: 0.56,
            landing_speed: 7.0,
            pole: 0.31,
            edge: 0.14,
            release: 0.64,
            tree: 0.81,
            rock: 0.87,
            crash: 0.84,
            body: 0.54,
            body_low_hz: 820.0,
            body_high_hz: 11400.0,
            slide: 0.73,
            scuff: 0.38,
            crust_spacing_m: 3.5,
            crust_flake: 0.135,
            crust: 0.39,
            side_pan: 0.48,
            impact_speed: 12.0,
            energy: 5000.0,
            load_n: 800.0,
            minimum: 0.18,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TailEchoConfig {
    pub offset_m: f32,
    pub gain: f32,
    pub cutoff_hz: f32,
    pub load_bump_threshold_n: f32,
    pub rut_gain: f32,
    pub min_spacing_m: f32,
    pub max_age_s: f32,
}
impl Default for TailEchoConfig {
    fn default() -> Self {
        Self {
            offset_m: 1.0,
            gain: 0.46,
            cutoff_hz: 950.0,
            load_bump_threshold_n: 140.0,
            rut_gain: 0.19,
            min_spacing_m: 0.35,
            max_age_s: 2.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmbienceConfig {
    pub exposure: f32,
    pub storm: f32,
    pub wind: f32,
    pub full_wind: f32,
    pub foliage: f32,
    pub width: f32,
}
impl Default for AmbienceConfig {
    fn default() -> Self {
        Self {
            exposure: 0.072,
            storm: 0.11,
            wind: 0.125,
            full_wind: 18.0,
            foliage: 0.15,
            width: 0.72,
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
            move_gain: 0.095,
            select_gain: 0.19,
            back_gain: 0.14,
            drop_gain: 0.28,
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
            comp_threshold: 0.54,
            comp_ratio: 2.8,
            comp_attack_ms: 12.0,
            comp_release_ms: 140.0,
            soft_clip_drive: 1.12,
            limiter_ceiling: 0.96,
            limiter_release_ms: 65.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub master_gain: f32,
    pub snow_gain: f32,
    pub wind_gain: f32,
    pub ambience_gain: f32,
    pub ui_gain: f32,
    pub airborne_cut_ms: f32,
    pub airborne_recover_ms: f32,
    pub param_smooth_ms: f32,
    pub pause_ms: f32,
    pub grain_ms: f32,
    pub glide: GlideConfig,
    pub edge: EdgeConfig,
    pub powder: PowderConfig,
    pub wind: WindConfig,
    pub impacts: ImpactsConfig,
    pub tail_echo: TailEchoConfig,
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
            airborne_cut_ms: 34.0,
            airborne_recover_ms: 24.0,
            param_smooth_ms: 16.0,
            pause_ms: 12.0,
            grain_ms: 1340.0,
            glide: GlideConfig::default(),
            edge: EdgeConfig::default(),
            powder: PowderConfig::default(),
            wind: WindConfig::default(),
            impacts: ImpactsConfig::default(),
            tail_echo: TailEchoConfig::default(),
            ambience: AmbienceConfig::default(),
            ui: UiConfig::default(),
            master: MasterConfig::default(),
        }
    }
}
