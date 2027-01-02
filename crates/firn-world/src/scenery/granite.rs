//! Solid granite. The same planes bound the faces seen from the lift and
//! the rock a ski can hit. No open bottom, overhang or crack between slabs.
use super::Model;
use firn_sim::terrain::RockPlane;
use glam::DVec3;

/// Each shape is cut from one bed. Measurements below are for a six metre
/// outcrop, +Z towards the run. Keep the front shelf joined to both slabs.
struct Bed {
    width: f64,
    depth: f64,
}

pub const fn shapes(model: Model) -> usize {
    match model {
        Model::Crag => 5,
        Model::Fin => 2,
        _ => 0,
    }
}

/// Local coordinates, as for Thing::point. Transform the normals as
/// directions. Only the points take the size and translation of the rock.
pub fn blocks(model: Model, shape: usize, visit: &mut dyn FnMut(&[RockPlane])) {
    match model {
        Model::Crag => match shape % shapes(model) {
            0 => split(visit),
            1 => buried(visit),
            2 => ledge(visit),
            3 => slab(visit),
            _ => talus(visit),
        },
        Model::Fin => blade(shape % shapes(model), visit),
        _ => {}
    }
}
fn split(visit: &mut dyn FnMut(&[RockPlane])) {
    let bed = Bed {
        width: 1.,
        depth: 1.,
    };
    // Fault dipping into the mountain. The nose of the second
    // slab masks the overlapping roots at the foot of the split.
    bed.block(
        &[
            [-4.06, 0.11],
            [-3.25, 1.04],
            [-1.8, 1.22],
            [0.87, 0.84],
            [1.12, -1.51],
            [-1.78, -2.11],
            [-3.65, -1.45],
        ],
        [
            ([-1.25, 5.65, 0.], [-0.29, 1., 0.18]),
            ([-1.92, 5.4, 0.], [-1., 0.48, -0.18]),
            ([0.73, 5.64, 0.], [1., 0.41, 0.41]),
        ],
        visit,
    );
    bed.block(
        &[
            [-0.72, 1.36],
            [-0.21, 2.01],
            [1.26, 1.93],
            [3.26, 1.35],
            [3.91, 0.46],
            [3.66, -1.21],
            [2.61, -1.67],
            [-0.33, -1.74],
        ],
        [
            ([1.77, 4.16, 0.], [0.082, 1., 0.135]),
            ([3.39, 4.08, 0.], [1., 0.3, 0.31]),
            ([0.79, 3.97, 0.], [-1., 0.50, 0.12]),
        ],
        visit,
    );
    bed.block(
        &[
            [-4.48, 1.13],
            [-3.23, 2.19],
            [-2.14, 2.33],
            [0.09, 1.88],
            [0.37, 0.13],
            [-3.13, -0.64],
            [-4.17, -0.12],
        ],
        [
            ([-2.05, 1.58, 1.], [-0.156, 1., 0.076]),
            ([-3.55, 1.04, 0.], [-1., 2.74, 0.15]),
            ([-0.25, 1.66, 0.], [1., 0.95, 0.12]),
        ],
        visit,
    );
}
fn buried(visit: &mut dyn FnMut(&[RockPlane])) {
    let bed = Bed {
        width: -0.94,
        depth: 1.12,
    };
    // A glacially scoured back, with a lower slab running out to
    // the viewer's left and the fracture almost under the snow.
    bed.block(
        &[
            [-4.88, 0.15],
            [-3.61, 1.46],
            [-1.07, 1.77],
            [1.32, 1.21],
            [2.42, 0.76],
            [2.19, -1.3],
            [-1.66, -1.99],
            [-4.62, -0.83],
        ],
        [
            ([-1.8, 2.93, 0.], [0.39, 1., 0.23]),
            ([-3.45, 3.17, 0.], [-1., 0.71, 0.27]),
            ([-1.4, 3.25, 0.], [0.14, 1., -0.81]),
        ],
        visit,
    );
    bed.block(
        &[
            [0.33, 1.48],
            [1.61, 1.69],
            [3.65, 1.16],
            [4.65, 0.12],
            [4.46, -1.26],
            [1.02, -1.44],
            [0.3, -0.33],
        ],
        [
            ([2.43, 1.27, 0.], [0.21, 1., 0.09]),
            ([3.93, 1.10, 0.], [1., 1.97, 0.14]),
            ([1.47, 1.44, 0.], [-1., 1.73, 0.14]),
        ],
        visit,
    );
}
fn ledge(visit: &mut dyn FnMut(&[RockPlane])) {
    let bed = Bed {
        width: 1.,
        depth: 1.,
    };
    let j = 0.06;
    let [crest, step, shelf] = [5.83, 4.05, 1.55];
    // From the left shoulder round to the back. Overlap below the
    // fracture. The step in the face stays broad enough for the shelf.
    bed.block(
        &[
            [-3.95, 0.68],
            [-2.75, 1.23],
            [j - 0.09, 1.12],
            [j + 0.54, 0.63],
            [j + 0.58, -1.62],
            [-1.48, -2.06],
            [-3.47, -1.71],
            [-3.91, -0.52],
        ],
        [
            ([-1.32, crest, 0.], [-0.14, 1., 0.15]),
            ([-2.61, crest, 0.], [-1., 1.50 / (crest - 0.95), -0.08]),
            ([j - 0.12, crest - 0.28, 0.], [1., 0.61, 0.21]),
        ],
        visit,
    );
    bed.block(
        &[
            [j - 0.28, 1.30],
            [j + 0.42, 1.81],
            [2.58, 1.54],
            [3.77, 0.89],
            [3.86, -0.96],
            [2.68, -1.77],
            [j + 0.13, -1.88],
            [j - 0.39, -1.18],
        ],
        [
            ([1.56, step, 0.], [0.14, 1., -0.04]),
            ([3.18, step - 0.27, 0.], [1., 0.83 / (step - 1.07), 0.14]),
            (
                [j + 0.61, step - 0.27, 0.],
                [-1., 1.04 / (step - 1.10), 0.09],
            ),
        ],
        visit,
    );
    bed.block(
        &[
            [-4.21, 1.28],
            [-3.52, 1.79],
            [-1.57, 1.88],
            [j + 0.68, 1.80],
            [j + 0.72, 0.44],
            [-3.48, -0.42],
            [-4.15, 0.23],
        ],
        [
            ([-2., shelf, 0.], [0.16, 1., -0.08]),
            ([-3.95, shelf - 0.10, 0.], [-1., 1.3, 0.09]),
            ([j + 0.50, shelf - 0.05, 0.], [1., 1., 0.08]),
        ],
        visit,
    );
}

fn slab(visit: &mut dyn FnMut(&[RockPlane])) {
    let bed = Bed {
        width: 1.,
        depth: 1.,
    };
    // One diagonal arris from the far left heel to the high, broken tip.
    bed.block(
        &[
            [-4.65, 0.62],
            [-1.93, 2.00],
            [2.49, 1.38],
            [3.42, 0.88],
            [4.03, -0.74],
            [1.6, -1.73],
            [-3.31, -1.36],
            [-4.57, -0.58],
        ],
        [
            ([1.63, 5.6, 0.], [-0.64, 1., 0.25]),
            ([2.28, 5.67, 0.], [1., 0.48, -0.19]),
            ([0., 4.17, 1.46], [-0.23, 0.46, 1.]),
        ],
        visit,
    );
}
fn talus(visit: &mut dyn FnMut(&[RockPlane])) {
    let bed = Bed {
        width: -1.,
        depth: 1.,
    };
    bed.block(
        &[
            [-3.7, 0.49],
            [-2.21, 1.11],
            [1.43, 0.79],
            [3.18, -0.14],
            [2.49, -1.4],
            [-0.67, -1.86],
            [-3.51, -1.13],
        ],
        [
            ([-1.73, 5., 0.], [0.38, 1., 0.22]),
            ([-1.8, 5.42, 0.], [-1., 0.52, -0.08]),
            ([1.88, 3.15, 0.], [1., 0.72, 0.27]),
        ],
        visit,
    );
    // Smaller pieces are seated against the face. Their feet overlap
    // the heel of the slab so no boot can slip between them.
    for (x, z, r, y) in [
        (-3.12, 0.98, 1.15, 1.6),
        (-0.48, 1.05, 1.53, 1.49),
        (2.11, 0.83, 1.64, 2.04),
    ] {
        bed.block(
            &[
                [x - r, z],
                [x - r * 0.44, z + 0.71 * r],
                [x + 0.45 * r, z + 0.68 * r],
                [x + r, z],
                [x + r * 0.53, z - 1.34 * r],
                [x - r * 0.61, z - 1.32 * r],
            ],
            [
                ([x, y, z], [0.27, 1., 0.19]),
                ([x - r * 0.36, y, z], [-1., 1.47, 0.12]),
                ([x + r * 0.52, y, z], [1., 1.33, 0.18]),
            ],
            visit,
        );
    }
}
fn blade(shape: usize, visit: &mut dyn FnMut(&[RockPlane])) {
    let bed = Bed {
        width: if shape == 0 { 1. } else { -0.94 },
        depth: 0.67,
    };
    let shoulder = if shape == 0 { 3.04 } else { 5.29 };
    bed.block(
        &[
            [-3.76, 0.21],
            [-1.51, 1.25],
            [0.59, 0.87],
            [0.85, -0.83],
            [-2.41, -1.25],
            [-3.46, -0.88],
        ],
        [
            ([-1.34, 6.22, 0.], [-0.8, 1., 0.41]),
            ([-1.45, 5.83, 0.], [-1., 0.48, -0.18]),
            ([-0.96, 5.89, 0.], [1., 0.46, 0.29]),
        ],
        visit,
    );
    bed.block(
        &[
            [-0.42, 1.0],
            [1.13, 1.31],
            [4.15, 0.43],
            [3.28, -0.75],
            [0.31, -1.41],
            [-0.59, -0.92],
        ],
        [
            ([1.23, shoulder, 0.], [0.43, 1., -0.18]),
            ([0.91, shoulder, 0.], [-1., 1.40, 0.]),
            ([1.61, shoulder, 0.], [1., 2.83 / (shoulder - 0.83), 0.23]),
        ],
        visit,
    );
}

impl Bed {
    /// The sides run vertically all the way down through the drift.
    /// Only cut from above, so the base can never catch a skier.
    fn block(
        &self,
        ring: &[[f64; 2]],
        cuts: [([f64; 3], [f64; 3]); 3],
        visit: &mut dyn FnMut(&[RockPlane]),
    ) {
        let scale = DVec3::new(self.width, 1., self.depth);
        let plane = |p: DVec3, n: DVec3| RockPlane {
            point: p * scale / 6.,
            normal: (n / scale).normalize(),
        };
        let mut planes = [plane(DVec3::NEG_Y * 1.8, DVec3::NEG_Y); 12];
        for (i, &[x, z]) in ring.iter().enumerate() {
            let [a, b] = ring[(i + 1) % ring.len()];
            planes[i + 1] = plane(DVec3::new(x, 0., z), DVec3::new(z - b, 0., a - x));
        }
        for (i, (p, n)) in cuts.into_iter().enumerate() {
            planes[ring.len() + 1 + i] = plane(p.into(), n.into());
        }
        visit(&planes[..ring.len() + 4]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn granite_has_one_closed_foot_and_an_accessible_shelf() {
        for model in [Model::Crag, Model::Fin] {
            for shape in 0..shapes(model) {
                let mut solid = Vec::new();
                blocks(model, shape, &mut |planes| {
                    assert!(planes.len() <= 12);
                    for plane in planes {
                        assert!((plane.normal.length_squared() - 1.).abs() < 1e-10);
                    }
                    solid.push(planes.to_vec());
                });
                assert!((1..=4).contains(&solid.len()));
                // Slice through the base from the run towards the back.
                // Along each line, the union must be a single interval.
                let slice = |x: f64, y: f64| {
                    let mut spans = Vec::new();
                    for block in &solid {
                        let (mut a, mut b) = (f64::NEG_INFINITY, f64::INFINITY);
                        for plane in block {
                            let h = (plane.point - DVec3::new(x, y, 0.)).dot(plane.normal);
                            let z = plane.normal.z;
                            if z > 0. {
                                b = b.min(h / z);
                            } else if z < 0. {
                                a = a.max(h / z);
                            } else if h < 0. {
                                a = 1.;
                                b = -1.;
                            }
                        }
                        if a <= b {
                            spans.push([a, b]);
                        }
                    }
                    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    let mut span = *spans.first()?;
                    for [a, b] in &spans[1..] {
                        assert!(*a <= span[1], "{model:?} {shape} gap at {x} {y}");
                        span[1] = span[1].max(*b);
                    }
                    Some(span)
                };
                let mut shelf = 0;
                for i in -100..=100 {
                    let x = f64::from(i) * 0.01;
                    let foot = slice(x, 0.);
                    assert_eq!(foot, slice(x, 0.10));
                    if let (Some(base), Some(top)) = (foot, slice(x, 0.40)) {
                        shelf += usize::from(base[1] - top[1] > 0.042);
                    }
                }
                if model == Model::Crag && shape <= 2 {
                    assert!(shelf > 10, "{model:?} {shape} missing ledge");
                }
            }
        }
    }
}
