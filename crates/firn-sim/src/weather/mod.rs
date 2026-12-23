//! Weather that builds the snowpack before a run (SPEC sections 6.2 and 6.3).

pub mod energy;
pub mod layers;
pub mod presets;
pub mod wind;

use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::math::{clamp, fabs, fmax, fmin, lerp};
use crate::snow::{Grain, Layer, MAX_LAYERS, SnowColumn};
use crate::terrain::SiteParams;

use energy::{C_ICE, DT_HOURS, HourForcing, SiteCache, solve_heat_step};
use layers::{
    CAP, ColumnBuf, add_rain, add_snowfall, apply_vapour_and_hoar, layer_enthalpy, metamorphose,
    resolve_enthalpies_and_percolate, settle,
};
use wind::{apply_wind_transport, effective_exposure, effective_wind};

pub use presets::{CustomWeather, custom, presets};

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

/// Where the water went, kg/m². `start + snowfall + rain + wind + vapour = end + runoff`.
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

impl MassLedger {
    /// Relative closure error `|in - out| / max(total_scale, 1.0)`.
    pub fn relative_error(&self) -> f64 {
        let lhs = self.start + self.snowfall + self.rain + self.wind + self.vapour;
        let rhs = self.end + self.runoff;
        let scale = fmax(
            fabs(self.start)
                + fabs(self.snowfall)
                + fabs(self.rain)
                + fabs(self.wind)
                + fabs(self.vapour)
                + fabs(self.end)
                + fabs(self.runoff),
            1.0,
        );
        fabs(lhs - rhs) / scale
    }
}

/// Internal heat accounting relative to dry ice at 0 °C, J/m².
/// `start + surface + ground + precip + wind + vapour = end + runoff`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HeatLedger {
    pub start: f64,
    pub surface: f64,
    pub ground: f64,
    pub precip: f64,
    pub wind: f64,
    pub vapour: f64,
    pub runoff: f64,
    pub end: f64,
}

impl HeatLedger {
    /// Relative closure error `|in - out| / max(total_energy_scale, 1.0)`.
    pub fn relative_error(&self) -> f64 {
        let lhs = self.start + self.surface + self.ground + self.precip + self.wind + self.vapour;
        let rhs = self.end + self.runoff;
        let scale = fmax(
            fabs(self.start)
                + fabs(self.surface)
                + fabs(self.ground)
                + fabs(self.precip)
                + fabs(self.wind)
                + fabs(self.vapour)
                + fabs(self.end)
                + fabs(self.runoff),
            1.0,
        );
        fabs(lhs - rhs) / scale
    }
}

/// Picks the initial snow layers for `elevation` from the preset's sorted bands.
fn select_base(preset: &WeatherPreset, elevation: f64) -> &[Layer] {
    let mut chosen: Option<&[Layer]> = None;
    for band in &preset.base {
        if band.from_elevation <= elevation {
            chosen = Some(band.layers.as_slice());
        } else {
            break;
        }
    }
    chosen.unwrap_or(&[])
}

/// Runs the history at one site, returning the final snowpack and mass ledger.
pub fn build_column(preset: &WeatherPreset, site: &SiteParams) -> (SnowColumn, MassLedger) {
    let (column, mass, _heat) = build_column_with_heat(preset, site);
    (column, mass)
}

/// Runs the history at one site, returning the final snowpack along with both
/// the mass and internal heat ledgers.
pub fn build_column_with_heat(
    preset: &WeatherPreset,
    site: &SiteParams,
) -> (SnowColumn, MassLedger, HeatLedger) {
    let site_cache = SiteCache::new(site, preset.reference_elevation, preset.latitude);
    let mut col = ColumnBuf::from_slice(select_base(preset, site.elevation));

    let mut mass_ledger = MassLedger {
        start: col.total_mass(),
        ..MassLedger::default()
    };
    let mut heat_ledger = HeatLedger {
        start: col.total_enthalpy(),
        ..HeatLedger::default()
    };

    let n_hours = preset.hours.len();
    let end_day = preset.day_of_year as f64;
    let end_hour = preset.run_hour;

    let mut enthalpies = [0.0; CAP];
    let mut prev_water = [0.0; CAP];

    for (hour_idx, hw) in preset.hours.iter().enumerate() {
        let hours_before_end = (n_hours - hour_idx) as f64;
        let abs_hour_start = end_hour - hours_before_end;
        let day_of_year = end_day - (hours_before_end / 24.0);

        let eff_exp = effective_exposure(&site_cache, hw.wind_from);
        let u_eff = effective_wind(hw.wind, &site_cache, eff_exp);
        let forcing = HourForcing::new(hw, &site_cache, day_of_year, u_eff);

        let precip_step = fmax(hw.precip, 0.0) * site_cache.precip_scale * DT_HOURS;
        let snow_frac = clamp((1.5 - forcing.t_air) / 1.5, 0.0, 1.0);
        let dm_snow = precip_step * snow_frac;
        let dm_rain = precip_step * (1.0 - snow_frac);
        let lee_wind_pack = eff_exp < -0.30 && hw.wind * (1.0 - 0.72 * site_cache.canopy) > 6.0;

        for sub in 0..4 {
            let solar_hour =
                ((abs_hour_start + (sub as f64 + 0.5) * DT_HOURS) % 24.0 + 24.0) % 24.0;

            if dm_snow > 0.0 {
                add_snowfall(
                    &mut col,
                    dm_snow,
                    forcing.t_air,
                    u_eff,
                    lee_wind_pack,
                    &mut mass_ledger,
                    &mut heat_ledger,
                );
            }
            if dm_rain > 0.0 {
                add_rain(
                    &mut col,
                    dm_rain,
                    forcing.t_air,
                    &mut mass_ledger,
                    &mut heat_ledger,
                );
            }

            apply_wind_transport(
                &mut col,
                hw.wind,
                forcing.t_air,
                dm_snow > 0.0,
                &site_cache,
                eff_exp,
                &mut mass_ledger,
                &mut heat_ledger,
            );

            if !col.is_empty() {
                // Keep the top ~11 kg/m² (2.5-6 cm depending on density)
                // resolved when the surface is near melting or refreezing, so
                // melt-freeze crusts (1-4 cm) and spring corn (2-6 cm) resolve
                // cleanly.
                let top = col.layers[col.len - 1];
                let target_dz = clamp(11.0 / fmax(top.density, 120.0), 0.025, 0.065);
                if top.thickness() > target_dz * 1.45 && (top.temperature > -3.5 || top.water > 0.0)
                {
                    col.ensure_surface_resolution(target_dz * 1.45, target_dz);
                }

                for i in 0..col.len {
                    prev_water[i] = col.layers[i].water;
                }

                let outcome =
                    solve_heat_step(&col, &forcing, &site_cache, solar_hour, &mut enthalpies);
                heat_ledger.surface += outcome.surface_heat;
                heat_ledger.ground += outcome.ground_heat;

                apply_vapour_and_hoar(
                    &mut col,
                    &mut enthalpies,
                    outcome.dm_vapour,
                    outcome.t_surface,
                    outcome.sw_in,
                    forcing.cloud,
                    forcing.humidity,
                    site_cache.canopy,
                    forcing.u_eff,
                    eff_exp,
                    &mut mass_ledger,
                    &mut heat_ledger,
                );

                // Ensure newly pushed hoar layer has `prev_water = 0`.
                if col.len > 0 {
                    prev_water[col.len - 1] = col.layers[col.len - 1].water;
                }

                resolve_enthalpies_and_percolate(
                    &mut col,
                    &enthalpies,
                    &prev_water,
                    0.0,
                    0.0,
                    false,
                    &mut mass_ledger,
                    &mut heat_ledger,
                );

                settle(&mut col);
                metamorphose(&mut col, u_eff);
                col.compact_similar();
                col.enforce_max_layers(MAX_LAYERS);
            }
        }
    }

    col.enforce_max_layers(MAX_LAYERS);
    mass_ledger.end = col.total_mass();
    heat_ledger.end = col.total_enthalpy();

    (col.into_column(), mass_ledger, heat_ledger)
}

/// What a groomer leaves behind: the top ~0.5 m milled, packed to 380–520 kg/m³
/// by temperature and wetness (`Grain::Groomed`), then exposed to the preset's
/// last night so it sets up.
pub fn groom(column: &SnowColumn, preset: &WeatherPreset) -> SnowColumn {
    if column.layers.is_empty() {
        return SnowColumn::default();
    }

    // Mill at least 0.50 m, and in deep light powder mill down until at least
    // 110 kg/m² is processed (up to 0.75 m), just as a snowcat compacts fresh
    // storm snow down to the firm base.
    const MIN_MILL_DEPTH: f64 = 0.50;
    const MAX_MILL_DEPTH: f64 = 0.75;
    const MIN_MILL_MASS: f64 = 110.0;

    // Partition column into untouched base below milled depth and milled top.
    let mut base_layers: Vec<Layer> = Vec::new();
    let mut milled_mass = 0.0;
    let mut milled_vol = 0.0;
    let mut milled_h = 0.0;
    let mut milled_water_mass = 0.0;

    // Inspect original surface state before milling.
    let orig_top = *column.layers.last().unwrap();
    let mut orig_thaw_depth = 0.0;
    let mut orig_thaw_water = 0.0;
    for l in column.layers.iter().rev() {
        if l.water > 0.012 {
            orig_thaw_depth += l.thickness();
            orig_thaw_water = fmax(orig_thaw_water, l.water);
        } else {
            break;
        }
    }

    // Determine target milling depth: 0.50 m on dense snow, deeper in light
    // powder so the groomer compacts through loose powder onto the base.
    let mut mill_depth = MIN_MILL_DEPTH;
    {
        let mut d = 0.0;
        let mut m = 0.0;
        for l in column.layers.iter().rev() {
            let dz = l.thickness();
            if d + dz <= MIN_MILL_DEPTH {
                d += dz;
                m += l.mass;
            } else {
                let rem_d = fmax(MIN_MILL_DEPTH - d, 0.0);
                m += l.density * rem_d;
                d = MIN_MILL_DEPTH;
                if m < MIN_MILL_MASS {
                    let extra_dz = fmin(dz - rem_d, MAX_MILL_DEPTH - d);
                    let need_dz = (MIN_MILL_MASS - m) / fmax(l.density, 50.0);
                    let add_dz = fmin(extra_dz, need_dz);
                    d += add_dz;
                    m += l.density * add_dz;
                    mill_depth = d;
                    if m >= MIN_MILL_MASS || d >= MAX_MILL_DEPTH {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
    }

    let mut remaining = mill_depth;

    // Walk from surface downward to slice off the top `MILL_DEPTH`.
    let mut split_idx = column.layers.len();
    let mut split_keep_frac = 0.0;
    for (idx, l) in column.layers.iter().enumerate().rev() {
        let dz = l.thickness();
        if remaining >= dz - 1e-9 {
            milled_mass += l.mass;
            milled_vol += dz;
            milled_h += layer_enthalpy(l);
            milled_water_mass += l.mass * l.water;
            remaining -= dz;
            split_idx = idx;
            split_keep_frac = 0.0;
            if remaining <= 1e-9 {
                break;
            }
        } else {
            let take_frac = remaining / dz;
            milled_mass += l.mass * take_frac;
            milled_vol += remaining;
            milled_h += layer_enthalpy(l) * take_frac;
            milled_water_mass += l.mass * l.water * take_frac;
            split_idx = idx;
            split_keep_frac = 1.0 - take_frac;
            break;
        }
    }

    for (idx, l) in column.layers.iter().enumerate() {
        if idx < split_idx {
            base_layers.push(*l);
        } else if idx == split_idx && split_keep_frac > 1e-6 {
            let mut kept = *l;
            kept.mass *= split_keep_frac;
            base_layers.push(kept);
        }
    }

    if milled_mass <= 1e-9 {
        return column.clone();
    }

    let mean_rho = milled_mass / fmax(milled_vol, 1e-6);
    let mean_w = milled_water_mass / milled_mass;
    let mean_t = if milled_h <= 0.0 {
        milled_h / (milled_mass * C_ICE)
    } else {
        0.0
    };

    // Inspect the preset's weather history for rain-before-freeze and the last night.
    let (rain_before_freeze, last_night_start, last_night_end, night_min_air) =
        analyze_last_night(preset);

    let boilerplate_freeze = (rain_before_freeze > 3.0 && night_min_air < -3.0)
        || (orig_top.grain == Grain::Ice && orig_top.temperature < -1.0);
    let sun_thawed_surface =
        orig_thaw_depth > 0.008 && orig_thaw_water > 0.015 && !boilerplate_freeze;

    // Tiller + finisher packing density depends on incoming snow density,
    // temperature and wetness:
    // - cold low-density powder -> 410-460 kg/m³ (soft to firm groomed)
    // - dense cold old pack -> 480-520 kg/m³ (firm to hardpack)
    // - rain-soaked freeze -> > 580 kg/m³ (ice-like boilerplate)
    let density_from_rho = lerp(428.0, 515.0, clamp((mean_rho - 90.0) / 340.0, 0.0, 1.0));
    let temp_bonus = lerp(-10.0, 18.0, clamp((mean_t + 12.0) / 12.0, 0.0, 1.0));
    let wet_bonus = 60.0 * clamp(mean_w / 0.05, 0.0, 1.0);
    let packed_rho = if boilerplate_freeze {
        clamp(fmax(density_from_rho + 120.0, 600.0), 590.0, 660.0)
    } else {
        clamp(density_from_rho + temp_bonus + wet_bonus, 380.0, 520.0)
    };

    // Build milled slab as a deeper tilled body plus a 4 cm finished top layer
    // so night-time radiative cooling and sintering resolve the surface cleanly.
    let mut col = ColumnBuf::from_slice(&base_layers);
    let total_milled_dz = milled_mass / packed_rho;
    let surf_dz = fmin(0.04, total_milled_dz * 0.4);
    let surf_frac = clamp(surf_dz / fmax(total_milled_dz, 1e-6), 0.1, 1.0);
    let body_mass = milled_mass * (1.0 - surf_frac);
    let surf_mass = milled_mass * surf_frac;

    let init_grain = if boilerplate_freeze {
        Grain::Ice
    } else {
        Grain::Groomed
    };
    let init_t = if sun_thawed_surface {
        // The slab was frozen overnight before morning sun warmed the surface.
        fmin(mean_t, -2.5)
    } else {
        mean_t
    };
    let init_w = if sun_thawed_surface || boilerplate_freeze {
        0.0
    } else {
        mean_w
    };
    let init_bond = if boilerplate_freeze { 0.92 } else { 0.55 };

    if body_mass > 1e-9 {
        col.push(Layer {
            mass: body_mass,
            density: packed_rho,
            temperature: init_t,
            water: init_w,
            grain: if boilerplate_freeze {
                Grain::Groomed
            } else {
                init_grain
            },
            grain_mm: 0.45,
            bond: init_bond,
            age: 0.0,
        });
    }
    col.push(Layer {
        mass: surf_mass,
        density: packed_rho,
        temperature: init_t,
        water: init_w,
        grain: init_grain,
        grain_mm: if boilerplate_freeze { 1.8 } else { 0.40 },
        bond: init_bond,
        age: 0.0,
    });

    // Expose the freshly groomed column to the preset's last night so it cools
    // and sinters into set-up corduroy (or freezes solid on Boilerplate).
    let site = SiteParams {
        elevation: preset.reference_elevation,
        slope: 0.20,
        aspect: 0.0,
        exposure: 0.0,
        canopy: 0.0,
    };
    let site_cache = SiteCache::new(&site, preset.reference_elevation, preset.latitude);
    let mut mass_ledger = MassLedger::default();
    let mut heat_ledger = HeatLedger::default();
    let mut enthalpies = [0.0; CAP];
    let mut prev_water = [0.0; CAP];

    let n_hours = preset.hours.len();
    for hour_idx in last_night_start..last_night_end {
        let hw = preset.hours[hour_idx];
        let hours_before_end = (n_hours - hour_idx) as f64;
        let abs_hour_start = preset.run_hour - hours_before_end;
        let day_of_year = preset.day_of_year as f64 - (hours_before_end / 24.0);
        let u_eff = effective_wind(hw.wind, &site_cache, 0.0);
        let forcing = HourForcing::new(&hw, &site_cache, day_of_year, u_eff);

        for sub in 0..4 {
            let solar_hour =
                ((abs_hour_start + (sub as f64 + 0.5) * DT_HOURS) % 24.0 + 24.0) % 24.0;
            for i in 0..col.len {
                prev_water[i] = col.layers[i].water;
            }
            let _outcome =
                solve_heat_step(&col, &forcing, &site_cache, solar_hour, &mut enthalpies);
            resolve_enthalpies_and_percolate(
                &mut col,
                &enthalpies,
                &prev_water,
                0.0,
                0.0,
                false,
                &mut mass_ledger,
                &mut heat_ledger,
            );
            settle(&mut col);
            metamorphose(&mut col, u_eff);
        }
    }

    // Re-apply daytime surface thaw if the input column came from a sunny
    // aspect that thawed between last night's grooming and the run hour.
    if sun_thawed_surface && col.len > 0 {
        let top = &mut col.layers[col.len - 1];
        top.temperature = 0.0;
        top.water = clamp(orig_thaw_water, 0.025, 0.08);
        top.density = clamp(top.density * 0.94, 420.0, 470.0);
        top.grain = Grain::Groomed;
        top.bond = clamp(0.42 - 2.0 * top.water, 0.20, 0.45);
        top.grain_mm = 1.4;
    } else if boilerplate_freeze && col.len > 0 {
        let top = &mut col.layers[col.len - 1];
        top.grain = Grain::Ice;
        top.density = clamp(fmax(top.density, 600.0), 590.0, 680.0);
        top.bond = 1.0;
        top.water = 0.0;
        top.temperature = fmin(top.temperature, -2.0);
    } else if col.len > 0 {
        // Keep top layer distinctly `Grain::Groomed` even if mild settlement
        // occurred, and clamp into realistic groomed bounds.
        let top = &mut col.layers[col.len - 1];
        top.grain = Grain::Groomed;
        top.density = clamp(top.density, 390.0, 540.0);
    }

    col.enforce_max_layers(MAX_LAYERS);
    col.into_column()
}

/// Scans `preset.hours` for total rain prior to the final freeze and locates
/// the last overnight window (~8–10 dark hours before the final morning).
fn analyze_last_night(preset: &WeatherPreset) -> (f64, usize, usize, f64) {
    let n = preset.hours.len();
    if n == 0 {
        return (0.0, 0, 0, -5.0);
    }

    let mut rain_total = 0.0;
    for hw in &preset.hours {
        if hw.air > 1.0 && hw.precip > 0.0 {
            let rain_frac = clamp((hw.air - 0.0) / 1.5, 0.0, 1.0);
            rain_total += hw.precip * rain_frac;
        }
    }

    // Find the last overnight stretch (local solar hour between 20:00 and 06:00).
    let mut night_end = n;
    let mut night_start = n.saturating_sub(8);
    let mut found_night = false;

    for i in (0..n).rev() {
        let hours_before_end = (n - i) as f64;
        let hod = ((preset.run_hour - hours_before_end) % 24.0 + 24.0) % 24.0;
        let is_night = !(6.0..20.0).contains(&hod);
        if is_night {
            if !found_night {
                night_end = i + 1;
                found_night = true;
            }
            night_start = i;
        } else if found_night {
            break;
        }
    }

    let mut min_air = f64::INFINITY;
    for hw in &preset.hours[night_start..night_end] {
        min_air = fmin(min_air, hw.air);
    }
    if !min_air.is_finite() {
        min_air = preset.hours[n - 1].air;
    }

    (rain_total, night_start, night_end, min_air)
}
