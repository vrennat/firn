//! A round block of snow to stand on in the wardrobe.

use super::Detail;
use super::body::Hold;
use super::field::{mix, noise};
use super::material::{Material, Slot, Weave};
use super::sew::{Corner, Piece};
use crate::character::hair;
use crate::character::skeleton::Bone;
use crate::mesh::SkinMesh;
use glam::{Vec2, Vec3};

/// The block hangs from a place of its own after the bones and the hair, so that a skier
/// who shifts on the skis does not rock it.
pub const BONE: usize = hair::END;

/// Radius and height of the outline from the bottom up, m, to the middle.
const OUTLINE: [(f32, f32); 9] = [
    (0.94, -0.44),
    (1.02, -0.40),
    (1.09, -0.27),
    (1.12, -0.15),
    (1.115, -0.075),
    (1.09, -0.030),
    (1.04, -0.008),
    (0.95, -0.003),
    (0.0, 0.0),
];

pub fn paint() -> (Slot, Material) {
    let (ice, snow) = ([0.20, 0.46, 0.70], [0.80, 0.86, 0.95]);
    let snow = Material::new([snow, ice, ice], Weave::Fleece);
    (Slot::Plinth, snow.gloss(0.12).folds(0.))
}

pub fn make(detail: Detail) -> SkinMesh {
    let cols = if detail == Detail::Close { 72 } else { 36 };
    let at = |r: usize, k: usize| {
        let (radius, y) = OUTLINE[r];
        let a = k as f32 / cols as f32 * std::f32::consts::TAU;
        // Cut by hand, not turned on a lathe.
        let rough = noise(Vec2::new(a * 3.2, y * 9.)) - 0.5;
        let low = ((-0.10 - y) / 0.3).clamp(0., 1.);
        let r = radius * (1. + rough * mix(0.006, 0.05, low));
        (Vec3::new(a.sin() * r, y, a.cos() * r), rough, low)
    };
    let mut out = Piece::default();
    for r in 0..OUTLINE.len() {
        for k in 0..cols {
            let (p, rough, low) = at(r, k);
            let (a, b) = (
                at(r.saturating_sub(1), k).0,
                at((r + 1).min(OUTLINE.len() - 1), k).0,
            );
            let side = Vec3::new(p.z, 0., -p.x).normalize_or(Vec3::X);
            let n = side.cross(b - a).normalize_or(Vec3::Y);
            let n = if r + 1 == OUTLINE.len() {
                Vec3::Y
            } else {
                n * n.dot(p).signum()
            };
            let mut c = Corner::new(p, n, Slot::Plinth, Hold::one(Bone::Pelvis));
            c.cloth = Vec2::new(p.x, p.z);
            c.second = -0.20 - p.y - 0.06 * rough;
            (c.open, c.snow) = (mix(1., 0.6, low), 0.);
            out.corners.push(c);
        }
    }
    let id = |r: usize, k: usize| (r * cols + k % cols) as u32;
    for r in 0..OUTLINE.len() - 1 {
        for k in 0..cols {
            let (a, b, c, d) = (id(r, k), id(r, k + 1), id(r + 1, k + 1), id(r + 1, k));
            out.tris.push([a, b, c]);
            if r + 2 < OUTLINE.len() {
                out.tris.push([a, c, d]);
            }
        }
    }
    let mut mesh = out.written();
    for v in &mut mesh.vertices {
        (v.joints, v.weights) = ([BONE as u8, 0, 0, 0], [255, 0, 0, 0]);
    }
    mesh
}
