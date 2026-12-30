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
        let load = 1. + 0.29 * phase.sin();
        // Heavy lower limbs sag. New growth near the leader reaches upwards.
        let dip = 0.13 + 0.14 * (phase * 2.4).sin() - 0.48 * self.root.powi(3)
            + if self.layer == 2 {
                -0.14
            } else {
                0.10 + 0.24 * (load - 1.)
            };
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
            self.drift(m, lod, at, phase, load, dip);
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

    fn drift(
        &self,
        m: &mut PropMesh,
        lod: usize,
        at: impl Fn(f32) -> Vec3,
        phase: f32,
        load: f32,
        dip: f32,
    ) {
        let side = self.dir.cross(Vec3::Y);
        let depth = (self.reach * 0.108 + 0.003) * load;
        let end = 1.04 + 0.04 * (phase * 1.7).cos();
        let sweep = 0.32 * phase.cos();
        // Coordinates on the mantle stay with the limb through all three
        // meshes. The tip follows one fork and the weight shifts to that side.
        let point = |t: f32, u: f32, height: f32, normal: Vec3| {
            let offset = depth * height;
            let across = u + sweep * t * t;
            let p = at(t * end) + side * (self.width * across) + Vec3::Y * offset;
            PropVertex::new(
                p.into(),
                normal.normalize().into(),
                SNOW,
                [0.5 + 0.38 * u * sweep.signum(), t],
                0.46 + 0.51 * t,
                0.07 + 0.9 * t * t,
                PropMat::Snow,
                -offset,
            )
        };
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
        let root = point(0., 0., 0.28, Vec3::Y - self.dir * 0.48);
        let tip = point(1., 0., -0.12, self.dir + Vec3::Y * 0.18);
        let waist = 0.51 + 0.045 * (phase * 0.7).sin();
        let along = |t: f32| self.dir * (dip + 0.52 * t * end);
        // Spend the middle mesh's four triangles on the silhouette of
        // both loads. The normal map carries the roundness across them.
        let pad = |t: f32, span: f32, lift: f32| {
            [-1., 1.].map(|k| {
                let normal = Vec3::Y + along(t) + side * (k * 1.45);
                point(t, span * k, lift - k * sweep * 0.36, normal)
            })
        };
        if lod == 2 {
            let [a, b] = pad(waist, 1.30, 0.50);
            face([root, b, a], false);
            face([a, b, tip], false);
            return;
        }
        if lod == 1 {
            let [a, b] = pad(waist - 0.21, 1.03, 0.61);
            let [c, d] = pad(waist + 0.16, 0.98, 0.52);
            face([root, b, a], false);
            face([a, b, c], false);
            face([b, d, c], false);
            face([c, d, tip], false);
            return;
        }

        // Roll each shoulder down into a lip instead of folding the snow
        // along a single ridge. Both edges share their vertices with the
        // dark underside, including the drop back to the wood when shed.
        let section = |t: f32, span: f32, high: f32| {
            let half = |k: f32| {
                let bulge = (phase + 10. * t + 1.4 * k).sin();
                let wide = k * span * (1. + 0.14 * bulge);
                let weight = 0.16 * bulge + k * sweep * t;
                let up = Vec3::Y + along(t);
                let lip = point(t, wide, -0.06 - weight, up * 0.24 + side * k);
                let shoulder = point(t, wide * 0.42, high - weight * 0.42, up + side * (k * 0.38));
                [lip, shoulder]
            };
            let [a, b] = half(-1.);
            let [d, c] = half(1.);
            [a, b, c, d]
        };
        let rows = [
            section(0.25, 0.95, 0.82),
            section(waist, 1.12, 1.),
            section(0.81, 0.68, 0.69 + 0.16 * phase.cos()),
        ];
        for i in 0..3 {
            face([root, rows[0][i + 1], rows[0][i]], false);
            face([rows[2][i], rows[2][i + 1], tip], false);
        }
        face([root, rows[0][0], rows[0][3]], true);
        face([rows[2][3], rows[2][0], tip], true);
        for &[a, b] in rows.array_windows() {
            for i in 0..3 {
                face([a[i], a[i + 1], b[i]], false);
                face([a[i + 1], b[i + 1], b[i]], false);
            }
            face([a[0], b[0], a[3]], true);
            face([a[3], b[0], b[3]], true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crowns_keep_their_snow_cover_within_each_mesh_budget() {
        for shape in 0..3 {
            let mut close = 0.;
            for (lod, budget) in [3900, 1100, 580, 2].into_iter().enumerate() {
                let m = crate::models::prop(shape, lod);
                assert!(m.indices.len() / 3 <= budget, "shape {shape}, lod {lod}");
                if lod == 3 {
                    continue; // The two triangles carry a picture of mesh 1.
                }
                let mut cover = 0.;
                for tri in m.indices.as_chunks::<3>().0 {
                    let corners = tri.map(|i| m.vertices[i as usize]);
                    let v = corners[0];
                    if v.meta[2] != PropMat::Snow as u8 as f32 || v.meta[1] <= 1. {
                        continue;
                    }
                    // The shader and distant pictures both use winding to
                    // distinguish the top from the shadowed underside.
                    let [a, b, c] = corners.map(|p| Vec3::from(p.position));
                    let area = (b - a).cross(c - a).y;
                    assert_eq!(area > 0., v.color == SNOW);
                    cover += area.max(0.);
                }
                if lod == 0 {
                    close = cover;
                }
                assert!(
                    (0.82..1.12).contains(&(cover / close)),
                    "shape {shape}, lod {lod}"
                );
            }
        }
    }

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
