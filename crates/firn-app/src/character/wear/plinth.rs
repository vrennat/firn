//! A round block of snow to stand on in the wardrobe.

use super::cloth::{Node, Surface, mix, noise};
use super::figure::Slice;
use super::material::{Material, Slot, Weave};
use super::{Detail, Maker};
use crate::character::skeleton::{BONE_COUNT, Bone};
use glam::{Vec2, Vec3};

/// The block hangs from a place of its own after the bones, so that a skier
/// who shifts on the skis does not rock it.
pub const BONE: usize = BONE_COUNT;

/// Radius and height of the outline from the bottom up, m.
const OUTLINE: [(f32, f32); 8] = [
    (0.94, -0.44),
    (1.02, -0.40),
    (1.09, -0.27),
    (1.12, -0.15),
    (1.115, -0.075),
    (1.09, -0.030),
    (1.04, -0.008),
    (0.95, -0.003),
];

pub(super) fn make(m: &mut Maker<'_>) {
    let (ice, snow) = ([0.20, 0.46, 0.70], [0.80, 0.86, 0.95]);
    m.paint(
        Slot::Plinth,
        Material::new([snow, ice, ice], Weave::Fleece)
            .gloss(0.12)
            .folds(0.),
    );
    let cols = if m.detail == Detail::Close { 72 } else { 36 };
    let mut s = Surface::default();
    let hold = super::cloth::Hold::one(Bone::Pelvis);
    let grid = s.tube(OUTLINE.len(), cols, |r, a| {
        let (radius, y) = OUTLINE[r];
        let round = Slice {
            y,
            z: 0.,
            side: 1.,
            front: 1.,
            back: 1.,
            square: 1.,
        };
        // Cut by hand, not turned on a lathe.
        let rough = noise(Vec2::new(a * 3.2, y * 9.)) - 0.5;
        let p = round.at(a) * Vec3::new(radius, 1., radius);
        let low = ((-0.10 - y) / 0.3).clamp(0., 1.);
        let p = p + Vec3::new(p.x, 0., p.z) * rough * mix(0.006, 0.05, low);
        Node::new(p, Slot::Plinth, hold)
            .panels(-0.20 - y - 0.06 * rough, -0.2)
            .open(mix(1., 0.6, low))
            .snow(0.)
    });
    let top: Vec<_> = grid.row(OUTLINE.len() - 1).take(cols).collect();
    s.cap(&top, Vec3::Y, 0.);
    // Use a single continuous grain across the fan, including its centre.
    for node in &mut s.nodes {
        node.cloth = Vec2::new(node.p.x, node.p.z);
    }
    let from = m.mesh.vertices.len();
    m.add(&s);
    for v in &mut m.mesh.vertices[from..] {
        v.joints = [BONE as u8, 0, 0, 0];
        v.weights = [255, 0, 0, 0];
    }
}
