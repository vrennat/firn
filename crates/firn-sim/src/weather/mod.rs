//! Weather that builds the snowpack before a run (SPEC sections 6.2 and 6.3).

use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::snow::{Layer, SnowColumn, SnowPreset};
use crate::terrain::SiteParams;

/// One hour of weather at `WeatherPreset::reference_elevation`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HourWeather {
    /// °C
    pub air: f64,
    /// Water equivalent, mm per hour.
    pub precip: f64,
    /// m/s
    pub wind: f64,
    /// Compass bearing the wind blows from, radians.
    pub wind_from: f64,
    /// 0 to 1.
    pub cloud: f64,
    /// 0 to 1.
    pub humidity: f64,
}

/// Snow already on the ground when the history begins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BasePack {
    /// Applies from this elevation up, m.
    pub from_elevation: f64,
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherPreset {
    pub name: String,
    pub summary: String,
    pub seed: u64,
    /// Sorted by `from_elevation`.
    pub base: Vec<BasePack>,
    /// Hourly, oldest first. The run starts at the end.
    pub hours: Vec<HourWeather>,
    pub reference_elevation: f64,
    /// Degrees north.
    pub latitude: f64,
    /// Day of year at the end of the history.
    pub day_of_year: u32,
    /// Local solar hour at the end of the history, 0 to 24. Sets the sun.
    pub run_hour: f64,
    /// Falling snow during the run, 0 to 1. Drawing only.
    pub falling_snow: f64,
    /// Fog and cloud during the run, 0 to 1. Drawing only.
    pub murk: f64,
}

/// Where the water went, kg/m². `start + snow + rain + wind = end + runoff`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MassLedger {
    pub start: f64,
    pub snowfall: f64,
    pub rain: f64,
    /// Positive on loaded slopes, negative on scoured ones.
    pub wind: f64,
    /// Vapour gained (hoar) or lost.
    pub vapour: f64,
    pub runoff: f64,
    pub end: f64,
}

/// Runs the history at one site.
///
/// Placeholder until stage 9: returns settled powder over a firm base.
pub fn build_column(_preset: &WeatherPreset, _site: &SiteParams) -> (SnowColumn, MassLedger) {
    let column = SnowPreset::ColdPowder.over_base(0.4, SnowPreset::FirmGroomed);
    let mass = column.mass();
    (
        column,
        MassLedger {
            start: mass,
            end: mass,
            ..MassLedger::default()
        },
    )
}

/// What a groomer leaves behind: the top half metre milled, packed and set.
///
/// Placeholder until stage 9.
pub fn groom(_column: &SnowColumn, _preset: &WeatherPreset) -> SnowColumn {
    SnowPreset::SoftGroomed.column(1.5)
}
