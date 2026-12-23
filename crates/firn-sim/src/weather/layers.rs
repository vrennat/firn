//! Stack-allocated layered snowpack column operations:
//! snowfall, rain, melt/refreeze percolation, settlement, metamorphism,
//! surface hoar, and mass-/heat-conserving layer merging.

use alloc::vec::Vec;

use crate::math::{G, clamp, exp, fabs, fmax, fmin, lerp};
use crate::snow::{Grain, Layer, MAX_LAYERS, SnowColumn};

use super::energy::{C_ICE, C_WATER, DT_HOURS, DT_SEC, L_F, T_GROUND};
use super::{HeatLedger, MassLedger};

/// Stack buffer capacity with headroom above `MAX_LAYERS` for temporary splits
/// and fresh deposits prior to merging.
pub const CAP: usize = MAX_LAYERS + 8;

/// Stack-allocated working buffer for a 1D snow column.
#[derive(Clone, Debug)]
pub struct ColumnBuf {
    pub layers: [Layer; CAP],
    pub len: usize,
}

const ZERO_LAYER: Layer = Layer {
    mass: 0.0,
    density: 200.0,
    temperature: 0.0,
    water: 0.0,
    grain: Grain::New,
    grain_mm: 0.5,
    bond: 0.0,
    age: 0.0,
};

impl Default for ColumnBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl ColumnBuf {
    pub fn new() -> Self {
        Self {
            layers: [ZERO_LAYER; CAP],
            len: 0,
        }
    }

    pub fn from_slice(src: &[Layer]) -> Self {
        let mut buf = Self::new();
        for &l in src {
            if l.mass > 1e-12 {
                buf.push(l);
            }
        }
        buf.enforce_max_layers(MAX_LAYERS);
        buf
    }

    pub fn into_column(self) -> SnowColumn {
        let mut layers = Vec::with_capacity(self.len);
        for i in 0..self.len {
            layers.push(self.layers[i]);
        }
        SnowColumn { layers }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn total_mass(&self) -> f64 {
        let mut m = 0.0;
        for i in 0..self.len {
            m += self.layers[i].mass;
        }
        m
    }

    #[inline]
    pub fn total_enthalpy(&self) -> f64 {
        let mut h = 0.0;
        for i in 0..self.len {
            h += layer_enthalpy(&self.layers[i]);
        }
        h
    }

    #[inline]
    pub fn total_depth(&self) -> f64 {
        let mut d = 0.0;
        for i in 0..self.len {
            d += self.layers[i].thickness();
        }
        d
    }

    /// Pushes a new surface layer, merging first if the working buffer is full.
    pub fn push(&mut self, layer: Layer) {
        if layer.mass <= 1e-12 {
            return;
        }
        if self.len >= CAP {
            self.enforce_max_layers(CAP - 1);
        }
        self.layers[self.len] = layer;
        self.len += 1;
    }

    /// Splits the top layer so the new surface layer has thickness `target_dz`
    /// (leaving `thickness - target_dz` beneath it). Conserves mass and heat
    /// identically.
    pub fn split_top(&mut self, target_dz: f64) {
        if self.len == 0 {
            return;
        }
        let top = self.layers[self.len - 1];
        let dz = top.thickness();
        if dz <= target_dz * 1.45 || target_dz <= 1e-4 {
            return;
        }
        if self.len >= CAP {
            self.enforce_max_layers(CAP - 1);
        }
        let frac_top = clamp(target_dz / dz, 0.05, 0.5);
        let mut lower = top;
        let mut upper = top;
        lower.mass = top.mass * (1.0 - frac_top);
        upper.mass = top.mass * frac_top;
        self.layers[self.len - 1] = lower;
        self.layers[self.len] = upper;
        self.len += 1;
    }

    /// Ensures the top layer is thin enough to resolve surface melt/refreeze
    /// crusts (1 to 4 cm) and shallow wet corn layers.
    pub fn ensure_surface_resolution(&mut self, max_top_dz: f64, target_dz: f64) {
        if self.len == 0 {
            return;
        }
        let top = self.layers[self.len - 1];
        if top.thickness() > max_top_dz {
            self.split_top(target_dz);
        }
    }

    /// Merges similar neighbouring layers until `self.len <= max_layers`,
    /// conserving mass and enthalpy exactly and protecting thin crusts, ice
    /// and surface hoar.
    pub fn enforce_max_layers(&mut self, max_layers: usize) {
        while self.len > max_layers {
            let mut best_i = 0;
            let mut best_cost = f64::INFINITY;
            for i in 0..(self.len - 1) {
                let cost = merge_cost(&self.layers[i], &self.layers[i + 1], i, self.len);
                if cost < best_cost {
                    best_cost = cost;
                    best_i = i;
                }
            }
            self.merge_pair(best_i);
        }
    }

    /// Proactively merges nearly identical deep neighbours when layer count is
    /// high, keeping the column compact and fast while preserving stratigraphy.
    pub fn compact_similar(&mut self) {
        while self.len > 18 {
            let mut best_i = 0;
            let mut best_cost = f64::INFINITY;
            for i in 0..(self.len - 1) {
                let cost = merge_cost(&self.layers[i], &self.layers[i + 1], i, self.len);
                if cost < best_cost {
                    best_cost = cost;
                    best_i = i;
                }
            }
            if best_cost > 8.0 {
                break;
            }
            self.merge_pair(best_i);
        }
    }

    fn merge_pair(&mut self, i: usize) {
        let merged = merge_layers(&self.layers[i], &self.layers[i + 1]);
        self.layers[i] = merged;
        for j in (i + 1)..(self.len - 1) {
            self.layers[j] = self.layers[j + 1];
        }
        self.len -= 1;
    }
}

/// Exact internal enthalpy of a layer relative to dry ice at 0 °C, J/m².
#[inline]
pub fn layer_enthalpy(l: &Layer) -> f64 {
    let m_ice = l.mass * (1.0 - l.water);
    let m_w = l.mass * l.water;
    m_ice * C_ICE * l.temperature + m_w * L_F
}

/// Returns whether a grain type is a thin protected feature that should not be
/// merged into dissimilar neighbours.
#[inline]
fn is_protected_grain(g: Grain) -> bool {
    matches!(g, Grain::Crust | Grain::Ice | Grain::SurfaceHoar)
}

fn merge_cost(a: &Layer, b: &Layer, idx: usize, len: usize) -> f64 {
    let mut cost = 0.0;

    // Never merge away thin crusts, ice or surface hoar into another grain.
    if a.grain != b.grain {
        if is_protected_grain(a.grain) || is_protected_grain(b.grain) {
            cost += 1.0e9;
        } else if a.thickness() < 0.004 || b.thickness() < 0.004 {
            // Merge vanishing non-protected micro-slivers into neighbours.
            cost += 2.0;
        } else {
            cost += 120.0;
        }
    } else if is_protected_grain(a.grain) && a.thickness() + b.thickness() > 0.06 {
        cost += 50.0;
    }

    // Preserve surface thermal & wetness resolution.
    if idx + 2 == len && b.thickness() < 0.05 {
        cost += 25.0;
    }

    cost += fabs(a.density - b.density) / 18.0;
    cost += fabs(a.temperature - b.temperature) * 2.5;
    cost += fabs(a.water - b.water) * 120.0;
    cost += fabs(a.bond - b.bond) * 15.0;
    cost += fabs(a.grain_mm - b.grain_mm) * 4.0;

    // Slight preference for merging thinner layers first.
    cost += (a.thickness() + b.thickness()) * 3.0;
    cost
}

/// Merges two adjacent layers conserving mass, volume (depth) and enthalpy.
pub fn merge_layers(a: &Layer, b: &Layer) -> Layer {
    let m = a.mass + b.mass;
    if m <= 1e-15 {
        return *a;
    }
    let h = layer_enthalpy(a) + layer_enthalpy(b);
    let dz = a.thickness() + b.thickness();
    let density = clamp(m / fmax(dz, 1e-9), 30.0, 917.0);

    let (temperature, water) = if h <= 0.0 {
        (h / (m * C_ICE), 0.0)
    } else {
        (0.0, clamp(h / (m * L_F), 0.0, 1.0))
    };

    let grain = if a.mass >= b.mass { a.grain } else { b.grain };
    let inv_m = 1.0 / m;

    Layer {
        mass: m,
        density,
        temperature,
        water,
        grain,
        grain_mm: (a.grain_mm * a.mass + b.grain_mm * b.mass) * inv_m,
        bond: (a.bond * a.mass + b.bond * b.mass) * inv_m,
        age: (a.age * a.mass + b.age * b.mass) * inv_m,
    }
}

/// Fresh snow density from air temperature and wind speed, kg/m³.
pub fn fresh_snow_density(t_air: f64, u_eff: f64) -> f64 {
    let rho_t = 50.0 + 95.0 * exp(0.18 * fmin(t_air, 0.0));
    let rho_w = 18.0 * fmax(u_eff - 3.0, 0.0);
    clamp(rho_t + rho_w, 45.0, 320.0)
}

/// Adds fresh snowfall to the column and records mass and enthalpy.
pub fn add_snowfall(
    col: &mut ColumnBuf,
    dm_snow: f64,
    t_air: f64,
    u_eff: f64,
    lee_wind_pack: bool,
    mass_ledger: &mut MassLedger,
    heat_ledger: &mut HeatLedger,
) {
    if dm_snow <= 1e-12 {
        return;
    }
    let t_snow = fmin(t_air, 0.0);
    let mut density = fresh_snow_density(t_air, u_eff);
    let (grain, grain_mm, bond) = if lee_wind_pack || u_eff > 8.5 {
        density = clamp(
            fmax(density, 250.0 + 6.0 * fmax(u_eff - 5.0, 0.0)),
            240.0,
            330.0,
        );
        (Grain::WindPacked, 0.25, 0.45)
    } else {
        (Grain::New, 0.55, 0.03)
    };

    let new_layer = Layer {
        mass: dm_snow,
        density,
        temperature: t_snow,
        water: 0.0,
        grain,
        grain_mm,
        bond,
        age: 0.0,
    };

    mass_ledger.snowfall += dm_snow;
    heat_ledger.precip += dm_snow * C_ICE * t_snow;

    // Combine with the top layer if it is a recent similar snowfall layer.
    if col.len > 0 {
        let top = &col.layers[col.len - 1];
        let rho_tol = if grain == Grain::WindPacked {
            65.0
        } else {
            25.0
        };
        let max_dz = if grain == Grain::WindPacked {
            0.14
        } else {
            0.09
        };
        if top.grain == grain
            && top.water == 0.0
            && top.age < 3.0
            && fabs(top.density - density) < rho_tol
            && top.thickness() + new_layer.thickness() < max_dz
        {
            col.layers[col.len - 1] = merge_layers(top, &new_layer);
            return;
        }
    }
    col.push(new_layer);
}

/// Adds rain to the column, wetting the surface and triggering immediate
/// percolation/refreezing. Conserves mass and enthalpy exactly.
pub fn add_rain(
    col: &mut ColumnBuf,
    dm_rain: f64,
    t_air: f64,
    mass_ledger: &mut MassLedger,
    heat_ledger: &mut HeatLedger,
) {
    if dm_rain <= 1e-12 {
        return;
    }
    let t_rain = fmax(t_air, 0.0);
    let dh_rain = dm_rain * (L_F + C_WATER * t_rain);
    mass_ledger.rain += dm_rain;
    heat_ledger.precip += dh_rain;

    if col.is_empty() {
        mass_ledger.runoff += dm_rain;
        heat_ledger.runoff += dh_rain;
        return;
    }

    // Resolve a top mass of ~10 kg/m² (2-6 cm depending on density) so rain
    // wets and freezes into a realistic 1-4 cm surface crust after compaction.
    let top_rho = col.layers[col.len - 1].density;
    let target_dz = clamp(10.0 / fmax(top_rho, 120.0), 0.022, 0.065);
    col.ensure_surface_resolution(target_dz * 1.4, target_dz);

    let mut enthalpies = [0.0; CAP];
    let mut prev_water = [0.0; CAP];
    for i in 0..col.len {
        enthalpies[i] = layer_enthalpy(&col.layers[i]);
        prev_water[i] = col.layers[i].water;
    }

    // Feed rain in as top-down percolating water plus its sensible heat.
    resolve_enthalpies_and_percolate(
        col,
        &enthalpies,
        &prev_water,
        dm_rain,
        dm_rain * C_WATER * t_rain,
        true,
        mass_ledger,
        heat_ledger,
    );
}

/// Applies vapour mass change (surface hoar deposition or sublimation) while
/// updating `enthalpies`, `MassLedger` and `HeatLedger` consistently.
pub fn apply_vapour_and_hoar(
    col: &mut ColumnBuf,
    enthalpies: &mut [f64; CAP],
    dm_vapour: f64,
    t_surface: f64,
    sw_in: f64,
    cloud: f64,
    humidity: f64,
    canopy: f64,
    u_eff: f64,
    exposure: f64,
    mass_ledger: &mut MassLedger,
    heat_ledger: &mut HeatLedger,
) {
    if col.is_empty() || fabs(dm_vapour) <= 1e-12 {
        return;
    }

    if dm_vapour > 0.0 {
        // Clear, calm, cold, humid night on a sheltered open slope grows
        // feathery surface hoar.
        let top = &col.layers[col.len - 1];
        let hoar_conditions = sw_in < 15.0
            && cloud < 0.30
            && humidity >= 0.65
            && canopy < 0.25
            && u_eff < 1.8
            && exposure <= 0.20
            && t_surface < -3.0
            && dm_vapour > 2.0e-4
            && top.water == 0.0
            && enthalpies[col.len - 1] < 0.0;

        let t_dep = fmin(t_surface, 0.0);
        let dh_vap = dm_vapour * C_ICE * t_dep;
        mass_ledger.vapour += dm_vapour;
        heat_ledger.vapour += dh_vap;

        if hoar_conditions {
            if col.layers[col.len - 1].grain == Grain::SurfaceHoar {
                let idx = col.len - 1;
                col.layers[idx].mass += dm_vapour;
                col.layers[idx].grain_mm = fmin(col.layers[idx].grain_mm + dm_vapour * 30.0, 14.0);
                enthalpies[idx] += dh_vap;
            } else {
                // Create a distinct thin feathery hoar layer.
                let hoar = Layer {
                    mass: dm_vapour,
                    density: 60.0,
                    temperature: t_dep,
                    water: 0.0,
                    grain: Grain::SurfaceHoar,
                    grain_mm: fmax(2.0, 2.0 + dm_vapour * 30.0),
                    bond: 0.05,
                    age: 0.0,
                };
                if col.len >= CAP {
                    // Sync enthalpies before merging so nothing is lost.
                    sync_layer_temps_from_enthalpies(col, enthalpies);
                    col.enforce_max_layers(CAP - 1);
                    for i in 0..col.len {
                        enthalpies[i] = layer_enthalpy(&col.layers[i]);
                    }
                }
                col.layers[col.len] = hoar;
                enthalpies[col.len] = dh_vap;
                col.len += 1;
            }
        } else {
            let idx = col.len - 1;
            col.layers[idx].mass += dm_vapour;
            enthalpies[idx] += dh_vap;
        }
    } else {
        // Sublimation: remove mass from top layer(s), carrying their enthalpy.
        let mut to_remove = -dm_vapour;
        while to_remove > 1e-12 && col.len > 0 {
            let idx = col.len - 1;
            let m = col.layers[idx].mass;
            if m <= to_remove + 1e-12 {
                let dh = enthalpies[idx];
                mass_ledger.vapour -= m;
                heat_ledger.vapour -= dh;
                to_remove -= m;
                col.len -= 1;
            } else {
                let frac = to_remove / m;
                let dh = enthalpies[idx] * frac;
                col.layers[idx].mass -= to_remove;
                enthalpies[idx] -= dh;
                mass_ledger.vapour -= to_remove;
                heat_ledger.vapour -= dh;
                to_remove = 0.0;
            }
        }
    }
}

fn sync_layer_temps_from_enthalpies(col: &mut ColumnBuf, enthalpies: &[f64; CAP]) {
    for i in 0..col.len {
        let l = &mut col.layers[i];
        let h = enthalpies[i];
        if h <= 0.0 {
            l.water = 0.0;
            l.temperature = h / (l.mass * C_ICE);
        } else {
            l.temperature = 0.0;
            l.water = clamp(h / (l.mass * L_F), 0.0, 1.0);
        }
    }
}

/// Resolves post-conduction enthalpies top-down into temperatures, liquid
/// water, percolation, refreezing crusts/ice, and runoff.
pub fn resolve_enthalpies_and_percolate(
    col: &mut ColumnBuf,
    enthalpies: &[f64; CAP],
    prev_water: &[f64; CAP],
    initial_perc_mass: f64,
    initial_extra_heat: f64,
    from_rain: bool,
    mass_ledger: &mut MassLedger,
    heat_ledger: &mut HeatLedger,
) {
    let mut perc_mass = initial_perc_mass;
    let mut extra_heat = initial_extra_heat;
    let mut keep = [true; CAP];

    for i in (0..col.len).rev() {
        let l = &mut col.layers[i];
        let old_m = l.mass;
        let old_dz = l.thickness();
        let incoming_water = perc_mass;
        let m = old_m + incoming_water;
        let h = enthalpies[i] + incoming_water * L_F + extra_heat;
        perc_mass = 0.0;
        extra_heat = 0.0;

        if m <= 1e-12 {
            keep[i] = false;
            continue;
        }

        if h <= 0.0 {
            // Fully frozen layer.
            let prev_w = prev_water[i];
            l.mass = m;
            l.water = 0.0;
            l.temperature = h / (m * C_ICE);

            let refrozen_incoming = incoming_water / fmax(old_m, 1e-6);
            if incoming_water > 0.0 {
                // Water refroze in the pore space, raising density.
                l.density = clamp(m / fmax(old_dz, 1e-6), l.density, 880.0);
            }

            // Any wet MeltForm layer that finishes freezing (even if its last
            // substep had only a trace of water left) refreezes into a crust or ice.
            let froze_wet = prev_w > 1e-4 && (prev_w > 0.015 || l.grain == Grain::MeltForm);
            let significant_refreeze = froze_wet || refrozen_incoming > 0.12;
            if significant_refreeze && l.temperature < -0.05 {
                let ice_like =
                    l.density >= 540.0 || prev_w > 0.075 || (from_rain && refrozen_incoming > 0.35);
                if ice_like {
                    l.grain = Grain::Ice;
                    l.density = clamp(fmax(l.density, 580.0), 580.0, 900.0);
                    l.bond = 1.0;
                    l.grain_mm = fmax(l.grain_mm, 2.0);
                } else {
                    l.grain = Grain::Crust;
                    l.density = clamp(fmax(l.density, 450.0), 450.0, 560.0);
                    l.bond = fmax(l.bond, 0.94);
                    l.grain_mm = fmax(l.grain_mm, 1.5);
                }
            }
        } else if h >= m * L_F {
            // Entire layer melted to liquid water at 0 °C.
            perc_mass = m;
            extra_heat = h - m * L_F;
            l.mass = 0.0;
            keep[i] = false;
        } else {
            // Isothermal wet snow at 0 °C.
            let mut w = h / (m * L_F);
            let mut m_cur = m;

            // Pore-filling density increase when water enters dry pores.
            if incoming_water > 0.0 {
                let rho_filled = m_cur / fmax(old_dz, 1e-6);
                l.density = clamp(fmax(l.density, rho_filled), l.density, 880.0);
            }

            // Irreducible liquid water holding fraction.
            let w_irr = match l.grain {
                Grain::Ice => 0.03,
                Grain::Crust => 0.05,
                _ => clamp(0.03 + 12.0 / fmax(l.density, 100.0), 0.05, 0.11),
            };

            if w > w_irr {
                let dm_drain = m_cur * (w - w_irr) / (1.0 - w_irr);
                let h_before = l.mass / l.density;
                m_cur -= dm_drain;
                w = w_irr;
                perc_mass = dm_drain;
                if h_before > 1e-6 {
                    // Skeleton compacts slightly when drained.
                    l.density = clamp(fmax(l.density, m_cur / h_before), 120.0, 880.0);
                }
            }

            l.mass = m_cur;
            l.water = w;
            l.temperature = 0.0;

            // Wet snow metamorphism: grains round into melt-forms and bonds loosen.
            if w > 0.012 {
                if !matches!(l.grain, Grain::Ice) || w > 0.04 {
                    l.grain = Grain::MeltForm;
                }
                l.density = clamp(l.density + 10.0 * w * DT_HOURS, l.density, 515.0);
                l.grain_mm = clamp(l.grain_mm + 0.35 * DT_HOURS, 1.0, 3.0);
                l.bond = lerp(l.bond, clamp(0.45 - 2.5 * w, 0.10, 0.45), 0.35);
            }
        }
    }

    // Compact removed (fully melted) layers.
    let mut write = 0;
    for read in 0..col.len {
        if keep[read] && col.layers[read].mass > 1e-12 {
            col.layers[write] = col.layers[read];
            write += 1;
        } else if col.layers[read].mass > 0.0 && col.layers[read].mass <= 1e-12 {
            // Preserve exact mass/heat of vanishingly small slivers in runoff.
            let m = col.layers[read].mass;
            let dh = layer_enthalpy(&col.layers[read]);
            mass_ledger.runoff += m;
            heat_ledger.runoff += dh;
        }
    }
    col.len = write;

    if perc_mass > 0.0 || fabs(extra_heat) > 0.0 {
        mass_ledger.runoff += perc_mass;
        heat_ledger.runoff += perc_mass * L_F + extra_heat;
    }
}

/// Densifies layers under destructive metamorphism and overburden weight.
/// Changes only `density`, so mass and enthalpy are identically conserved.
pub fn settle(col: &mut ColumnBuf) {
    let mut overburden_mass = 0.0;
    for i in (0..col.len).rev() {
        let l = &mut col.layers[i];
        let sigma = G * (overburden_mass + 0.5 * l.mass);
        overburden_mass += l.mass;

        if matches!(l.grain, Grain::Ice | Grain::SurfaceHoar) {
            continue;
        }

        let t_cold = fmax(-l.temperature, 0.0);
        let wet_boost = 1.0 + 12.0 * l.water;

        // Destructive settling of fresh dendritic snow.
        let c1 = 2.6e-6;
        let rate_meta = c1 * exp(-0.04 * t_cold - 0.046 * fmax(l.density - 140.0, 0.0)) * wet_boost;

        // Viscous creep under overburden.
        let eta = 9.0e6 * exp(0.08 * t_cold + 0.021 * l.density) / wet_boost;
        let rate_load = sigma / eta;

        // Crusts resist compaction.
        let grain_factor = match l.grain {
            Grain::Crust => 0.05,
            Grain::Groomed => 0.15,
            Grain::Faceted | Grain::DepthHoar => 0.35,
            _ => 1.0,
        };

        let d_ln_rho = grain_factor * (rate_meta + rate_load) * DT_SEC;
        let max_rho = if l.water > 0.01 { 520.0 } else { 540.0 };
        if l.density < max_rho {
            l.density = fmin(l.density * exp(d_ln_rho), max_rho);
        }
    }
}

/// Advances grain age, rounding/sintering, and temperature-gradient faceting.
/// Changes only grain state, bond and age; mass and heat are untouched.
pub fn metamorphose(col: &mut ColumnBuf, u_eff: f64) {
    let n = col.len;
    if n == 0 {
        return;
    }

    // Compute vertical temperature gradient (°C/m) across each layer.
    let mut grad_t = [0.0; CAP];
    for i in 0..n {
        let dz_i = fmax(col.layers[i].thickness(), 1e-4);
        let (t_lo, dz_lo) = if i == 0 {
            (T_GROUND, 0.5 * dz_i)
        } else {
            (
                col.layers[i - 1].temperature,
                0.5 * (dz_i + col.layers[i - 1].thickness()),
            )
        };
        let (t_hi, dz_hi) = if i + 1 == n {
            (col.layers[i].temperature, 0.5 * dz_i)
        } else {
            (
                col.layers[i + 1].temperature,
                0.5 * (dz_i + col.layers[i + 1].thickness()),
            )
        };
        let span = fmax(dz_lo + dz_hi, 1e-3);
        grad_t[i] = fabs(t_hi - t_lo) / span;
    }

    for i in 0..n {
        let l = &mut col.layers[i];
        l.age += DT_HOURS;

        // Strong wind shatters fragile surface hoar in place.
        if i + 1 == n && l.grain == Grain::SurfaceHoar && u_eff > 3.5 {
            l.grain = Grain::WindPacked;
            l.density = fmax(l.density, 180.0);
            l.grain_mm = 0.35;
            l.bond = 0.25;
            continue;
        }

        if l.water > 0.01 {
            // Wet metamorphism is handled during percolation.
            continue;
        }

        let f_temp = exp(0.08 * fmin(l.temperature, 0.0));
        let g = grad_t[i];

        // Kinetic faceting under steep temperature gradients (> 10 °C/m).
        // Dense sintered/groomed/crust layers resist rapid vapour faceting.
        if g > 10.0
            && l.density < 360.0
            && !matches!(
                l.grain,
                Grain::Ice | Grain::Crust | Grain::SurfaceHoar | Grain::Groomed
            )
        {
            let excess = fmin((g - 10.0) / 10.0, 3.0);
            l.grain_mm = clamp(l.grain_mm + 0.010 * excess * DT_HOURS, 0.2, 4.0);
            l.bond = fmax(l.bond - 0.008 * excess * DT_HOURS, 0.05);
            if l.grain_mm >= 1.40 && l.bond <= 0.25 && !matches!(l.grain, Grain::DepthHoar) {
                l.grain = Grain::Faceted;
            }
            if l.grain == Grain::Faceted && l.grain_mm >= 2.2 && l.age >= 96.0 && i + 2 < n {
                l.grain = Grain::DepthHoar;
            }
            continue;
        }

        // Equilibrium rounding and sintering.
        match l.grain {
            Grain::New => {
                if l.age > 24.0 / fmax(f_temp, 0.2) || l.density > 120.0 {
                    l.grain = Grain::Decomposing;
                    l.grain_mm = fmin(l.grain_mm, 0.7);
                }
            }
            Grain::Decomposing => {
                if l.age > 72.0 / fmax(f_temp, 0.2) || l.density > 210.0 {
                    l.grain = Grain::Rounded;
                    l.grain_mm = fmin(l.grain_mm, 0.45);
                }
            }
            Grain::Faceted => {
                // Slow re-rounding when the gradient relaxes.
                if l.bond > 0.45 {
                    l.grain = Grain::Rounded;
                }
            }
            _ => {}
        }

        let sinter_rate = match l.grain {
            Grain::Groomed => 0.045 * (0.5 + 0.5 * f_temp),
            Grain::WindPacked => 0.018 * f_temp,
            Grain::Crust | Grain::Ice => 0.025,
            Grain::SurfaceHoar => 0.0005,
            _ => 0.0045 * f_temp * (0.3 + l.density / 320.0),
        };
        let target_bond = match l.grain {
            Grain::New => 0.25,
            Grain::Decomposing => 0.55,
            Grain::SurfaceHoar => 0.12,
            Grain::Groomed | Grain::Crust | Grain::Ice => 0.98,
            _ => 0.90,
        };
        if l.bond < target_bond {
            l.bond = fmin(l.bond + sinter_rate * DT_HOURS, target_bond);
        }
    }
}
