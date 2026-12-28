//! Once a binding releases, each ski is a rigid body. The collision
//! segments and edge samples are shared by the fall and the rise.
use super::SkiPreset;
use crate::ski::SkiShape;
use crate::snapshot::{SKI_NODES, SkiNode};
use glam::DVec3;

#[derive(Clone, Debug)]
pub(super) struct Ski {
    pub preset: SkiPreset,
    pub ends: [f64; 2],
    pub inside: [f64; 2],
    pub support: [f64; 2],
    pub running: [f64; 2],
    pub edge: [DVec3; 5],
    pub nodes: [SkiNode; SKI_NODES],
}

impl Ski {
    pub fn new(preset: SkiPreset) -> Self {
        use SkiPreset::*;
        // Tapes of the original five skis depend on the same rigid body
        // and contact locations. New equipment uses its own dimensions.
        if matches!(preset, Carver | AllMountain | Powder | Compact | Float) {
            let rocker = |s: f64| (s.abs() - 0.68).max(0.) * if s > 0. { 0.42 } else { 0.14 };
            return Self {
                preset,
                ends: [-0.88, 0.88],
                inside: [-0.84, 0.80],
                support: [-0.8, 0.72],
                running: [-0.68, 0.68],
                edge: core::array::from_fn(|i| {
                    let s = i as f64 * 0.44 - 0.88;
                    DVec3::new(0.05, rocker(s), s)
                }),
                nodes: core::array::from_fn(|i| {
                    let s = (i as f64 - 8.) * 0.11;
                    SkiNode {
                        s,
                        height: rocker(s),
                        twist: 0.,
                    }
                }),
            };
        }
        let shape = SkiShape::preset(preset);
        let ends = [shape.tail(), shape.tip()];
        let [back, front] = [-shape.rise_from_tail, shape.rise_from_tip];
        // Round off the last few centimetres for the limb capsules.
        // Sample just inside each end so that the edge has some width.
        let [tail, tip] = ends.map(|s| s * 0.95);
        Self {
            preset,
            ends,
            inside: [tail, tip],
            support: [back, front],
            running: [back, front],
            edge: [tail, back, 0., front, tip]
                .map(|s| DVec3::new(shape.half_width(s), shape.base(s), s)),
            nodes: core::array::from_fn(|i| {
                let s = shape.tail() + shape.length * i as f64 / (SKI_NODES - 1) as f64;
                SkiNode {
                    s,
                    height: shape.base(s),
                    twist: 0.,
                }
            }),
        }
    }
}
