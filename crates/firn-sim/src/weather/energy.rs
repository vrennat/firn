//! Surface energy balance and implicit 1D heat conduction (SPEC section 6.2).
//!
//! All energy fluxes are in W/m² of map area (or J/m² over a step) and all
//! temperatures are in °C unless suffixed `_k` for Kelvin.

use crate::math::{PI, clamp, cos, exp, fabs, fmax, fmin, sin, sqrt};
use crate::snow::{Grain, Layer};
use crate::terrain::SiteParams;

use super::HourWeather;
use super::layers::{CAP, ColumnBuf, layer_enthalpy};

/// Simulation substep, seconds (15 minutes).
pub const DT_SEC: f64 = 900.0;
/// Simulation substep, hours.
pub const DT_HOURS: f64 = 0.25;

/// Specific heat of ice, J/(kg·K).
pub const C_ICE: f64 = 2108.0;
/// Specific heat of liquid water, J/(kg·K).
pub const C_WATER: f64 = 4186.0;
/// Latent heat of fusion, J/kg.
pub const L_F: f64 = 334_000.0;
/// Latent heat of sublimation, J/kg.
pub const L_S: f64 = 2_834_000.0;
/// Specific heat of dry air at constant pressure, J/(kg·K).
const C_P_AIR: f64 = 1005.0;
/// Stefan-Boltzmann constant, W/(m²·K⁴).
const SIGMA_SB: f64 = 5.670_374_419e-8;
/// Freezing point in Kelvin.
const T_KELVIN: f64 = 273.15;
/// Solar constant, W/m².
const SOLAR_CONST: f64 = 1361.0;
/// Standard atmospheric temperature lapse rate, °C/m.
pub const LAPSE_RATE: f64 = 0.0065;
/// Snow long-wave emissivity.
const EPS_SNOW: f64 = 0.98;
/// Ground boundary temperature under alpine snowpack, °C.
pub const T_GROUND: f64 = 0.0;
/// Thermal resistance of upper soil layer beneath the snowpack, m²·K/W.
const R_GROUND: f64 = 0.5;
/// Shortwave e-folding extinction depth for the penetrating visible share, m.
const SW_EXT_DEPTH: f64 = 0.02;
/// Fraction of absorbed shortwave deposited directly at the snow surface
/// (near-infrared plus shallow visible absorption).
const SW_SURFACE_SHARE: f64 = 0.85;

/// Precomputed site geometry and atmospheric constants for one column build.
#[derive(Clone, Copy, Debug)]
pub struct SiteCache {
    pub sin_lat: f64,
    pub cos_lat: f64,
    /// Slope outward unit normal in (East, North, Up).
    pub n_east: f64,
    pub n_north: f64,
    pub n_up: f64,
    /// Sky view factor `0.5 * (1 + cos(slope))`.
    pub svf: f64,
    /// Elevation pressure ratio `exp(-z / 8400)`.
    pub pressure_ratio: f64,
    /// Air density at site elevation, kg/m³.
    pub rho_air: f64,
    /// Air pressure at site elevation, Pa.
    pub p_air: f64,
    /// Shortwave canopy transmission factor.
    pub tau_canopy: f64,
    /// Orographic precipitation multiplier relative to reference elevation.
    pub precip_scale: f64,
    /// Temperature offset from reference elevation, °C.
    pub temp_offset: f64,
    /// Canopy fraction clamped to `[0, 1]`.
    pub canopy: f64,
    /// Slope angle, radians.
    pub slope: f64,
    /// Aspect angle, radians.
    pub aspect: f64,
    /// Wind exposure `[-1, 1]`.
    pub exposure: f64,
}

impl SiteCache {
    pub fn new(site: &SiteParams, reference_elevation: f64, latitude_deg: f64) -> Self {
        let lat = latitude_deg * (PI / 180.0);
        let slope = clamp(site.slope, 0.0, 1.45);
        let sin_s = sin(slope);
        let cos_s = cos(slope);
        let pressure_ratio = exp(-fmax(site.elevation, 0.0) / 8400.0);
        let dz = site.elevation - reference_elevation;
        let canopy = clamp(site.canopy, 0.0, 1.0);
        Self {
            sin_lat: sin(lat),
            cos_lat: cos(lat),
            n_east: sin_s * sin(site.aspect),
            n_north: sin_s * cos(site.aspect),
            n_up: cos_s,
            svf: 0.5 * (1.0 + cos_s),
            pressure_ratio,
            rho_air: 1.225 * pressure_ratio,
            p_air: 101_325.0 * pressure_ratio,
            tau_canopy: 1.0 - 0.80 * canopy,
            precip_scale: clamp(1.0 + 0.00055 * dz, 0.25, 2.5),
            temp_offset: -LAPSE_RATE * dz,
            canopy,
            slope,
            aspect: site.aspect,
            exposure: clamp(site.exposure, -1.0, 1.0),
        }
    }
}

/// Hourly atmospheric forcing precomputed once per hour (4 substeps).
#[derive(Clone, Copy, Debug)]
pub struct HourForcing {
    pub t_air: f64,
    pub cloud: f64,
    pub humidity: f64,
    pub u_eff: f64,
    pub lw_in: f64,
    pub q_air: f64,
    pub sin_dec: f64,
    pub cos_dec: f64,
}

impl HourForcing {
    pub fn new(h: &HourWeather, site: &SiteCache, day_of_year: f64, u_eff: f64) -> Self {
        let t_air = h.air + site.temp_offset;
        let cloud = clamp(h.cloud, 0.0, 1.0);
        let humidity = clamp(h.humidity, 0.05, 1.0);
        let e_air = humidity * e_sat_water(t_air);
        let e_hpa = e_air * 0.01;

        let eps_clear = clamp(0.60 + 0.048 * sqrt(fmax(e_hpa, 0.0)), 0.55, 0.88);
        let eps_sky = eps_clear * (1.0 - cloud * cloud) + 0.96 * (cloud * cloud);
        let eps_open = site.svf * eps_sky + (1.0 - site.svf) * 0.95;
        let eps_eff = (1.0 - site.canopy) * eps_open + site.canopy * 0.96;

        let t_k = t_air + T_KELVIN;
        let t_k2 = t_k * t_k;
        let lw_in = EPS_SNOW * eps_eff * SIGMA_SB * (t_k2 * t_k2);

        let q_air = 0.622 * e_air / fmax(site.p_air - 0.378 * e_air, 1000.0);

        let dec = (23.44 * PI / 180.0) * sin(2.0 * PI * (day_of_year - 81.0) / 365.0);
        Self {
            t_air,
            cloud,
            humidity,
            u_eff,
            lw_in,
            q_air,
            sin_dec: sin(dec),
            cos_dec: cos(dec),
        }
    }
}

/// Saturation vapour pressure over liquid water, Pa (Magnus).
#[inline]
pub fn e_sat_water(t_c: f64) -> f64 {
    610.94 * exp(17.625 * t_c / (t_c + 243.04))
}

/// Saturation vapour pressure over ice, Pa (Magnus).
#[inline]
pub fn e_sat_ice(t_c: f64) -> f64 {
    611.2 * exp(22.46 * t_c / (t_c + 272.62))
}

/// Derivative `de_sat_ice / dT`, Pa/K.
#[inline]
fn de_sat_ice_dt(t_c: f64, e_ice: f64) -> f64 {
    let denom = t_c + 272.62;
    e_ice * (22.46 * 272.62) / (denom * denom)
}

/// Effective thermal conductivity of snow, W/(m·K) (Calonne et al. 2011).
#[inline]
pub fn thermal_conductivity(density: f64) -> f64 {
    let rho = clamp(density, 40.0, 917.0);
    fmax(2.5e-6 * rho * rho - 1.23e-4 * rho + 0.024, 0.024)
}

/// Broadband snow albedo from surface grain type, wetness and age.
pub fn surface_albedo(top: &Layer) -> f64 {
    let age_decay = 1.0 - exp(-top.age / 96.0);
    let base = match top.grain {
        Grain::New => 0.86 - 0.07 * age_decay,
        Grain::Decomposing => 0.82 - 0.06 * age_decay,
        Grain::SurfaceHoar => 0.86,
        Grain::WindPacked => 0.80 - 0.06 * age_decay,
        Grain::Rounded | Grain::Faceted | Grain::DepthHoar => 0.76 - 0.06 * age_decay,
        Grain::Groomed => 0.74 - 0.06 * age_decay,
        Grain::Crust => 0.72,
        Grain::MeltForm => 0.65 - 0.7 * top.water,
        Grain::Ice => 0.48,
    };
    let wet_drop = if matches!(top.grain, Grain::MeltForm) {
        0.0
    } else {
        0.5 * top.water
    };
    clamp(base - wet_drop, 0.35, 0.90)
}

/// Incoming shortwave radiation on the slope (direct + diffuse), W/m².
pub fn shortwave_in(forcing: &HourForcing, site: &SiteCache, solar_hour: f64) -> f64 {
    let omega = (PI / 12.0) * (solar_hour - 12.0);
    let sin_w = sin(omega);
    let cos_w = cos(omega);

    let s_u = site.sin_lat * forcing.sin_dec + site.cos_lat * forcing.cos_dec * cos_w;
    if s_u <= 0.01 {
        return 0.0;
    }

    let s_e = -forcing.cos_dec * sin_w;
    let s_n = site.cos_lat * forcing.sin_dec - site.sin_lat * forcing.cos_dec * cos_w;

    let cos_i = fmax(
        0.0,
        s_e * site.n_east + s_n * site.n_north + s_u * site.n_up,
    );

    // Optical air mass scaled by elevation pressure ratio.
    let air_mass = site.pressure_ratio / fmax(s_u + 0.05, 0.08);
    // Clear-sky beam transmittance (~0.75^air_mass = exp(-0.2877 * air_mass)).
    let tau_beam = exp(-0.2877 * air_mass);

    let c = forcing.cloud;
    let cloud_beam = fmax(0.0, 1.0 - c * sqrt(c));
    let i_beam = SOLAR_CONST * tau_beam * cloud_beam;

    // Clear-sky Rayleigh diffuse plus cloud-scattered diffuse.
    let i_diff_clear = 0.12 * SOLAR_CONST * s_u * (0.85 + 0.15 * site.pressure_ratio);
    let i_diff_cloud = 0.28 * SOLAR_CONST * s_u * c * (1.0 - 0.55 * c);
    let i_diff = i_diff_clear * (1.0 - 0.6 * c) + i_diff_cloud;

    site.tau_canopy * (i_beam * cos_i + i_diff * site.svf)
}

/// Result of one implicit thermal step.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeatStepOutcome {
    /// Net surface heat flux into the snowpack over the step, J/m².
    pub surface_heat: f64,
    /// Ground heat flux into the base of the snowpack over the step, J/m².
    pub ground_heat: f64,
    /// Vapour mass flux onto (+) or off (-) the surface over the step, kg/m².
    pub dm_vapour: f64,
    /// Incoming shortwave radiation on the slope, W/m².
    pub sw_in: f64,
    /// Solved surface temperature at end of step, °C.
    pub t_surface: f64,
}

/// Solves implicit heat conduction and surface energy balance for one 15-min step.
///
/// Updates `enthalpies[0..n]` in place so that
/// `sum(enthalpies) - sum(old_enthalpies) == surface_heat + ground_heat`
/// to machine precision.
pub fn solve_heat_step(
    col: &ColumnBuf,
    forcing: &HourForcing,
    site: &SiteCache,
    solar_hour: f64,
    enthalpies: &mut [f64; CAP],
) -> HeatStepOutcome {
    let n = col.len;
    if n == 0 {
        return HeatStepOutcome::default();
    }

    let top = &col.layers[n - 1];
    let sw_in = shortwave_in(forcing, site, solar_hour);
    let albedo = surface_albedo(top);
    let sw_net = (1.0 - albedo) * sw_in;

    // Most absorbed shortwave (near-IR + shallow visible) heats the surface
    // layer directly; the remaining visible fraction decays exponentially with
    // depth so 100% of `sw_net` enters the snowpack.
    let mut sw_abs = [0.0; CAP];
    let mut depth_from_top = 0.0;
    let mut remaining = 1.0 - SW_SURFACE_SHARE;
    for i in (0..n).rev() {
        let dz = col.layers[i].thickness();
        let pen = if i == 0 {
            remaining
        } else {
            let next_trans = (1.0 - SW_SURFACE_SHARE) * exp(-(depth_from_top + dz) / SW_EXT_DEPTH);
            let frac = fmax(0.0, remaining - next_trans);
            remaining = next_trans;
            frac
        };
        let surf = if i + 1 == n { SW_SURFACE_SHARE } else { 0.0 };
        sw_abs[i] = (surf + pen) * sw_net * DT_SEC;
        depth_from_top += dz;
    }

    // Layer thermal resistances and interface conductances.
    let mut r_half = [0.0; CAP];
    let mut cap_c = [0.0; CAP];
    let mut h_old = [0.0; CAP];
    let mut t_ref = [0.0; CAP];
    for i in 0..n {
        let l = &col.layers[i];
        let k = thermal_conductivity(l.density);
        r_half[i] = 0.5 * l.thickness() / k;
        cap_c[i] = l.mass * C_ICE;
        h_old[i] = layer_enthalpy(l);
        t_ref[i] = l.temperature;
    }

    let g_ground = 1.0 / (R_GROUND + r_half[0]);
    let mut g_iface = [0.0; CAP];
    for i in 0..(n - 1) {
        g_iface[i] = 1.0 / (r_half[i] + r_half[i + 1]);
    }

    // Linearize surface non-SW heat flux around `t_s0`:
    //   Q_surf_non_sw(T) = q_const - q_slope * T
    let t_s0 = top.temperature;
    let t_s0_k = t_s0 + T_KELVIN;
    let t_s0_k2 = t_s0_k * t_s0_k;
    let lw_out_0 = EPS_SNOW * SIGMA_SB * (t_s0_k2 * t_s0_k2);
    let dlw_dt = 4.0 * EPS_SNOW * SIGMA_SB * (t_s0_k2 * t_s0_k);

    // Bulk turbulent exchange with Richardson-like stability damping.
    // Over snow (roughness z0 ~ 1-2 mm at 2 m), neutral C_H ~ 0.0034.
    let u_mix = fmax(forcing.u_eff, 0.45);
    let dt_stab = fmax(forcing.t_air - t_s0, 0.0);
    let stability = 1.0 / (1.0 + 0.06 * dt_stab / (u_mix * u_mix + 0.6));
    let c_h = 0.0034 * stability;
    let k_h = site.rho_air * C_P_AIR * c_h * u_mix;
    let k_e_mass = site.rho_air * c_h * u_mix;

    let e_s0 = e_sat_ice(t_s0);
    let de_s0 = de_sat_ice_dt(t_s0, e_s0);
    let inv_p = 0.622 / fmax(site.p_air - 0.378 * e_s0, 1000.0);
    let q_s0 = e_s0 * inv_p;
    let dq_s_dt = de_s0 * inv_p;

    // Q_H(T) = k_h * (T_air - T)
    // Q_E(T) = L_S * k_e_mass * (q_air - (q_s0 + dq_s_dt * (T - t_s0)))
    let q_e_0 = L_S * k_e_mass * (forcing.q_air - q_s0);
    let dq_e_dt = L_S * k_e_mass * dq_s_dt;

    // Linearized surface flux at temperature T (excluding shortwave):
    //   Q_non_sw(T) = q0 - q_slope * T
    let q_slope = dlw_dt + k_h + dq_e_dt;
    let q0 =
        forcing.lw_in - lw_out_0 + dlw_dt * t_s0 + k_h * forcing.t_air + q_e_0 + dq_e_dt * t_s0;

    // Phase-change pinning: layers with `0 < H < m * L_F` stay at T = 0 °C.
    let mut pinned = [false; CAP];
    for i in 0..n {
        pinned[i] = h_old[i] > 0.0;
    }

    let mut t_new = t_ref;
    let mut a = [0.0; CAP];
    let mut b = [0.0; CAP];
    let mut c = [0.0; CAP];
    let mut d = [0.0; CAP];

    for _iter in 0..4 {
        for i in 0..n {
            if pinned[i] {
                a[i] = 0.0;
                b[i] = 1.0;
                c[i] = 0.0;
                d[i] = 0.0;
                continue;
            }
            let g_below = if i == 0 { g_ground } else { g_iface[i - 1] };
            let g_above = if i + 1 == n { 0.0 } else { g_iface[i] };

            a[i] = if i == 0 { 0.0 } else { -g_below * DT_SEC };
            c[i] = if i + 1 == n { 0.0 } else { -g_above * DT_SEC };

            let mut diag = cap_c[i] + (g_below + g_above) * DT_SEC;
            let mut rhs = h_old[i] + sw_abs[i];
            if i == 0 {
                rhs += g_ground * T_GROUND * DT_SEC;
            }
            if i + 1 == n {
                diag += q_slope * DT_SEC;
                rhs += q0 * DT_SEC;
            }
            b[i] = diag;
            d[i] = rhs;
        }

        thomas_solve(n, &a, &b, &c, &d, &mut t_new);

        // Check whether any layer's phase-change pin status should flip.
        let mut changed = false;
        for i in 0..n {
            let f_below = if i == 0 {
                g_ground * (T_GROUND - t_new[0]) * DT_SEC
            } else {
                g_iface[i - 1] * (t_new[i - 1] - t_new[i]) * DT_SEC
            };
            let f_above = if i + 1 == n {
                (q0 - q_slope * t_new[n - 1]) * DT_SEC
            } else {
                g_iface[i] * (t_new[i + 1] - t_new[i]) * DT_SEC
            };
            let h_trial = h_old[i] + sw_abs[i] + f_below + f_above;
            let want_pin = h_trial > 0.0;
            if want_pin != pinned[i] {
                pinned[i] = want_pin;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Apply exact telescoping fluxes using final `t_new` so energy conservation
    // closes to machine precision regardless of iteration count.
    let f_ground = g_ground * (T_GROUND - t_new[0]) * DT_SEC;
    let f_surf_non_sw = (q0 - q_slope * t_new[n - 1]) * DT_SEC;

    for i in 0..n {
        let f_below = if i == 0 {
            f_ground
        } else {
            g_iface[i - 1] * (t_new[i - 1] - t_new[i]) * DT_SEC
        };
        let f_above = if i + 1 == n {
            f_surf_non_sw
        } else {
            g_iface[i] * (t_new[i + 1] - t_new[i]) * DT_SEC
        };
        enthalpies[i] = h_old[i] + sw_abs[i] + f_below + f_above;
    }

    // Consistent vapour mass flux at the solved surface temperature.
    let t_s_final = fmin(t_new[n - 1], 0.0);
    let q_s_final = q_s0 + dq_s_dt * (t_s_final - t_s0);
    let dm_vapour = k_e_mass * (forcing.q_air - q_s_final) * DT_SEC;

    HeatStepOutcome {
        surface_heat: sw_net * DT_SEC + f_surf_non_sw,
        ground_heat: f_ground,
        dm_vapour,
        sw_in,
        t_surface: t_s_final,
    }
}

/// Solves tridiagonal system `a[i]*x[i-1] + b[i]*x[i] + c[i]*x[i+1] = d[i]`.
fn thomas_solve(
    n: usize,
    a: &[f64; CAP],
    b: &[f64; CAP],
    c: &[f64; CAP],
    d: &[f64; CAP],
    x: &mut [f64; CAP],
) {
    let mut cp = [0.0; CAP];
    let mut dp = [0.0; CAP];

    let b0 = if fabs(b[0]) > 1e-30 { b[0] } else { 1e-30 };
    cp[0] = c[0] / b0;
    dp[0] = d[0] / b0;

    for i in 1..n {
        let denom = b[i] - a[i] * cp[i - 1];
        let denom = if fabs(denom) > 1e-30 { denom } else { 1e-30 };
        cp[i] = c[i] / denom;
        dp[i] = (d[i] - a[i] * dp[i - 1]) / denom;
    }

    x[n - 1] = dp[n - 1];
    for i in (0..(n - 1)).rev() {
        x[i] = dp[i] - cp[i] * x[i + 1];
    }
}
