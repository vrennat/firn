//! Mechanical properties of a snow column, tabulated against depth
//! (SPEC sections 6.4 and 6.5).

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use super::layer::{Grain, Layer, SnowColumn};
use super::surface::{SURFACE_KINDS, SurfaceDesc, SurfaceKind};
use crate::math::{clamp, exp, fmax, fmin, lerp, ln, sqrt};

/// Table entries. Depth at entry `i` is `TABLE_DEPTH * (i / N)^4`, which gives
/// micrometre steps near the surface for ice and centimetre steps for powder.
pub const TABLE_N: usize = 64;
pub const TABLE_DEPTH: f64 = 2.5;

/// Stiffness of bare ground and rock, Pa per metre.
const GROUND_K: f64 = 2.0e10;
/// Thickest slab used to work out how a column compresses, m.
const SLAB: f64 = 0.05;
/// Steepest pressure rise in locked snow, Pa/m.
const LOCKED_SLOPE: f64 = 2.0e7;
const GROUND_SHEAR: f64 = 2.0e6;

/// Tunable snow mechanics. Loaded from `data/snow.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnowTuning {
    /// (density kg/m³, stiffness Pa/m) for dry, bonded snow.
    pub stiffness: Vec<(f64, f64)>,
    /// (density kg/m³, shear strength Pa) for dry, bonded snow.
    pub shear: Vec<(f64, f64)>,
    /// Stiffness falls by `exp(-x * water)`.
    pub water_soften_k: f64,
    /// Shear strength falls by `exp(-x * water)`.
    pub water_soften_s: f64,
    /// Densest that loose snow packs under a ski, kg/m³.
    pub rho_lock: f64,
    /// Depth over which a ski's pressure spreads, m.
    pub pressure_reach: f64,
    /// Unloading stiffness over loading stiffness.
    pub r_u: f64,
    /// Share of shear strength left once the snow has failed.
    pub c_cut: f64,
    /// Slip speed at which the edge has fully lost its static hold, m/s.
    pub cut_speed: f64,
    /// Rate hardening for snow of density `rho`: `c_rate * rho`, Pa per (m/s).
    pub c_rate: f64,
    /// Energy lost as pressed snow springs back: damping over stiffness, s.
    pub damping: f64,
    /// Multiplies `rho * vn^2`.
    pub inertia: f64,
    /// Most that the snow beside the ski can push back, as a share of shear strength.
    pub side_grip: f64,
    /// Deep, compressible snow resists sideways with a passive wedge that is
    /// larger than the ski. Multiplies shear strength of loose snow.
    pub wedge: f64,
    pub crust_k: f64,
    /// An intact crust bends like a plate over the soft snow below, so it spreads
    /// load along the ski. Pa per metre of sag.
    pub crust_give: f64,
    pub crust_shear: f64,
    /// A crust carries a load over its contact plus this much, m. It breaks when
    /// the pressure over that whole width passes `crust_break`.
    pub crust_spread: f64,
    /// Sideways hold of an unbroken crust, as a share of the load on it.
    pub crust_hold: f64,
    /// Breaking pressure of a 2 cm, fully bonded crust, Pa.
    pub crust_break: f64,
    /// Glide friction: cold packed, cold new, wet slush, and extra per °C below -10.
    pub mu_packed: f64,
    pub mu_new: f64,
    pub mu_wet: f64,
    pub mu_cold: f64,
    /// Loose debris (berms and spray that landed), kg/m³ and Pa/m.
    pub debris_density: f64,
    pub debris_k: f64,
    /// Share of displaced snow thrown or pushed aside, straight and sideways.
    pub displace_straight: f64,
    pub displace_side: f64,
}

impl Default for SnowTuning {
    fn default() -> Self {
        Self {
            stiffness: [
                (40.0, 3.0e3),
                (70.0, 8.0e3),
                (150.0, 6.0e4),
                (300.0, 1.0e7),
                (400.0, 4.0e7),
                (480.0, 1.5e8),
                (540.0, 6.0e8),
                (600.0, 2.0e10),
                (900.0, 2.0e10),
            ]
            .to_vec(),
            shear: [
                (40.0, 0.5e3),
                (70.0, 1.0e3),
                (150.0, 4.0e3),
                (300.0, 5.0e4),
                (400.0, 1.5e5),
                (480.0, 2.5e5),
                (540.0, 3.0e5),
                (600.0, 1.0e6),
                (900.0, 1.5e6),
            ]
            .to_vec(),
            water_soften_k: 32.0,
            water_soften_s: 20.0,
            rho_lock: 350.0,
            pressure_reach: 0.25,
            r_u: 15.0,
            c_cut: 0.7,
            cut_speed: 0.4,
            c_rate: 3.0,
            damping: 0.02,
            inertia: 1.0,
            side_grip: 1.0,
            wedge: 3.0,
            crust_k: 5.0e9,
            crust_give: 1.5e7,
            crust_shear: 4.0e5,
            crust_spread: 0.05,
            crust_hold: 0.3,
            crust_break: 4.0e4,
            mu_packed: 0.03,
            mu_new: 0.05,
            mu_wet: 0.12,
            mu_cold: 0.002,
            debris_density: 220.0,
            debris_k: 6.0e4,
            displace_straight: 0.15,
            displace_side: 0.6,
        }
    }
}

impl SnowTuning {
    /// Whether snow can be worked out from this. What was read from a file may be
    /// anything.
    pub fn sound(&self) -> bool {
        let Self {
            stiffness,
            shear,
            water_soften_k,
            water_soften_s,
            rho_lock,
            pressure_reach,
            r_u,
            c_cut,
            cut_speed,
            c_rate,
            damping,
            inertia,
            side_grip,
            wedge,
            crust_k,
            crust_give,
            crust_shear,
            crust_spread,
            crust_hold,
            crust_break,
            mu_packed,
            mu_new,
            mu_wet,
            mu_cold,
            debris_density,
            debris_k,
            displace_straight,
            displace_side,
        } = self;
        let above = |v: &f64| v.is_finite() && *v > 0.;
        let table = |t: &[(f64, f64)]| {
            !t.is_empty()
                && t.iter().all(|(x, y)| above(x) && above(y))
                && t.windows(2).all(|w| w[0].0 < w[1].0)
        };
        let some = [rho_lock, pressure_reach, r_u, cut_speed, debris_density];
        let any = [
            water_soften_k,
            water_soften_s,
            c_cut,
            c_rate,
            damping,
            inertia,
            side_grip,
            wedge,
            crust_k,
            crust_give,
            crust_shear,
            crust_spread,
            crust_hold,
            crust_break,
            mu_packed,
            mu_new,
            mu_wet,
            mu_cold,
            debris_k,
            displace_straight,
            displace_side,
        ];
        table(stiffness)
            && table(shear)
            && some.into_iter().all(above)
            && any.into_iter().all(|v| v.is_finite() && *v >= 0.)
    }
}

/// Log-linear lookup in a table sorted by its first column.
fn log_table(table: &[(f64, f64)], x: f64) -> f64 {
    let last = table.len() - 1;
    if x <= table[0].0 {
        return table[0].1;
    }
    for i in 0..last {
        let (a, b) = (table[i], table[i + 1]);
        if x <= b.0 {
            let t = (x - a.0) / (b.0 - a.0);
            return exp(lerp(ln(a.1), ln(b.1), t));
        }
    }
    table[last].1
}

/// Named surfaces for tests and the test hill (SPEC section 6.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnowPreset {
    ColdPowder,
    SettledPowder,
    WindPacked,
    SoftGroomed,
    FirmGroomed,
    Hardpack,
    Ice,
    Crust,
    Corn,
    Slush,
}

impl SnowPreset {
    pub const ALL: [Self; 10] = [
        Self::ColdPowder,
        Self::SettledPowder,
        Self::WindPacked,
        Self::SoftGroomed,
        Self::FirmGroomed,
        Self::Hardpack,
        Self::Ice,
        Self::Crust,
        Self::Corn,
        Self::Slush,
    ];

    fn layer(self, depth: f64) -> Layer {
        let (density, temperature, water, grain, grain_mm, bond) = match self {
            Self::ColdPowder => (70.0, -10.0, 0.0, Grain::New, 1.0, 0.0),
            Self::SettledPowder => (150.0, -6.0, 0.0, Grain::Decomposing, 0.5, 0.2),
            Self::WindPacked => (300.0, -8.0, 0.0, Grain::WindPacked, 0.2, 0.6),
            Self::SoftGroomed => (400.0, -4.0, 0.0, Grain::Groomed, 0.4, 0.7),
            Self::FirmGroomed => (480.0, -7.0, 0.0, Grain::Groomed, 0.4, 0.9),
            Self::Hardpack => (540.0, -8.0, 0.0, Grain::Groomed, 0.5, 1.0),
            Self::Ice => (600.0, -6.0, 0.0, Grain::Ice, 2.0, 1.0),
            Self::Crust => (450.0, -5.0, 0.0, Grain::Crust, 1.5, 1.0),
            Self::Corn => (450.0, 0.0, 0.035, Grain::MeltForm, 2.0, 0.4),
            Self::Slush => (500.0, 0.0, 0.12, Grain::MeltForm, 2.5, 0.1),
        };
        Layer {
            mass: density * depth,
            density,
            temperature,
            water,
            grain,
            grain_mm,
            bond,
            age: 12.0,
        }
    }

    /// A uniform column. Crust is a 2 cm slab over settled powder.
    pub fn column(self, depth: f64) -> SnowColumn {
        let layers = match self {
            Self::Crust => [
                Self::SettledPowder.layer(fmax(depth - 0.02, 0.05)),
                self.layer(0.02),
            ]
            .to_vec(),
            _ => [self.layer(depth)].to_vec(),
        };
        SnowColumn { layers }
    }

    /// `depth` metres of this snow over a deep firm base.
    pub fn over_base(self, depth: f64, base: Self) -> SnowColumn {
        let mut column = base.column(1.5);
        column.layers.extend(self.column(depth).layers);
        column
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Mech {
    k: f64,
    shear: f64,
    /// Compression at which the layer locks, m.
    lock: f64,
}

fn mech(layer: &Layer, t: &SnowTuning) -> Mech {
    let h = layer.thickness();
    let mut k = log_table(&t.stiffness, layer.density) * exp(-t.water_soften_k * layer.water);
    let mut shear = log_table(&t.shear, layer.density) * exp(-t.water_soften_s * layer.water);
    match layer.grain {
        // Sugary grains barely stick together.
        Grain::Faceted | Grain::DepthHoar => {
            k *= 0.4;
            shear *= 0.3;
        }
        Grain::SurfaceHoar => {
            k *= 0.3;
            shear *= 0.2;
        }
        Grain::Ice => {
            k = fmax(k, 0.5 * t.crust_k);
            shear = fmax(shear, t.crust_shear);
        }
        _ => {}
    }
    // Loose or lightly packed snow fails along a wedge larger than the ski.
    // Groomed snow and harder chips off at the edge, and its strengths are fitted
    // without one. Fading out any sooner leaves wind-packed snow holding less
    // than either the powder or the piste beside it.
    let loose = 1.0 - clamp((layer.density - 250.0) / 150.0, 0.0, 1.0);
    shear *= 1.0 + (t.wedge - 1.0) * loose;
    // Dense snow still has a little give before it locks.
    let rho_lock = fmax(t.rho_lock, fmin(layer.density * 1.35, 910.0));
    Mech {
        k,
        shear,
        lock: h * fmax(1.0 - layer.density / rho_lock, 0.02),
    }
}

/// Snow at one place, ready for contact. Plain data, so blending and copying
/// never allocate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactProfile {
    /// Snow over the ground, m.
    pub depth: f64,
    /// Natural log of secant stiffness `P(d) / d`, Pa/m.
    #[serde(with = "table_serde")]
    ln_k: [f64; TABLE_N + 1],
    /// Secant stiffness. Rebuilt from `ln_k`.
    #[serde(with = "table_serde")]
    k: [f64; TABLE_N + 1],
    /// `integral of P over depth, divided by d^2`.
    #[serde(with = "table_serde")]
    work: [f64; TABLE_N + 1],
    /// Mean shear strength above each depth, Pa.
    #[serde(with = "table_serde")]
    shear: [f64; TABLE_N + 1],
    /// Undisturbed density at each depth, kg/m³.
    #[serde(with = "table_serde")]
    rho: [f64; TABLE_N + 1],
    /// Breaking pressure of a surface crust, Pa. Zero when there is none.
    pub crust_break: f64,
    pub crust_k: f64,
    /// Glide friction coefficient at moderate speed.
    pub mu: f64,
    pub surface: SurfaceDesc,
}

mod table_serde {
    use super::TABLE_N;
    use alloc::vec::Vec;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<S: Serializer>(v: &[f64; TABLE_N + 1], s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; TABLE_N + 1], D::Error> {
        let v = Vec::<f64>::deserialize(d)?;
        v.try_into()
            .map_err(|_| D::Error::custom("wrong table length"))
    }
}

impl Default for ContactProfile {
    fn default() -> Self {
        Self::from_column(&SnowPreset::FirmGroomed.column(1.5), &SnowTuning::default())
    }
}

#[inline]
fn table_depth(i: usize) -> f64 {
    let u = i as f64 / TABLE_N as f64;
    TABLE_DEPTH * u * u * u * u
}

/// Pressure, its slope, and related values at one depth.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loading {
    /// Pressure on first loading, Pa.
    pub p: f64,
    /// `dP/dd`, Pa/m.
    pub slope: f64,
    /// Work per area to reach this depth, J/m².
    pub work: f64,
    /// Shear strength integrated from the surface to this depth, N/m.
    pub shear: f64,
    pub rho: f64,
}

impl ContactProfile {
    /// Tabulates a column. The crust, if there is one on top, is held apart so
    /// it can break.
    pub fn from_column(column: &SnowColumn, t: &SnowTuning) -> Self {
        let depth = column.depth();
        let mut layers: Vec<Layer> = column.layers.iter().rev().copied().collect();

        // A crust on something soft can break — either exposed at the surface or
        // buried beneath a shallow dusting (< 12 cm) of soft powder.
        let mut crust_break = 0.0;
        let crust_idx = if let Some(top) = layers.first().copied()
            && matches!(top.grain, Grain::Crust | Grain::Ice)
            && layers
                .get(1)
                .is_some_and(|below| mech(below, t).k < 0.02 * t.crust_k)
            && top.thickness() < 0.12
        {
            Some(0usize)
        } else if let (Some(top), Some(buried)) = (layers.first().copied(), layers.get(1).copied())
            && top.thickness() < 0.12
            && top.density < 180.0
            && matches!(buried.grain, Grain::Crust | Grain::Ice)
            && layers
                .get(2)
                .is_some_and(|below| mech(below, t).k < 0.02 * t.crust_k)
            && buried.thickness() < 0.12
        {
            Some(1usize)
        } else {
            None
        };
        if let Some(ci) = crust_idx {
            let slab = layers[ci];
            let h = slab.thickness() / 0.02;
            crust_break = t.crust_break * h * h * fmax(slab.bond, 0.1);
            // Once broken it is loose blocks.
            layers[ci].grain = Grain::Rounded;
            layers[ci].density = 250.0;
            layers[ci].mass = slab.thickness() * 250.0;
        }

        // Share of the pressure bulb in each slab. Slabs are thin because snow
        // locks from the top down, and so that splitting a layer in two does not
        // change the answer.
        let mut parts: Vec<(Mech, f64, f64, f64)> = Vec::with_capacity(64);
        let mut z = 0.0;
        for layer in &layers {
            let count = fmax(libm::ceil(layer.thickness() / SLAB), 1.0);
            let h = layer.thickness() / count;
            let mut m = mech(layer, t);
            m.lock /= count;
            for _ in 0..count as usize {
                let share = exp(-z / t.pressure_reach) - exp(-(z + h) / t.pressure_reach);
                parts.push((m, share, z, layer.density));
                z += h;
            }
        }
        let ground = Mech {
            k: GROUND_K,
            shear: GROUND_SHEAR,
            lock: 1.0e3,
        };
        parts.push((ground, exp(-z / t.pressure_reach), z, 2500.0));

        // Total compression at pressure p: every layer carries the same p.
        let compress = |p: f64| -> f64 {
            let mut d = 0.0;
            for (m, share, _, _) in &parts {
                let free = p / m.k * share;
                d += free / (1.0 + free / m.lock);
            }
            d
        };

        let mut ln_k = [0.0; TABLE_N + 1];
        let mut shear = [0.0; TABLE_N + 1];
        let mut rho = [0.0; TABLE_N + 1];
        // March up in pressure. The curve is monotonic, so the bracket only moves up.
        let mut ln_p = ln(1.0e-6);
        for i in 1..=TABLE_N {
            let d = table_depth(i);
            let (mut lo, mut hi) = (ln_p, ln_p + 2.0);
            while compress(exp(hi)) < d && hi < 46.0 {
                lo = hi;
                hi += 2.0;
            }
            for _ in 0..30 {
                let mid = 0.5 * (lo + hi);
                if compress(exp(mid)) < d {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            ln_p = 0.5 * (lo + hi);
            ln_k[i] = fmin(ln_p - ln(d), ln(1.0e12));
        }
        // Fully compacted snow and the ground beneath still give a little.
        // Without a limit the curve becomes a wall that no step size can follow.
        for i in 2..=TABLE_N {
            let (a, b) = (table_depth(i - 1), table_depth(i));
            let k = exp(ln_k[i - 1]);
            let most = k * a + fmax(LOCKED_SLOPE, 4.0 * k) * (b - a);
            ln_k[i] = fmin(ln_k[i], ln(most / b));
        }
        ln_k[0] = ln_k[1];

        for i in 0..=TABLE_N {
            let d = table_depth(i);
            let mut sum = 0.0;
            let mut here = parts[0];
            for (j, part) in parts.iter().enumerate() {
                let top = part.2;
                let bottom = parts.get(j + 1).map_or(f64::INFINITY, |next| next.2);
                if d > top {
                    sum += part.0.shear * (fmin(d, bottom) - top);
                    here = *part;
                }
            }
            shear[i] = if d > 0.0 { sum / d } else { parts[0].0.shear };
            rho[i] = here.3;
        }

        let mut profile = Self {
            depth,
            ln_k,
            k: [0.0; TABLE_N + 1],
            work: [0.0; TABLE_N + 1],
            shear,
            rho,
            crust_break,
            crust_k: t.crust_give,
            mu: friction(column, t),
            surface: describe(column),
        };
        profile.rebuild();
        profile
    }

    /// Recomputes the derived tables after `ln_k` changes.
    fn rebuild(&mut self) {
        for i in 0..=TABLE_N {
            self.k[i] = exp(self.ln_k[i]);
        }
        // `work[i]` is the constant that joins step `i` to the one before.
        let mut total = 0.0;
        for i in 0..TABLE_N {
            let (a, b) = (table_depth(i), table_depth(i + 1));
            let dk = self.k[i + 1] - self.k[i];
            let part =
                |d: f64, u: f64| d * d * (0.5 * (self.k[i] - dk * i as f64) + dk * u * 4.0 / 9.0);
            self.work[i] = total - part(a, i as f64);
            total = self.work[i] + part(b, (i + 1) as f64);
        }
        self.work[TABLE_N] = total;
    }

    #[inline]
    fn index(d: f64) -> (usize, f64, f64) {
        let u = sqrt(sqrt(clamp(d / TABLE_DEPTH, 0.0, 1.0))) * TABLE_N as f64;
        let i = (u as usize).min(TABLE_N - 1);
        (i, u - i as f64, u)
    }

    #[inline]
    fn loading_kp(&self, d: f64) -> (f64, f64) {
        let (i, f, u) = Self::index(d);
        let dk = self.k[i + 1] - self.k[i];
        let k = self.k[i] + dk * f;
        // u = N (d/D)^(1/4), so d * du/dd = u / 4.
        (k * d, k + dk * u * 0.25)
    }

    /// First-loading curve at depth `d`.
    #[inline]
    pub fn loading(&self, d: f64) -> Loading {
        if d <= 0.0 {
            return Loading {
                slope: self.k[0],
                rho: self.rho[0],
                ..Loading::default()
            };
        }
        let (i, f, u) = Self::index(d);
        let dk = self.k[i + 1] - self.k[i];
        let k = self.k[i] + dk * f;
        Loading {
            p: k * d,
            slope: k + dk * u * 0.25,
            // The exact integral of `p`: with `x = u / N`, `d = D x^4` and
            // `k = a + b x`, the work is `d^2 (a / 2 + 4 b x / 9)` plus a constant.
            work: self.work[i] + d * d * (0.5 * (self.k[i] - dk * i as f64) + dk * u * 4.0 / 9.0),
            shear: lerp(self.shear[i], self.shear[i + 1], f) * d,
            rho: lerp(self.rho[i], self.rho[i + 1], f),
        }
    }

    /// Pressure alone.
    #[inline]
    pub fn pressure(&self, d: f64) -> f64 {
        if d <= 0.0 { 0.0 } else { self.loading_kp(d).0 }
    }

    /// Depth at which first loading reaches pressure `p`.
    pub fn depth_at(&self, p: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, TABLE_DEPTH);
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if self.pressure(mid) < p {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }

    /// Weighted mix of nearby profiles, written over `self`. Stiffness mixes in
    /// log space, so a seam between powder and ice ramps evenly.
    pub fn blend_from(&mut self, parts: &[(&Self, f64)]) {
        if let [(only, _)] = parts {
            self.clone_from(only);
            return;
        }
        self.depth = 0.0;
        self.crust_break = 0.0;
        self.crust_k = 0.0;
        self.mu = 0.0;
        self.ln_k = [0.0; TABLE_N + 1];
        self.shear = [0.0; TABLE_N + 1];
        self.rho = [0.0; TABLE_N + 1];
        let mut desc = SurfaceDesc {
            weights: [0.0; SURFACE_KINDS],
            grain_mm: 0.0,
            density: 0.0,
            wetness: 0.0,
            temperature: 0.0,
            hardness: 0.0,
            depth: 0.0,
        };
        for (p, w) in parts {
            self.depth += p.depth * w;
            self.crust_break += p.crust_break * w;
            self.crust_k += p.crust_k * w;
            self.mu += p.mu * w;
            for i in 0..=TABLE_N {
                self.ln_k[i] += p.ln_k[i] * w;
                self.shear[i] += p.shear[i] * w;
                self.rho[i] += p.rho[i] * w;
            }
            let part = SurfaceDesc::blend(&[(&p.surface, *w as f32)]);
            desc = SurfaceDesc::blend(&[(&desc, 1.0), (&part, 1.0)]);
        }
        self.surface = desc;
        self.rebuild();
    }
}

fn friction(column: &SnowColumn, t: &SnowTuning) -> f64 {
    let Some(top) = column.surface() else {
        return 0.4;
    };
    let new = match top.grain {
        Grain::New | Grain::SurfaceHoar => 1.0,
        Grain::Decomposing => 0.6,
        _ => 0.0,
    };
    let dry = lerp(t.mu_packed, t.mu_new, new);
    let cold = fmax(-10.0 - top.temperature, 0.0) * t.mu_cold;
    // A trace of water helps; soaking adds suction.
    let wet = clamp((top.water - 0.02) / 0.10, 0.0, 1.0);
    lerp(dry + cold, t.mu_wet, wet)
}

fn describe(column: &SnowColumn) -> SurfaceDesc {
    let Some(top) = column.surface() else {
        let mut rock = SurfaceDesc::of(SurfaceKind::Rock);
        rock.depth = 0.0;
        rock.hardness = 1.0;
        return rock;
    };
    let wet = clamp(top.water / 0.03, 0.0, 1.0) as f32;
    let kind = match top.grain {
        Grain::New | Grain::Decomposing | Grain::Faceted | Grain::DepthHoar => SurfaceKind::Powder,
        Grain::Rounded if top.density < 250.0 => SurfaceKind::Powder,
        Grain::Rounded | Grain::WindPacked => SurfaceKind::WindPack,
        Grain::SurfaceHoar => SurfaceKind::Hoar,
        Grain::MeltForm => SurfaceKind::Wet,
        Grain::Crust => SurfaceKind::Crust,
        Grain::Ice => SurfaceKind::Ice,
        Grain::Groomed => SurfaceKind::Groomed,
    };
    let mut desc = SurfaceDesc::of(kind);
    if kind != SurfaceKind::Wet {
        desc.weights[kind as usize] = 1.0 - wet;
        desc.weights[SurfaceKind::Wet as usize] += wet;
    }
    let k = log_table(&SnowTuning::default().stiffness, top.density);
    desc.grain_mm = top.grain_mm as f32;
    desc.density = top.density as f32;
    desc.wetness = clamp(top.water / 0.08, 0.0, 1.0) as f32;
    desc.temperature = top.temperature as f32;
    desc.hardness = clamp((ln(k) - ln(3.0e3)) / (ln(2.0e10) - ln(3.0e3)), 0.0, 1.0) as f32;
    desc.depth = column.depth() as f32;
    // Bare ground starts to show where the snow is thin.
    let rock = 1.0 - clamp(column.depth() / 0.08, 0.0, 1.0) as f32;
    for w in &mut desc.weights {
        *w *= 1.0 - rock;
    }
    desc.weights[SurfaceKind::Rock as usize] += rock;
    desc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(p: SnowPreset) -> ContactProfile {
        ContactProfile::from_column(&p.column(1.5), &SnowTuning::default())
    }

    #[test]
    fn slope_and_work_agree_with_pressure() {
        for preset in SnowPreset::ALL {
            let p = profile(preset);
            for d in [1.0e-4, 1.0e-3, 1.0e-2, 0.1, 0.3] {
                let h = d * 1.0e-4;
                let slope = (p.pressure(d + h) - p.pressure(d - h)) / (2.0 * h);
                let l = p.loading(d);
                assert!(
                    (l.slope / slope - 1.0).abs() < 0.02,
                    "{preset:?} slope at {d}: {} vs {slope}",
                    l.slope
                );
                let n = 2000;
                let sum: f64 = (0..n)
                    .map(|i| p.pressure(d * (i as f64 + 0.5) / n as f64) * d / n as f64)
                    .sum();
                assert!(
                    (l.work / sum - 1.0).abs() < 0.02,
                    "{preset:?} work at {d}: {} vs {sum}",
                    l.work
                );
            }
        }
    }

    #[test]
    fn splitting_a_layer_changes_little() {
        let t = SnowTuning::default();
        let one = SnowPreset::FirmGroomed.column(1.0);
        let mut two = one.clone();
        two.layers[0].mass *= 0.5;
        let half = two.layers[0];
        two.layers.push(half);
        let (a, b) = (
            ContactProfile::from_column(&one, &t),
            ContactProfile::from_column(&two, &t),
        );
        let d = 0.002;
        assert!((a.pressure(d) / b.pressure(d) - 1.0).abs() < 0.02);
    }

    #[test]
    fn standing_skier_sinks_about_sixteen_centimetres_in_powder() {
        let p = ContactProfile::from_column(
            &SnowPreset::ColdPowder.over_base(0.4, SnowPreset::FirmGroomed),
            &SnowTuning::default(),
        );
        let sink = p.depth_at(853.0 / (2.0 * 1.8 * 0.095));
        assert!((0.10..0.22).contains(&sink), "sank {sink}");
        // It never gets past the lock limit of the new snow by much.
        let hard = p.depth_at(2.0e5);
        assert!(hard < 0.4 * (1.0 - 70.0 / 350.0) + 0.02, "sank {hard}");
    }

    #[test]
    fn blending_is_exact_at_the_ends() {
        let (a, b) = (profile(SnowPreset::ColdPowder), profile(SnowPreset::Ice));
        let mut out = ContactProfile::default();
        out.blend_from(&[(&a, 1.0), (&b, 0.0)]);
        assert!((out.pressure(0.05) / a.pressure(0.05) - 1.0).abs() < 1e-9);
        out.blend_from(&[(&a, 0.5), (&b, 0.5)]);
        let p = out.pressure(0.001);
        assert!(p > a.pressure(0.001) && p < b.pressure(0.001));
    }
}
