//! Forest conifers. All three meshes use the same limb frame and attachment;
//! only the number of cross sections and secondary shoots changes.
use super::{Colour, PropMat, SNOW, Vec3, level};
use crate::mesh::{PropMesh, PropVertex};
use crate::models::{COARSE, foliage_card, tri_ext};

/// Short upright and trailing growth between the long branches. A pair of
/// opposed shoots anchors the silhouette at all distances. Rotate the next
/// pair around the stem before going up to the following whorl.
pub(in crate::models) fn shoots(
    m: &mut PropMesh,
    seed: u64,
    count: usize,
    y: f32,
    r: f32,
    pine: Colour,
) {
    let mut random = firn_sim::math::Pcg32::new(seed, 457);
    for i in 0..count {
        let a = seed as f32 * 1.87 + i as f32 * 2.76 + random.range(-0.35, 0.35) as f32;
        let direction = level(a);
        let reach = r * random.range(0.51, 0.86) as f32;
        let top = (y + random.range(0.045, 0.084) as f32).min(0.994);
        let first = m.vertices.len();
        foliage_card(
            m,
            COARSE,
            Vec3::Y * top,
            direction,
            direction.cross(Vec3::Y),
            reach,
            0.43 * r,
            reach * random.range(0.31, 1.04) as f32,
            random.range(-1., 1.) as f32,
            pine,
            if i % 2 == 0 { 0. } else { 2. },
            0.21,
            0.04,
        );
        crate::branches::hinge(&mut m.vertices[first..], direction, top);
    }
}

pub(in crate::models) struct Limb {
    pub dir: Vec3,
    pub root: f32,
    pub reach: f32,
    pub width: f32,
    pub needles: Colour,
    pub layer: usize,
}

impl Limb {
    pub(in crate::models) fn draw(&self, m: &mut PropMesh, lod: usize) {
        let first = m.vertices.len();
        let phase = self.dir.x * 18. + self.dir.z * 9. + self.root * 137.;
        let load = 1. + 0.23 * phase.sin();
        // Heavy lower limbs sag. New growth near the leader reaches upwards.
        let dip = 0.13 + 0.14 * (phase * 2.4).sin() - 0.48 * self.root.powi(3)
            + if self.layer == 2 { -0.14 } else { 0.09 * load };
        let side = self.dir.cross(Vec3::Y);
        let at = |t: f32| {
            self.dir * (self.reach * t) + Vec3::Y * (self.root - self.reach * t * (dip + 0.26 * t))
        };
        if lod == 0 {
            // The fine tip is part of the spray. A tapered three-sided stub
            // carries the first fork, even with the snow shaken off.
            let wood =
                [0., 2.0944, 4.1888].map(|angle: f32| Vec3::Y * angle.cos() + side * angle.sin());
            for i in 0..3 {
                let [a, b] = [wood[i], wood[(i + 1) % 3]];
                let r = self.reach * 0.024;
                tri_ext(
                    m,
                    [at(0.) + a * r, at(0.) + b * r, at(0.77)],
                    [a, b, a + b],
                    [[0., 0.], [0.16, 0.], [0.08, 1.]],
                    [0.09, 0.05, 0.035, 0.],
                    [0.35, 0.35, 0.62],
                    [0., 0., 0.6],
                    PropMat::Bark,
                    0.,
                );
            }
        }
        if self.layer != 2 {
            self.drift(m, lod, at, phase, load);
        }

        // Split the outside of the fan into two drooping forks. At a distance
        // the axial spray widens to cover the same span.
        let flip = phase.cos().signum();
        let open = 0.37 + 0.22 * self.root;
        let sprays = [
            (0.055, 1.19, 0., [1.30, 1.52, 1.76][lod], flip * 0.39),
            (
                0.21,
                1.02,
                -flip * 0.99,
                if lod == 0 { 0.83 } else { 1.14 },
                -flip * 0.89,
            ),
            (0.38, 1.09, flip * 0.96, 0.73, flip * 0.94),
        ];
        for (i, &(t, end, across, wide, roll)) in sprays.iter().take(3 - lod).enumerate() {
            let from = at(t);
            let to = at(end) + side * (across * self.width);
            let axis = (to - from).with_y(0.);
            let dir = axis.normalize();
            foliage_card(
                m,
                COARSE,
                from,
                dir,
                dir.cross(Vec3::Y),
                axis.length(),
                self.width * wide,
                from.y - to.y + self.reach * if i == 0 { 0. } else { 0.14 },
                roll + phase.sin() * 0.21,
                self.needles,
                self.layer as f32,
                open,
                t,
            );
        }
        crate::branches::hinge(&mut m.vertices[first..], self.dir, self.root);
    }

    fn drift(&self, m: &mut PropMesh, lod: usize, at: impl Fn(f32) -> Vec3, phase: f32, load: f32) {
        let side = self.dir.cross(Vec3::Y);
        let depth = (self.reach * 0.121 + 0.004) * load;
        // A ridge and two independently loaded margins. All corners retain
        // the offset back to the wood for the skier's snow-shedding animation.
        let point = |t: f32, u: f32, height: f32, normal: Vec3| {
            let offset = depth * height;
            let p = at(t) + side * (self.width * u) + Vec3::Y * offset;
            PropVertex::new(
                p.into(),
                normal.normalize().into(),
                SNOW,
                [0.5 + 0.37 * u * phase.cos().signum(), t],
                (0.46 + 0.51 * t).min(1.),
                // The rounded tip extends beyond the wood. Flex shares
                // five bits with the hinge, so it must stop at the wood.
                0.07 + 0.9 * t.min(1.).powi(2),
                PropMat::Snow,
                -offset,
            )
        };
        let section = |t: f32, span: f32, high: f32| {
            let rim = |k: f32| {
                let finger = (phase + t * 17. + k * 1.2).sin();
                let reach = k * span * (1. + 0.17 * finger);
                let normal = side * k + Vec3::Y * 0.12 + self.dir * (0.85 * t - 0.41);
                let lift = if lod == 2 { 0.52 } else { -0.1 - 0.17 * finger };
                point(t, reach, lift, normal)
            };
            [
                rim(-1.),
                point(
                    t,
                    0.18 * (phase + t * 6.).cos(),
                    high,
                    Vec3::Y + self.dir * (0.79 * t - 0.16) + side * (0.19 * (phase + t * 9.).sin()),
                ),
                rim(1.),
            ]
        };
        let root = point(0., 0., 0.24, Vec3::Y - self.dir);
        let tip = point(1.04, 0., 0.01, self.dir + Vec3::Y * 0.10);
        let waist = section(0.45, if lod == 0 { 1.17 } else { 1.37 }, 1.);
        let mut previous = [root; 3];
        let mut join = |row: [PropVertex; 3], start: bool, end: bool| {
            let [a, b, c] = previous;
            let [d, e, f] = row;
            let mut face = |vertices: [PropVertex; 3], bottom: bool| {
                let i = m.vertices.len() as u32;
                for mut v in vertices {
                    if bottom {
                        v.color = self.needles;
                        v.normal = Vec3::NEG_Y.into();
                        v.meta[0] *= 0.68;
                    }
                    m.vertices.push(v);
                }
                m.indices.extend([i, i + 1, i + 2]);
            };
            if !start {
                if lod == 2 {
                    face([a, c, e], false);
                } else {
                    face([a, b, d], false);
                    face([b, c, f], false);
                }
                if lod == 0 {
                    face([a, d, c], true);
                }
            }
            if !end {
                if lod == 2 {
                    face([b, f, d], false);
                } else {
                    face([b, e, d], false);
                    face([b, f, e], false);
                }
                if lod == 0 {
                    face([c, d, f], true);
                }
            }
            previous = row;
        };
        if lod == 0 {
            join(section(0.21, 0.87, 0.81), true, false);
            join(waist, false, false);
            join(section(0.68, 0.91, 0.92 + 0.2 * phase.cos()), false, false);
            join(section(0.9, 0.55, 0.61), false, false);
        } else {
            join(waist, true, false);
        }
        join([tip; 3], false, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mantle_sinks_onto_the_same_limb_at_every_distance() {
        let mut limb = Limb {
            dir: Vec3::X,
            root: 0.36,
            reach: 0.13,
            width: 0.043,
            needles: super::super::PINE,
            layer: 0,
        };
        let mut pivot = None;
        let mut tip = None;
        for lod in 0..3 {
            let mut m = PropMesh::default();
            limb.draw(&mut m, lod);
            assert!(m.indices.len() / 3 <= [33, 8, 4][lod]);
            let mut end = Vec3::ZERO;
            for tri in m.indices.as_chunks::<3>().0 {
                let vertices = tri.map(|i| m.vertices[i as usize]);
                for v in vertices {
                    let hinge = (v.meta[1] as u32) >> 5;
                    assert_eq!(hinge, *pivot.get_or_insert(hinge));
                }
                if vertices[0].meta[2] != PropMat::Snow as u8 as f32 {
                    continue;
                }
                // Full shed projects each triangle onto the wood. A triangle
                // that retains area here would show up as a solid green leaf.
                let [a, b, c] = vertices.map(|v| {
                    let [x, y, _] = v.position;
                    let p = Vec3::new(x, y + v.meta[3], 0.);
                    if p.x > end.x {
                        end = p;
                    }
                    p
                });
                assert!((b - a).cross(c - a).length() < 1e-8);
            }
            assert!(end.x >= limb.reach);
            assert_eq!(end, *tip.get_or_insert(end));
        }
        limb.layer = 2;
        for lod in 0..3 {
            let mut m = PropMesh::default();
            limb.draw(&mut m, lod);
            assert!(m.indices.len() / 3 <= [17, 4, 2][lod]);
            assert!(
                m.vertices
                    .iter()
                    .all(|v| v.meta[2] != PropMat::Snow as u8 as f32)
            );
        }
    }
}
