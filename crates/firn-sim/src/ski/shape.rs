//! A ski as continuous functions of distance along it.
//!
//! `s` is metres from the boot centre, positive toward the tip.

use serde::{Deserialize, Serialize};

use crate::math::{clamp, fabs, pow, sqrt};

/// Half the rigid length under the boot, m. Bindings let the ski flex almost
/// freely under the boot, so this is much shorter than the boot sole. A longer
/// rigid patch would bridge over the groove and leave no pressure underfoot.
pub const CLAMP: f64 = 0.05;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkiPreset {
    Carver,
    #[default]
    AllMountain,
    Powder,
    // Append only. Tapes and multiplayer use these indices.
    Compact,
    Float,
    UltraCompact,
    TwinTip,
    FlatTail,
}

impl SkiPreset {
    pub const ALL: [Self; 8] = [
        Self::Carver,
        Self::AllMountain,
        Self::Powder,
        Self::Compact,
        Self::Float,
        Self::UltraCompact,
        Self::TwinTip,
        Self::FlatTail,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Carver => "Carver",
            Self::AllMountain => "All-mountain",
            Self::Powder => "Powder",
            Self::Compact => "Compact",
            Self::Float => "Float",
            Self::UltraCompact => "Ultra-compact",
            Self::TwinTip => "Twin tip",
            Self::FlatTail => "Flat tail",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkiShape {
    /// m
    pub length: f64,
    /// Width at the narrowest point, m.
    pub waist: f64,
    /// Sidecut radius, m.
    pub radius: f64,
    /// Boot centre behind the middle of the ski, m.
    pub setback: f64,
    /// Length over which the front and back widen, from the boot, m. Beyond
    /// this the ski narrows to its rounded end.
    pub wide_tip: f64,
    pub wide_tail: f64,
    /// Height of the unloaded middle above the contact points, m.
    pub camber: f64,
    /// Distance from the boot at which the base starts to rise, m.
    pub rise_from_tip: f64,
    pub rise_from_tail: f64,
    /// Height of the very ends, m.
    pub rise_tip: f64,
    pub rise_tail: f64,
    /// Bending stiffness under the boot and at the ends, N·m².
    pub bend_mid: f64,
    pub bend_tip: f64,
    pub bend_tail: f64,
    /// Torsional stiffness under the boot and at the ends, N·m².
    pub twist_mid: f64,
    pub twist_end: f64,
    /// Thickness under the boot and at the ends, m.
    pub thick_mid: f64,
    pub thick_end: f64,
}

impl SkiShape {
    pub fn preset(preset: SkiPreset) -> Self {
        match preset {
            // A short, wide skiboard, with 62 cm of running length and
            // a centred binding. The boot and binding stay full sized.
            SkiPreset::UltraCompact => Self {
                length: 0.90,
                waist: 0.112,
                radius: 5.3,
                setback: 0.,
                wide_tip: 0.334,
                wide_tail: 0.334,
                camber: 0.0015,
                rise_from_tip: 0.31,
                rise_from_tail: 0.31,
                rise_tip: 0.047,
                rise_tail: 0.047,
                bend_mid: 170.,
                bend_tip: 24.,
                bend_tail: 24.,
                twist_mid: 135.,
                twist_end: 30.,
                thick_mid: 0.016,
                thick_end: 0.006,
            },
            SkiPreset::TwinTip => Self {
                length: 1.78,
                waist: 0.094,
                radius: 17.5,
                setback: 0.,
                wide_tip: 0.74,
                wide_tail: 0.74,
                camber: 0.004,
                rise_from_tip: 0.64,
                rise_from_tail: 0.64,
                rise_tip: 0.065,
                rise_tail: 0.065,
                bend_mid: 300.,
                bend_tip: 38.,
                bend_tail: 38.,
                twist_mid: 200.,
                twist_end: 45.,
                thick_mid: 0.018,
                thick_end: 0.007,
            },
            // Keep the mount, stiffness, swing weight and sidecut identical
            // to the twin. Only the last part of the base changes.
            SkiPreset::FlatTail => Self {
                rise_from_tail: 0.79,
                rise_tail: 0.010,
                ..Self::preset(SkiPreset::TwinTip)
            },
            SkiPreset::Compact | SkiPreset::Float => {
                let mut ski = Self::preset(SkiPreset::AllMountain);
                let long = preset == SkiPreset::Float;
                let ratio = if long { 195. / 180. } else { 165. / 180. };
                // Preserve sidecut depth as the contact points move.
                ski.length *= ratio;
                ski.radius *= ratio * ratio;
                ski.setback *= ratio;
                ski.wide_tip *= ratio;
                ski.wide_tail *= ratio;
                ski.rise_from_tip *= ratio;
                ski.rise_from_tail *= ratio;
                if long {
                    ski.waist = 0.115;
                    ski.bend_mid *= 1.25;
                    ski.bend_tip *= 1.25;
                    ski.bend_tail *= 1.25;
                }
                ski
            }
            SkiPreset::Carver => Self {
                length: 1.70,
                waist: 0.068,
                radius: 14.0,
                // Preserve the long running edge on ice. Start the kick
                // close to the end and bring the boot nearer the centre
                // so the leading tail planes when the skier runs switch.
                setback: 0.020,
                wide_tip: 0.78,
                wide_tail: 0.70,
                camber: 0.006,
                rise_from_tip: 0.74,
                rise_from_tail: 0.695,
                rise_tip: 0.060,
                rise_tail: 0.072,
                bend_mid: 340.0,
                bend_tip: 45.0,
                bend_tail: 60.0,
                twist_mid: 260.0,
                twist_end: 60.0,
                thick_mid: 0.018,
                thick_end: 0.007,
            },
            SkiPreset::AllMountain => Self {
                length: 1.80,
                waist: 0.096,
                radius: 18.0,
                setback: 0.07,
                wide_tip: 0.76,
                wide_tail: 0.70,
                camber: 0.004,
                rise_from_tip: 0.62,
                rise_from_tail: 0.68,
                rise_tip: 0.070,
                rise_tail: 0.045,
                bend_mid: 300.0,
                bend_tip: 32.0,
                bend_tail: 45.0,
                twist_mid: 200.0,
                twist_end: 45.0,
                thick_mid: 0.018,
                thick_end: 0.007,
            },
            SkiPreset::Powder => Self {
                length: 1.86,
                waist: 0.115,
                radius: 24.0,
                setback: 0.08,
                wide_tip: 0.66,
                wide_tail: 0.60,
                camber: 0.002,
                rise_from_tip: 0.46,
                rise_from_tail: 0.52,
                rise_tip: 0.085,
                rise_tail: 0.045,
                bend_mid: 280.0,
                bend_tip: 28.0,
                bend_tail: 38.0,
                twist_mid: 170.0,
                twist_end: 38.0,
                thick_mid: 0.018,
                thick_end: 0.007,
            },
        }
    }

    /// Position of the tip, m.
    #[inline]
    pub fn tip(&self) -> f64 {
        0.5 * self.length + self.setback
    }

    /// Position of the tail, m. Negative.
    #[inline]
    pub fn tail(&self) -> f64 {
        self.setback - 0.5 * self.length
    }

    pub fn half_width(&self, s: f64) -> f64 {
        let (wide, end) = if s >= 0.0 {
            (self.wide_tip, self.tip())
        } else {
            (self.wide_tail, -self.tail())
        };
        let a = fabs(s);
        let inside = if a < wide { a } else { wide };
        let w = 0.5 * self.waist + inside * inside / (2.0 * self.radius);
        if a <= wide {
            return w;
        }
        // Rounded end.
        let t = clamp((a - wide) / (end - wide), 0.0, 1.0);
        w * sqrt(1.0 - t * t * t)
    }

    /// Height of the unloaded base above the plane under the boot, m.
    pub fn base(&self, s: f64) -> f64 {
        self.base_and_slope(s).0
    }

    /// Unloaded base height and its slope along `s`.
    pub fn base_and_slope(&self, s: f64) -> (f64, f64) {
        let (from, rise, end) = if s >= 0.0 {
            (self.rise_from_tip, self.rise_tip, self.tip())
        } else {
            (self.rise_from_tail, self.rise_tail, -self.tail())
        };
        let sign = if s >= 0.0 { 1.0 } else { -1.0 };
        let a = fabs(s);
        // Camber: flat under the boot, lowest where the rise begins.
        let u = clamp((a - CLAMP) / (from - CLAMP), 0.0, 1.0);
        let mut h = -self.camber * u * u * (3.0 - 2.0 * u);
        let mut dh = -self.camber * 6.0 * u * (1.0 - u) / (from - CLAMP);
        if a > from {
            let t = (a - from) / (end - from);
            h += rise * pow(t, 2.2);
            dh += rise * 2.2 * pow(t, 1.2) / (end - from);
        }
        (h, dh * sign)
    }

    /// Bending stiffness, N·m².
    pub fn bend(&self, s: f64) -> f64 {
        let end = if s >= 0.0 {
            self.bend_tip
        } else {
            self.bend_tail
        };
        end + (self.bend_mid - end) * self.falloff(s)
    }

    /// Torsional stiffness, N·m².
    pub fn twist(&self, s: f64) -> f64 {
        self.twist_end + (self.twist_mid - self.twist_end) * self.falloff(s)
    }

    pub fn thickness(&self, s: f64) -> f64 {
        self.thick_end + (self.thick_mid - self.thick_end) * self.falloff(s)
    }

    fn falloff(&self, s: f64) -> f64 {
        let end = if s >= 0.0 { self.tip() } else { -self.tail() };
        let t = clamp((fabs(s) - CLAMP) / (end - CLAMP), 0.0, 1.0);
        let k = 1.0 - t * t;
        k * sqrt(k)
    }

    /// How far the lowest edge sits below the boot when the ski is tilted by
    /// `edge` radians, m.
    pub fn edge_drop(&self, edge: f64) -> f64 {
        let (sin, cos) = (fabs(crate::math::sin(edge)), crate::math::cos(edge));
        (0..=100)
            .map(|i| {
                let s = self.tail() + self.length * f64::from(i) / 100.0;
                self.half_width(s) * sin - self.base(s) * cos
            })
            .fold(0.0, crate::math::fmax)
    }

    /// Mass per metre and rolling inertia per metre at `s`: kg/m and kg·m. Wood
    /// and glass at about 950 kg/m³ once the steel edges are counted.
    pub fn line_mass(&self, s: f64) -> (f64, f64) {
        let b = 2.0 * self.half_width(s);
        let m = 950.0 * b * self.thickness(s);
        (m, m * b * b / 12.0)
    }

    /// Inertia of the ski about the leg above it, kg·m².
    pub fn swing(&self) -> f64 {
        let n = 200;
        let ds = self.length / f64::from(n);
        (0..n)
            .map(|i| {
                let s = self.tail() + (f64::from(i) + 0.5) * ds;
                self.line_mass(s).0 * s * s * ds
            })
            .sum()
    }

    /// Base area, m².
    pub fn area(&self) -> f64 {
        let n = 200;
        let ds = self.length / f64::from(n);
        (0..n)
            .map(|i| 2.0 * self.half_width(self.tail() + (f64::from(i) + 0.5) * ds) * ds)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_plausible_and_smooth() {
        for preset in SkiPreset::ALL {
            let ski = SkiShape::preset(preset);
            assert!((ski.tip() - ski.tail() - ski.length).abs() < 1.0e-12);
            assert!((ski.half_width(0.0) * 2.0 - ski.waist).abs() < 1.0e-12);
            let area = ski.area();
            let swing = ski.swing();
            let (surface, inertia) = if preset == SkiPreset::UltraCompact {
                (0.10..0.11, 0.055..0.075)
            } else {
                (0.12..0.26, 0.3..0.8)
            };
            assert!(surface.contains(&area), "{preset:?} area {area}");
            assert!(inertia.contains(&swing), "{preset:?} swing {swing}");
            let mut s = ski.tail() + 0.01;
            while s < ski.tip() - 0.01 {
                let (_, d) = ski.base_and_slope(s);
                let e = 1.0e-6;
                let fd = (ski.base(s + e) - ski.base(s - e)) / (2.0 * e);
                assert!((d - fd).abs() < 1.0e-4, "{preset:?} at {s}: {d} vs {fd}");
                s += 0.013;
            }
        }
    }
}
