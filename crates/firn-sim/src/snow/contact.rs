//! Pressure under a strip of ski base (SPEC section 6.5).
//!
//! One law covers everything from ice to powder. Pressure depends on depth
//! below the undisturbed surface and on how deep that snow was already pressed.
//! The integral across the base is exact, so a 3 mm wide edge contact on ice
//! and a 12 cm wide base in powder use the same code.

use super::profile::{ContactProfile, Loading};
use crate::math::{fmax, fmin};

/// Force on a strip per metre of ski length, and how it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StripLoad {
    /// N/m along the base normal.
    pub force: f64,
    /// Offset of the centre of pressure from the strip's deep end, m.
    pub arm: f64,
    /// Change in force per metre of extra depth, N/m².
    pub slope: f64,
    /// Offset at which `slope` acts, from the deep end, m.
    pub slope_arm: f64,
    /// Width of snow being pressed for the first time, m.
    pub fresh: f64,
}

/// Snow under one strip before this ski arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ground {
    /// Depth to which it was already pressed, m.
    pub pack: f64,
    /// Loose snow lying on top, m.
    pub loose: f64,
}

/// Debris stiffness and unloading ratio used by [`strip`].
#[derive(Clone, Copy, Debug)]
pub struct StripLaw {
    pub r_u: f64,
    pub debris_k: f64,
    /// Set while a crust holds: `(stiffness, breaking pressure)`.
    pub crust: Option<(f64, f64)>,
}

/// Loads a strip of `width` whose depth runs linearly from `deep` to `shallow`.
#[inline]
pub fn strip(
    profile: &ContactProfile,
    law: &StripLaw,
    ground: Ground,
    deep: f64,
    shallow: f64,
    width: f64,
) -> StripLoad {
    strip_with_loads(
        profile,
        law,
        ground,
        deep,
        shallow,
        width,
        (&profile.loading(deep), &profile.loading(ground.pack)),
    )
}

/// The solver already knows the deep edge load and the original track
/// pressure. Reuse both across the loading and unloading parts of this strip.
#[inline]
pub(crate) fn strip_with_loads(
    profile: &ContactProfile,
    law: &StripLaw,
    ground: Ground,
    deep: f64,
    shallow: f64,
    width: f64,
    (a, top): (&Loading, &Loading),
) -> StripLoad {
    let mut out = StripLoad::default();
    let mut moment = 0.0;
    let mut slope_moment = 0.0;
    let span = fmax(deep - shallow, 1.0e-12);
    // Metres across the base per metre of depth.
    let run = width / span;
    let flat = span < 1.0e-9;

    let mut add = |from: f64, w: f64, p0: f64, p1: f64, force: f64, slope: f64| {
        let sum = p0 + p1;
        let c = if sum > 0.0 {
            w * (p0 + 2.0 * p1) / (3.0 * sum)
        } else {
            0.5 * w
        };
        out.force += force;
        out.slope += slope;
        moment += force * (from + c);
        slope_moment += slope * (from + 0.5 * w);
    };

    if let Some((k, _)) = law.crust {
        // An intact crust is a stiff plate. It carries load over a tiny depth.
        if deep > 0.0 {
            let lo = fmax(shallow, 0.0);
            let w = if flat { width } else { (deep - lo) * run };
            add(0.0, w, k * deep, k * lo, 0.5 * k * (deep + lo) * w, k * w);
            out.fresh = w;
        }
    } else {
        // Snow pressed for the first time.
        let floor = fmax(ground.pack, 0.0);
        if deep > floor {
            let lo = fmax(shallow, floor);
            let w = if flat { width } else { (deep - lo) * run };
            let b = if lo == floor {
                *top
            } else {
                profile.loading(lo)
            };
            let force = if deep - lo < 0.2 * deep {
                let mid = profile.pressure(0.5 * (deep + lo));
                w * (a.p + 4.0 * mid + b.p) / 6.0
            } else {
                run * (a.work - b.work)
            };
            let slope = if deep - lo < 1.0e-6 {
                a.slope * w
            } else {
                (a.p - b.p) / (deep - lo) * w
            };
            add(0.0, w, a.p, b.p, force, slope);
            out.fresh = w;
        }
        // Snow pressed before springs back only a little.
        if ground.pack > 0.0 && shallow <= floor {
            let k = law.r_u * top.slope;
            let give = top.p / k;
            let hi = fmin(deep, floor);
            let lo = fmax(shallow, floor - give);
            // A level strip has `hi == lo` and still rests on its whole width.
            if hi > lo || (flat && deep > floor - give) {
                let w = if flat { width } else { (hi - lo) * run };
                let from = if flat { 0.0 } else { (deep - hi) * run };
                let p0 = top.p - k * (floor - hi);
                let p1 = top.p - k * (floor - lo);
                add(from, w, p0, p1, 0.5 * (p0 + p1) * w, k * w);
            }
        }
        // Debris on top is soft and light.
        if ground.loose > 1.0e-4 {
            let surface = ground.pack - ground.loose;
            if deep > surface {
                let lo = fmax(shallow, surface);
                let w = if flat { width } else { (deep - lo) * run };
                let room = 0.6 * ground.loose;
                let press = |x: f64| law.debris_k * x / (1.0 - fmin(x / room, 0.9));
                let (p0, p1) = (press(deep - surface), press(lo - surface));
                // Past the point where it locks, the snow below takes over.
                let cap = 2.0e4;
                let (p0, p1) = (fmin(p0, cap), fmin(p1, cap));
                add(0.0, w, p0, p1, 0.5 * (p0 + p1) * w, law.debris_k * w);
            }
        }
    }

    if out.force > 0.0 {
        out.arm = moment / out.force;
    }
    if out.slope > 0.0 {
        out.slope_arm = slope_moment / out.slope;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snow::{SnowPreset, SnowTuning};

    fn law() -> StripLaw {
        StripLaw {
            r_u: 15.0,
            debris_k: 6.0e4,
            crust: None,
        }
    }

    #[test]
    fn strip_matches_brute_force() {
        let t = SnowTuning::default();
        for preset in SnowPreset::ALL {
            let p = ContactProfile::from_column(&preset.column(1.5), &t);
            for (deep, shallow, pack) in [
                (0.003, -0.05, 0.0),
                (0.02, 0.012, 0.0),
                (0.2, 0.1, 0.0),
                (0.2, 0.2, 0.0),
                (0.2, 0.1, 0.15),
                (0.149, 0.1489, 0.15),
            ] {
                let g = Ground { pack, loose: 0.0 };
                let w = 0.1;
                let s = strip(&p, &law(), g, deep, shallow, w);
                let n = 40_000;
                let (mut f, mut m) = (0.0, 0.0);
                for i in 0..n {
                    let u = (i as f64 + 0.5) / n as f64;
                    let d = deep + (shallow - deep) * u;
                    let q = if d >= pack {
                        p.pressure(d)
                    } else {
                        let top = p.loading(pack);
                        fmax(0.0, top.p - 15.0 * top.slope * (pack - d))
                    };
                    f += q * w / n as f64;
                    m += q * u * w * w / n as f64;
                }
                assert!(
                    (s.force - f).abs() <= 0.02 * f + 1.0e-6,
                    "{preset:?} {deep} {shallow} {pack}: {} vs {f}",
                    s.force
                );
                if f > 1.0 {
                    assert!(
                        (s.arm - m / f).abs() < 0.08 * w,
                        "{preset:?} {deep} {shallow} {pack}: arm {} vs {}",
                        s.arm,
                        m / f
                    );
                }
            }
        }
    }

    #[test]
    fn slope_matches_finite_difference() {
        let p = ContactProfile::from_column(
            &SnowPreset::FirmGroomed.column(1.5),
            &SnowTuning::default(),
        );
        let g = Ground::default();
        let h = 1.0e-7;
        let at = |d: f64| strip(&p, &law(), g, 0.003 + d, -0.06 + d, 0.09);
        let fd = (at(h).force - at(-h).force) / (2.0 * h);
        assert!((at(0.0).slope / fd - 1.0).abs() < 0.02);
    }
}
