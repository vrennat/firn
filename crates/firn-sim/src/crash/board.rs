//! One unloaded ski. Sample the selected shape once at handoff. A long
//! shovel and a short tail have different leverage about the binding.
use super::*;
use crate::ski::{Ski, SkiShape};
use crate::snapshot::{SKI_NODES, SkiNode};

#[derive(Clone, Debug)]
pub(super) struct Board {
    pub nodes: [SkiNode; SKI_NODES],
    pub edges: [DVec3; 5],
    pub radius: f64,
    pub area: f64,
}

impl Board {
    pub fn new(shape: &SkiShape) -> Self {
        let nodes = core::array::from_fn(|i| {
            let s = shape.tail() + shape.length * i as f64 / (SKI_NODES - 1) as f64;
            SkiNode {
                s,
                height: shape.base(s),
                twist: 0.,
            }
        });
        // Corresponding edges near each end, the points at which
        // the rocker leaves the snow, and the waist under the boot.
        let edges = [
            shape.tail() * 0.98,
            -shape.rise_from_tail,
            0.,
            shape.rise_from_tip,
            shape.tip() * 0.98,
        ]
        .map(|s| DVec3::new(shape.half_width(s), shape.base(s), s));
        Self {
            nodes,
            edges,
            radius: shape.waist * 0.55,
            area: shape.area(),
        }
    }

    pub fn ends(&self) -> (DVec3, DVec3) {
        let at = |node: SkiNode| DVec3::new(0., node.height, node.s);
        (at(self.nodes[0]), at(self.nodes[SKI_NODES - 1]))
    }
}

impl Ragdoll {
    /// The live beams stop advancing on the tick of the fall. Let them
    /// unload into the rigid ski over the first few frames.
    pub(crate) fn unload(&self, skis: &[Ski; 2], out: &mut Snapshot) {
        if self.elapsed >= 0.085 {
            return;
        }
        let release = crate::math::smoothstep(0., 0.085, self.elapsed);
        for (ski, snap) in skis.iter().zip(&mut out.skis) {
            for node in &mut snap.nodes {
                let (height, twist) = ski.deflection(node.s);
                node.height = height + (node.height - height) * release;
                node.twist = twist * (1. - release);
            }
        }
    }
}
