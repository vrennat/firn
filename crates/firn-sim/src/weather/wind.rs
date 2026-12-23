//! Wind scouring on windward slopes and wind-packed loading on lee slopes
//! (SPEC section 6.2).

use crate::math::{clamp, cos, fabs, fmax, fmin, sin};
use crate::snow::{Grain, Layer};

use super::energy::{C_ICE, DT_SEC, SiteCache};
use super::layers::{ColumnBuf, layer_enthalpy, merge_layers};
use super::{HeatLedger, MassLedger};

/// Effective exposure in `[-1, 1]`: `-1` is a loaded lee slope, `+1` is a
/// scoured windward ridge. `site.exposure` dominates; when it is near zero,
/// slope aspect relative to `wind_from` gives a gentle directional nudge.
#[inline]
pub fn effective_exposure(site: &SiteCache, wind_from: f64) -> f64 {
    let aspect_term =
        0.25 * (1.0 - fabs(site.exposure)) * sin(site.slope) * cos(site.aspect - wind_from);
    clamp(site.exposure + aspect_term, -1.0, 1.0)
}

/// Site-adjusted near-surface wind speed (m/s).
///
/// Sheltered terrain (`exposure <= 0`) sits in a calmer boundary layer than
/// ridge-top free-stream wind, while exposed ridges (`exposure > 0`) feel the
/// full wind and accelerate over the crest. Canopy further damps wind.
#[inline]
pub fn effective_wind(wind_ref: f64, site: &SiteCache, eff_exposure: f64) -> f64 {
    let open = fmax(wind_ref, 0.0) * (1.0 - 0.72 * site.canopy);
    let terrain_factor = if eff_exposure >= 0.0 {
        0.50 + 0.75 * eff_exposure
    } else {
        0.50 + 0.20 * eff_exposure
    };
    fmax(open * terrain_factor, 0.0)
}

/// Minimum wind speed (m/s) required to erode a given snow layer.
fn erosion_threshold(layer: &Layer) -> f64 {
    let grain_bonus = match layer.grain {
        Grain::Ice => 35.0,
        Grain::Crust => 22.0,
        Grain::Groomed => 18.0,
        Grain::WindPacked => 6.0,
        Grain::MeltForm => 12.0,
        Grain::SurfaceHoar => -1.5,
        _ => 0.0,
    };
    let wet_bonus = 18.0 * clamp(layer.water / 0.02, 0.0, 1.0);
    fmax(3.5, 4.5 + 8.5 * layer.bond + wet_bonus + grain_bonus)
}

/// Applies wind scouring on windward slopes and wind-slab loading on lee slopes.
/// Updates `MassLedger.wind` and `HeatLedger.wind` exactly.
pub fn apply_wind_transport(
    col: &mut ColumnBuf,
    wind_ref: f64,
    t_air: f64,
    is_snowing: bool,
    site: &SiteCache,
    eff_exposure: f64,
    mass_ledger: &mut MassLedger,
    heat_ledger: &mut HeatLedger,
) {
    let u_open = fmax(wind_ref, 0.0) * (1.0 - 0.80 * site.canopy);
    if u_open < 4.0 || fabs(eff_exposure) < 1e-4 {
        return;
    }

    if eff_exposure > 0.0 {
        // Scouring on windward slopes and ridges.
        let u_ridge = u_open * (1.0 + 0.35 * eff_exposure);
        let mut budget = 0.0;
        if col.len > 0 {
            let thresh = erosion_threshold(&col.layers[col.len - 1]);
            if u_ridge > thresh {
                let du = u_ridge - thresh;
                budget = 6.5e-6 * du * du * eff_exposure * DT_SEC;
            }
        }

        let mut scoured_any = false;
        while budget > 1e-9 && col.len > 0 {
            let idx = col.len - 1;
            let thresh = erosion_threshold(&col.layers[idx]);
            if u_ridge <= thresh {
                break;
            }
            let m = col.layers[idx].mass;
            if m <= budget + 1e-12 {
                let dh = layer_enthalpy(&col.layers[idx]);
                mass_ledger.wind -= m;
                heat_ledger.wind -= dh;
                budget -= m;
                col.len -= 1;
                scoured_any = true;
            } else {
                let frac = budget / m;
                let dh = layer_enthalpy(&col.layers[idx]) * frac;
                col.layers[idx].mass -= budget;
                mass_ledger.wind -= budget;
                heat_ledger.wind -= dh;
                budget = 0.0;
                scoured_any = true;
            }
        }

        // Wind-scoured surfaces compact and sinter slightly.
        if scoured_any && col.len > 0 {
            let top = &mut col.layers[col.len - 1];
            if !matches!(top.grain, Grain::Ice | Grain::Crust | Grain::Groomed) && top.water == 0.0
            {
                top.density = clamp(
                    fmax(top.density * 1.015, top.density + 3.0),
                    top.density,
                    380.0,
                );
                top.bond = fmin(top.bond + 0.02, 0.75);
                if top.density > 210.0 {
                    top.grain = Grain::WindPacked;
                }
            }
        }
    } else if u_open > 5.0 && t_air < 1.0 && (is_snowing || (!col.is_empty() && t_air < 0.0)) {
        // Loading on lee slopes with dense, bonded wind-packed snow.
        let avail = if is_snowing { 1.0 } else { 0.45 };
        let du = u_open - 5.0;
        let dm_drift = 9.0e-6 * du * du * (-eff_exposure) * avail * DT_SEC;
        if dm_drift <= 1e-12 {
            return;
        }

        let t_drift = fmin(t_air, 0.0);
        let rho_drift = clamp(250.0 + 7.0 * du, 250.0, 340.0);
        let drift_layer = Layer {
            mass: dm_drift,
            density: rho_drift,
            temperature: t_drift,
            water: 0.0,
            grain: Grain::WindPacked,
            grain_mm: 0.25,
            bond: 0.50,
            age: 0.0,
        };

        mass_ledger.wind += dm_drift;
        heat_ledger.wind += dm_drift * C_ICE * t_drift;

        if col.len > 0 {
            let top = &col.layers[col.len - 1];
            let minor_drift_during_snow =
                is_snowing && eff_exposure > -0.25 && top.water == 0.0 && top.age < 2.0;
            let matching_slab = top.grain == Grain::WindPacked
                && top.water == 0.0
                && fabs(top.density - rho_drift) < 65.0
                && top.thickness() + drift_layer.thickness() < 0.14;
            if minor_drift_during_snow || matching_slab {
                col.layers[col.len - 1] = merge_layers(top, &drift_layer);
                return;
            }
        }
        col.push(drift_layer);
    }
}
