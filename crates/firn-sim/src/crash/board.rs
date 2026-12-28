//! One unloaded ski. Sample the selected shape once at handoff. A long
//! shovel and a short tail have different leverage about the binding.
use super::*;
use crate::math::{cos, sin, smoothstep};
use crate::ski::{Ski, SkiShape};
use crate::snapshot::{SKI_NODES, SkiNode};

const UNLOAD: f64 = 0.085;

/// Frozen at take-off from the beam solver. A recorded start contains
/// only the rigid feet, so it must not inherit a previous run's bend.
#[derive(Clone, Debug)]
struct Flex {
    nodes: [SkiNode; SKI_NODES],
    edges: [[DVec3; 2]; 5],
}

#[derive(Clone, Debug)]
pub(super) struct Board {
    nodes: [SkiNode; SKI_NODES],
    flex: Option<[Flex; 2]>,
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
            flex: None,
            edges,
            radius: shape.waist * 0.55,
            area: shape.area(),
        }
    }

    pub fn ends(&self) -> (DVec3, DVec3) {
        let at = |node: SkiNode| DVec3::new(0., node.height, node.s);
        (at(self.nodes[0]), at(self.nodes[SKI_NODES - 1]))
    }

    pub fn release(&mut self) {
        self.flex = None;
    }

    pub fn edge(&self, ski: usize, index: usize, negative: bool, time: f64) -> DVec3 {
        let mut end = self.edges[index];
        if negative {
            end.x = -end.x;
        }
        if let Some(flex) = &self.flex {
            let at = flex[ski].edges[index][usize::from(negative)];
            return at.lerp(end, smoothstep(0., UNLOAD, time));
        }
        end
    }

    pub fn nodes(&self, ski: usize, time: f64) -> [SkiNode; SKI_NODES] {
        let mut nodes = self.nodes;
        if let Some(flex) = &self.flex {
            let release = smoothstep(0., UNLOAD, time);
            for (node, at) in nodes.iter_mut().zip(&flex[ski].nodes) {
                node.height = at.height + (node.height - at.height) * release;
                node.twist = at.twist * (1. - release);
            }
        }
        nodes
    }
}

impl Ragdoll {
    /// Measure each loaded beam once. Its edges and the drawn ski then
    /// straighten together rather than snapping on the first contact.
    pub(crate) fn leaving(start: &CrashStart, skis: &[Ski; 2]) -> Self {
        let mut rag = Self::equipped(start, &skis[0].shape);
        let board = &mut rag.board;
        board.flex = Some(skis.each_ref().map(|ski| Flex {
            nodes: board.nodes.map(|mut node| {
                (node.height, node.twist) = ski.deflection(node.s);
                node
            }),
            edges: board.edges.map(|p| {
                let (height, twist) = ski.deflection(p.z);
                [p.x, -p.x].map(|x| DVec3::new(x * cos(twist), height + x * sin(twist), p.z))
            }),
        }));
        rag
    }

    pub(super) fn unload(&mut self) {
        if self.elapsed >= UNLOAD {
            self.board.release();
        }
    }
}
