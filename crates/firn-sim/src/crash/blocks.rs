//! Rocks built from convex blocks: how a limb meets them and how far off they are.
//! Blocks overlap, and together they are one solid. A face that lies inside a
//! neighbour is no way out.
use super::*;
use crate::math::{clamp, fmax, fmin};
use crate::terrain::{RockPlane, Terrain};
use alloc::vec::Vec;
use core::ops::Range;

/// The blocks near a limb.
#[derive(Default)]
pub(super) struct Blocks {
    planes: Vec<RockPlane>,
    each: Vec<Range<usize>>,
}

fn off(p: DVec3, plane: &RockPlane) -> f64 {
    (p - plane.point).dot(plane.normal)
}

fn inside(p: DVec3, block: &[RockPlane], by: f64) -> bool {
    block.iter().all(|f| off(p, f) < -by)
}

/// The signed gap between a line and a block, where along the line it is, and the way
/// out there. Never more than the true gap, and the same as it in front of a face.
fn apart(line: [DVec3; 2], block: &[RockPlane]) -> (f64, f64, DVec3) {
    let (gap, _, n) = nearest(line, block);
    // A limb that lies flat on a face rests on the middle of what touches.
    let mut touching = [0., 1.];
    for f in block {
        let room = gap + 1e-4 - off(line[0], f);
        let slope = (line[1] - line[0]).dot(f.normal);
        if slope > 1e-9 {
            touching[1] = fmin(touching[1], room / slope);
        } else if slope < -1e-9 {
            touching[0] = fmax(touching[0], room / slope);
        }
    }
    (gap, 0.5 * (touching[0] + touching[1]), n)
}

fn nearest([a, b]: [DVec3; 2], block: &[RockPlane]) -> (f64, f64, DVec3) {
    // The outermost plane at a place on the line, and how the gap to it grows along it.
    let outermost = |s: f64, grows: f64| {
        let p = a.lerp(b, s);
        let mut best = (f64::MIN, 0., DVec3::Y);
        for f in block {
            let d = off(p, f);
            let slope = (b - a).dot(f.normal);
            if d > best.0 + 1e-12 || (d > best.0 - 1e-12 && slope * grows > best.1 * grows) {
                best = (d, slope, f.normal);
            }
        }
        best
    };
    let mut left = (0., outermost(0., 1.));
    if left.1.1 >= 0. {
        return (left.1.0, 0., left.1.2);
    }
    let mut right = (1., outermost(1., -1.));
    if right.1.1 <= 0. {
        return (right.1.0, 1., right.1.2);
    }
    // The gap is a convex function of the place: go to where the two planes meet
    // until no other one lies further out there.
    for _ in 0..block.len() {
        let ((s0, (d0, k0, n0)), (s1, (d1, k1, n1))) = (left, right);
        let s = clamp((d1 - k1 * s1 - d0 + k0 * s0) / (k0 - k1), s0, s1);
        let level = d0 + k0 * (s - s0);
        let here = outermost(s, 1.);
        if here.0 <= level + 1e-9 {
            // Over an edge the way out leans on both faces and not along the line.
            let n = n0 * k1 - n1 * k0;
            return (level, s, n.normalize_or(n0));
        }
        if here.1 < 0. {
            left = (s, here);
        } else {
            right = (s, here);
        }
    }
    let (d, _, n) = left.1;
    (d, left.0, n)
}

impl Blocks {
    /// Takes up the blocks within `reach` of a place, in place of those before.
    pub(super) fn near(&mut self, terrain: &dyn Terrain, at: DVec3, reach: f64) {
        self.planes.clear();
        self.each.clear();
        terrain.rock_blocks(at.x, at.z, reach, &mut |block| {
            let from = self.planes.len();
            self.planes.extend_from_slice(block);
            self.each.push(from..self.planes.len());
        });
    }

    pub(super) fn len(&self) -> usize {
        self.each.len()
    }

    fn block(&self, i: usize) -> &[RockPlane] {
        &self.planes[self.each[i].clone()]
    }

    /// The gap between a line and the rock. Below zero the line goes into it.
    pub(super) fn gap(&self, line: [DVec3; 2]) -> f64 {
        (0..self.len())
            .map(|i| apart(line, self.block(i)).0)
            .fold(f64::MAX, fmin)
    }

    fn buried(&self, p: DVec3, but: usize) -> bool {
        (0..self.len()).any(|i| i != but && inside(p, self.block(i), 1e-6))
    }

    /// The first place straight above a point in the rock that is out of it.
    fn above(&self, mut p: DVec3) -> DVec3 {
        for _ in 0..self.len() {
            let Some(i) = (0..self.len()).find(|&i| inside(p, self.block(i), 1e-6)) else {
                break;
            };
            let up = self.block(i).iter().filter(|f| f.normal.y > 1e-6);
            p.y += up.map(|f| -off(p, f) / f.normal.y).fold(f64::MAX, fmin);
        }
        p
    }

    /// Where along a limb of radius `r` it first meets block `i`, the point of the rock
    /// and the way out. None if only a face inside a neighbour is in the way.
    pub(super) fn sweep(
        &self,
        i: usize,
        start: [DVec3; 2],
        end: [DVec3; 2],
        r: f64,
    ) -> Option<(f64, DVec3, DVec3)> {
        let block = self.block(i);
        let bound = fmax(start[0].distance(end[0]), start[1].distance(end[1]));
        let mut t = 0.;
        for _ in 0..16 {
            let line = [0, 1].map(|k| start[k].lerp(end[k], t));
            let (gap, u, n) = apart(line, block);
            if gap - r < 1e-6 {
                let p = line[0].lerp(line[1], u);
                let rock = p - n * gap;
                if !self.buried(rock + n * 1e-4, i) {
                    return Some((u, rock, n));
                }
                if gap >= 0. {
                    // In front of the block the neighbour holds the limb.
                    return None;
                }
                // Inside it the nearest face that leads into the open does. At the
                // bottom of a notch between two blocks that is far off to the side,
                // and the way up is short.
                let top = self.above(p);
                let side = block
                    .iter()
                    .map(|f| (off(p, f), f.normal))
                    .filter(|&(d, n)| !self.buried(p - n * (d - 1e-4), i))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .filter(|&(d, _)| -d <= top.y - p.y + 1e-9);
                return Some(side.map_or((u, top, DVec3::Y), |(d, n)| (u, p - n * d, n)));
            }
            if gap - r > bound * (1. - t) {
                return None;
            }
            t += (gap - r) / bound;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(at: DVec3, half: DVec3) -> [RockPlane; 6] {
        [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| RockPlane {
            point: at + normal * half,
            normal,
        })
    }

    fn rock(blocks: &[[RockPlane; 6]]) -> Blocks {
        let mut b = Blocks::default();
        for block in blocks {
            let from = b.planes.len();
            b.planes.extend_from_slice(block);
            b.each.push(from..b.planes.len());
        }
        b
    }

    #[test]
    fn a_limb_stops_at_a_face_an_edge_and_a_thin_fin() {
        let b = rock(&[cube(DVec3::ZERO, DVec3::new(0.02, 1., 1.))]);
        let limb = |x: f64| [DVec3::new(x, 0., -0.2), DVec3::new(x, 0., 0.2)];
        // One step takes it right through the fin.
        let (_, p, n) = b.sweep(0, limb(0.5), limb(-0.5), 0.1).unwrap();
        assert!((p.x - 0.02).abs() < 1e-5 && n == DVec3::X);
        assert!(b.sweep(0, limb(0.5), limb(0.2), 0.1).is_none());
        // Both ends are clear and the middle comes down on the edge at the top.
        let over = |y: f64| [DVec3::new(-0.5, y, 0.), DVec3::new(0.5, y, 0.)];
        let (u, p, n) = b.sweep(0, over(1.5), over(0.9), 0.1).unwrap();
        assert!((u - 0.5).abs() < 0.03 && (p.y - 1.).abs() < 1e-5);
        assert!(n.dot(DVec3::Y) > 0.999, "{n}");
    }

    #[test]
    fn a_face_inside_a_neighbour_never_pushes() {
        // Side by side with an overlap of 0.4 m.
        let b = rock(&[
            cube(DVec3::ZERO, DVec3::ONE),
            cube(DVec3::X * 1.6, DVec3::ONE),
        ]);
        let at = |x: f64, y: f64| [DVec3::new(x, y, -0.1), DVec3::new(x, y, 0.1)];
        // Just inside the face x = 1 of the first, which lies in the second.
        let held = at(0.95, 0.7);
        for i in 0..2 {
            let (_, p, n) = b.sweep(i, held, held, 0.1).unwrap();
            assert_eq!(n, DVec3::Y);
            assert!((p.y - 1.).abs() < 1e-9);
        }
        // Across the bottom of a notch the sides are further off than the way up.
        let slope = |x: f64| {
            let mut block = cube(DVec3::X * x, DVec3::new(1., 1., 4.));
            let n = DVec3::new(-x, 0.5, 0.).normalize();
            block[usize::from(x > 0.)] = RockPlane {
                point: DVec3::ZERO,
                normal: n,
            };
            block
        };
        let b = rock(&[slope(-0.6), slope(0.6)]);
        let low = [DVec3::new(0., -0.05, -0.1), DVec3::new(0., -0.05, 0.1)];
        for i in 0..2 {
            let (_, p, n) = b.sweep(i, low, low, 0.1).unwrap();
            assert_eq!(n, DVec3::Y);
            assert!(p.y.abs() < 1e-6, "{p}");
        }
        // In the open corner over a step both faces hold.
        let b = rock(&[
            cube(DVec3::ZERO, DVec3::ONE),
            cube(DVec3::new(1.6, 1., 0.), DVec3::ONE),
        ]);
        let corner = at(0.55, 1.05);
        assert_eq!(b.sweep(0, corner, corner, 0.1).unwrap().2, DVec3::Y);
        assert_eq!(b.sweep(1, corner, corner, 0.1).unwrap().2, DVec3::NEG_X);
    }
}
