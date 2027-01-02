//! Where and in what weather the player skis.

use std::collections::BTreeMap;

use firn_sim::{
    sim::Spawn,
    weather::{CustomWeather, PRESETS},
};
use firn_world::HOME;
use serde::{Deserialize, Serialize};

use crate::settings::{TimeOfDay, within};

/// The keys of the run in the saved settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Local display name, independent of the skier's shareable look.
    pub skier_name: String,
    /// The mountain or park chosen last, or [`crate::settings::TEST_HILL`].
    pub place: String,
    /// The drop chosen last there.
    pub drop_index: usize,
    /// Those chosen last in the other places.
    pub drops: BTreeMap<String, usize>,
    /// `0..presets().len()` for weather presets, `presets().len()` for Custom.
    pub weather_index: usize,
    #[serde(with = "Sliders")]
    pub custom_weather: CustomWeather,
    pub time_of_day: TimeOfDay,
    /// A pin per run, under the keys that `settings/pins.rs` makes.
    pub pins: BTreeMap<String, Spawn>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            skier_name: String::new(),
            place: HOME.into(),
            drop_index: 0,
            drops: BTreeMap::new(),
            weather_index: 0,
            custom_weather: CustomWeather::default(),
            time_of_day: TimeOfDay::LowSun,
            pins: BTreeMap::new(),
        }
    }
}

impl Prefs {
    pub fn sanitized(mut self) -> Self {
        self.skier_name = super::name::clean(&self.skier_name);
        self.weather_index = self.weather_index.min(PRESETS);
        let w = &mut self.custom_weather;
        let d = CustomWeather::default();
        for (value, usual, min, max) in [
            (&mut w.storm_snowfall_mm, d.storm_snowfall_mm, 0.0, 120.0),
            (&mut w.storm_temp_c, d.storm_temp_c, -20.0, 2.0),
            (&mut w.wind_ms, d.wind_ms, 0.0, 25.0),
            (&mut w.days_since_storm, d.days_since_storm, 0.0, 7.0),
            (&mut w.sun, d.sun, 0.0, 1.0),
            (&mut w.rain_mm, d.rain_mm, 0.0, 40.0),
        ] {
            *value = within(*value, usual, min, max);
        }
        self
    }
}

/// [`CustomWeather`] needs all of its fields where the simulation reads it. In the saved
/// settings each slider stands for itself, so that one that is missing or damaged leaves
/// the others.
#[derive(Serialize, Deserialize)]
#[serde(remote = "CustomWeather", default)]
struct Sliders {
    seed: u64,
    storm_snowfall_mm: f64,
    storm_temp_c: f64,
    wind_ms: f64,
    days_since_storm: f64,
    sun: f64,
    rain_mm: f64,
}

impl Default for Sliders {
    fn default() -> Self {
        let CustomWeather {
            seed,
            storm_snowfall_mm,
            storm_temp_c,
            wind_ms,
            days_since_storm,
            sun,
            rain_mm,
        } = CustomWeather::default();
        Self {
            seed,
            storm_snowfall_mm,
            storm_temp_c,
            wind_ms,
            days_since_storm,
            sun,
            rain_mm,
        }
    }
}
