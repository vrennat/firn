//! What a snow surface looks and sounds like.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(usize)]
pub enum SurfaceKind {
    #[default]
    Powder,
    Groomed,
    WindPack,
    Ice,
    Crust,
    /// Corn or slush.
    Wet,
    Hoar,
    Rock,
}

pub const SURFACE_KINDS: usize = 8;

impl SurfaceKind {
    pub const ALL: [Self; SURFACE_KINDS] = [
        Self::Powder,
        Self::Groomed,
        Self::WindPack,
        Self::Ice,
        Self::Crust,
        Self::Wet,
        Self::Hoar,
        Self::Rock,
    ];
}

/// Appearance of a surface. Every field can be blended linearly.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceDesc {
    /// Share of each [`SurfaceKind`]. Sums to 1.
    pub weights: [f32; SURFACE_KINDS],
    pub grain_mm: f32,
    pub density: f32,
    /// 0 is dry, 1 is soaked.
    pub wetness: f32,
    pub temperature: f32,
    /// 0 is bottomless powder, 1 is boilerplate. Log scale of stiffness.
    pub hardness: f32,
    /// Snow over the ground, m.
    pub depth: f32,
}

impl Default for SurfaceDesc {
    fn default() -> Self {
        Self::of(SurfaceKind::Powder)
    }
}

impl SurfaceDesc {
    pub fn of(kind: SurfaceKind) -> Self {
        let mut weights = [0.0; SURFACE_KINDS];
        weights[kind as usize] = 1.0;
        Self {
            weights,
            grain_mm: 0.5,
            density: 200.0,
            wetness: 0.0,
            temperature: -5.0,
            hardness: 0.3,
            depth: 1.0,
        }
    }

    pub fn weight(&self, kind: SurfaceKind) -> f32 {
        self.weights[kind as usize]
    }

    /// The kind with the largest share.
    pub fn dominant(&self) -> SurfaceKind {
        let mut best = 0;
        for i in 1..SURFACE_KINDS {
            if self.weights[i] > self.weights[best] {
                best = i;
            }
        }
        SurfaceKind::ALL[best]
    }

    /// Weighted sum. Weights should sum to 1.
    pub fn blend(parts: &[(&Self, f32)]) -> Self {
        let mut out = Self {
            weights: [0.0; SURFACE_KINDS],
            grain_mm: 0.0,
            density: 0.0,
            wetness: 0.0,
            temperature: 0.0,
            hardness: 0.0,
            depth: 0.0,
        };
        for (p, w) in parts {
            for i in 0..SURFACE_KINDS {
                out.weights[i] += p.weights[i] * w;
            }
            out.grain_mm += p.grain_mm * w;
            out.density += p.density * w;
            out.wetness += p.wetness * w;
            out.temperature += p.temperature * w;
            out.hardness += p.hardness * w;
            out.depth += p.depth * w;
        }
        out
    }
}
