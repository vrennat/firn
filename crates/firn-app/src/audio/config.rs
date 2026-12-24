//! Mix and contact response. The embedded RON is also the source of defaults.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Default embedded configuration matching `data/audio.ron`.
pub const DEFAULT_AUDIO_RON: &str = include_str!("../../../../data/audio.ron");

impl Default for AudioConfig {
    fn default() -> Self {
        ron::from_str(DEFAULT_AUDIO_RON).expect("invalid embedded data/audio.ron")
    }
}

// Only needed for a partial tuning file. Fill missing fields recursively so
// even a single nested override inherits the rest of the current mix.
fn fill_missing(value: &mut ron::Value, defaults: ron::Value) {
    if let (ron::Value::Map(map), ron::Value::Map(defaults)) = (value, defaults) {
        for (key, fallback) in defaults {
            if let Some((_, field)) = map.iter_mut().find(|(k, _)| **k == key) {
                fill_missing(field, fallback);
            } else {
                map.insert(key, fallback);
            }
        }
    }
}

impl AudioConfig {
    /// Parses a RON string into an [`AudioConfig`].
    pub fn from_ron(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src).or_else(|error| {
            let mut overrides: ron::Value = ron::from_str(src)?;
            fill_missing(&mut overrides, ron::from_str(DEFAULT_AUDIO_RON)?);
            overrides.into_rust().map_err(|_| error)
        })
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
pub struct GlideConfig {
    pub base_gain: f32,
    pub full_speed: f32,
    pub full_load: f32,
    pub low_hz: f32,
    pub high_hz: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeConfig {
    pub carve_gain: f32,
    pub force_n: f32,
    pub scrape_gain: f32,
    pub scrape_hz: f32,
    pub slip_ms: f32,
    pub warning: f32,
    pub warning_gain: f32,
    pub chatter_depth: f32,
    pub chatter_ms: f32,
    pub push_gain: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PowderConfig {
    pub rush_gain: f32,
    pub cutoff_hz: f32,
    pub full_sink: f32,
    pub spray_rate: f32,
    pub spray_gain: f32,
    pub muffle: f32,
}

/// Skis on steel, plastic and wood, in this order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RailConfig {
    pub slide: [f32; 3],
    pub knock: [f32; 3],
    pub off: f32,
    pub full_speed: f32,
    pub full_load: f32,
    pub low_hz: f32,
    pub high_hz: f32,
    pub knock_speed: f32,
    pub least: f32,
    pub off_hz: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindConfig {
    pub gain: f32,
    pub onset: f32,
    pub full_speed: f32,
    pub pan: f32,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TailEchoConfig {
    pub offset_m: f32,
    pub gain: f32,
    pub cutoff_hz: f32,
    pub load_bump_threshold_n: f32,
    pub rut_gain: f32,
    pub min_spacing_m: f32,
    pub max_age_s: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbienceConfig {
    pub exposure: f32,
    pub storm: f32,
    pub wind: f32,
    pub full_wind: f32,
    pub foliage: f32,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiConfig {
    pub move_gain: f32,
    pub select_gain: f32,
    pub back_gain: f32,
    pub drop_gain: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MasterConfig {
    pub lookahead_ms: f32,
    pub rolloff_hz: f32,
    pub comp_threshold: f32,
    pub comp_ratio: f32,
    pub comp_attack_ms: f32,
    pub comp_release_ms: f32,
    pub soft_clip_drive: f32,
    pub limiter_ceiling: f32,
    pub limiter_release_ms: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    pub rail: RailConfig,
    pub wind: WindConfig,
    pub impacts: ImpactsConfig,
    pub tail_echo: TailEchoConfig,
    pub ambience: AmbienceConfig,
    pub ui: UiConfig,
    pub master: MasterConfig,
}
