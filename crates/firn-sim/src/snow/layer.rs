//! A vertical column of snow layers (SPEC section 6.1).

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

pub const MAX_LAYERS: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grain {
    #[default]
    New,
    Decomposing,
    Rounded,
    WindPacked,
    Faceted,
    DepthHoar,
    SurfaceHoar,
    MeltForm,
    Crust,
    Ice,
    Groomed,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// kg per m² of map area, ice plus liquid water. The conserved quantity.
    pub mass: f64,
    /// kg/m³, ice plus liquid water.
    pub density: f64,
    /// °C, at most 0.
    pub temperature: f64,
    /// Liquid water as a share of `mass`, 0 to about 0.15.
    pub water: f64,
    pub grain: Grain,
    pub grain_mm: f64,
    /// 0 is loose, 1 is fully sintered.
    pub bond: f64,
    /// Hours since it fell.
    pub age: f64,
}

impl Layer {
    /// Vertical thickness, m.
    #[inline]
    pub fn thickness(&self) -> f64 {
        self.mass / self.density
    }
}

/// Layers from the ground up. The last one is at the surface.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnowColumn {
    pub layers: Vec<Layer>,
}

impl SnowColumn {
    pub fn depth(&self) -> f64 {
        self.layers.iter().map(Layer::thickness).sum()
    }
    pub fn mass(&self) -> f64 {
        self.layers.iter().map(|l| l.mass).sum()
    }
    pub fn surface(&self) -> Option<&Layer> {
        self.layers.last()
    }
}
