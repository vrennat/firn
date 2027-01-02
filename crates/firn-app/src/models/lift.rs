//! Lift silhouettes beyond the distance where the ladder and door seams show.
use super::kit::{Colour, Kit, v};
use crate::mesh::PropMat;
use glam::Vec3;

pub(super) const STEEL: Colour = [0.036, 0.070, 0.102, 2.15];
pub(super) const GRAPHITE: Colour = [0.018, 0.038, 0.054, 2.12];
pub(super) const ZINC: Colour = [0.597, 0.638, 0.665, 0.22];
pub(super) const OCHRE: Colour = [0.730, 0.407, 0.056, 0.04];
pub(super) const TYRE: Colour = [0.014, 0.024, 0.034, 2.12];
pub(super) const ENAMEL: Colour = [0.791, 0.042, 0.018, 2.3];
pub(super) const TRIM: Colour = [0.665, 0.723, 0.761, 2.25];
pub(super) const PANE: Colour = [0.082, 0.216, 0.323, 2.68];

pub(super) fn tower(k: &mut Kit, far: bool) {
    let wide = |y: f32| 0.65 - 0.23 * y.max(0.) / 16.3;
    let ends: &[f32] = if far {
        &[-18., 0., 16.3]
    } else {
        &[-18., -9., 0., 5.4, 10.8, 16.3]
    };
    let n = if far { 6 } else { 8 };
    for pair in ends.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        k.smooth_bar(
            Vec3::Y * a,
            Vec3::Y * b,
            wide(a),
            wide(b),
            n,
            ZINC,
            PropMat::Plain,
            [0.; 2],
        );
    }
    if !far {
        for (y, h, extra, colour) in [
            (5.4, 0.09, 0.08, STEEL),
            (10.8, 0.09, 0.08, STEEL),
            (8.4, 0.4, 0.025, OCHRE),
        ] {
            k.smooth_bar(
                Vec3::Y * (y - h),
                Vec3::Y * (y + h),
                wide(y - h) + extra,
                wide(y + h) + extra,
                8,
                colour,
                PropMat::Plain,
                [0.; 2],
            );
        }
        k.block(v(0., 16.1, 0.), v(1., 0.62, 1.), 0., STEEL);
    }
    for side in [-1_f32, 1.] {
        let at = |x: f32, y, z| v(side * x, y, z);
        k.smooth_bar(
            at(0., 16., 0.),
            at(2.94, 17.78, 0.),
            0.38,
            0.23,
            if far { 4 } else { 6 },
            STEEL,
            PropMat::Plain,
            [0.; 2],
        );
        if !far {
            k.smooth_bar(
                at(2.78, 17.78, 0.),
                at(2.94 + 0.20, 17.78, 0.),
                0.24,
                0.24,
                8,
                STEEL,
                PropMat::Plain,
                [0.; 2],
            );
        }
        // The two ends pitch independently around the support. Keep all
        // roller vertices on their own side of the hinge.
        let first = k.mesh.vertices.len();
        for sign in [-1., 1.] {
            if far {
                k.smooth_bar(
                    at(3.18, 17.81, sign * 0.02),
                    at(3.18, 17.81, sign * 0.86),
                    0.22,
                    0.22,
                    3,
                    TYRE,
                    PropMat::Plain,
                    [0.; 2],
                );
            } else {
                k.block(at(3.10, 17.78, sign * 0.44), v(0.22, 0.19, 0.84), 0., STEEL);
                let hub = |x| at(x, 17.81, sign * 0.45);
                k.bar(hub(3.18), hub(3.44), 0.18, 0.18, 6, TYRE);
            }
        }
        for vertex in &mut k.mesh.vertices[first..] {
            vertex.meta[1] = 1.;
        }
    }
}

pub(super) fn cabin(k: &mut Kit, far: bool) {
    if !far {
        k.block(v(-0.10, -0.04, 0.), v(0.52, 0.32, 1.02), 0., GRAPHITE);
    }
    let grip = if far { Vec3::ZERO } else { v(-0.26, 0., 0.) };
    k.smooth_bar(
        grip,
        v(-0.22, -2.06, 0.),
        0.10,
        0.12,
        4,
        STEEL,
        PropMat::Plain,
        [0.; 2],
    );
    let inside = v(0., -3.2, 0.);
    let ring = |x: f32, y: f32, z: f32, clip: f32| {
        if far {
            let mut r = [Vec3::ZERO; 8];
            for (i, (sx, sz)) in [(-1., 1.), (1., 1.), (1., -1.), (-1., -1.)]
                .into_iter()
                .enumerate()
            {
                r[2 * i] = v(x * sx, y, z * sz);
            }
            return r;
        }
        let (a, b) = (x - clip, z - clip);
        [
            v(-a, y, z),
            v(a, y, z),
            v(x, y, b),
            v(x, y, -b),
            v(a, y, -z),
            v(-a, y, -z),
            v(-x, y, -b),
            v(-x, y, b),
        ]
    };
    let floor = ring(0.78, -4.45, 0.91, 0.30);
    let mut low = floor;
    for (high, colour) in [
        (ring(1.1, -3.72, 1.25, 0.15), ENAMEL),
        (ring(1.1, -3.6, 1.25, 0.15), TRIM),
        (ring(1.01, -2.4, 1.15, 0.15), PANE),
        (ring(0.8, -2., 0.94, 0.30), TRIM),
    ] {
        if far && colour == PANE {
            continue;
        }
        let band = if far && high[0].y == -2. {
            PANE
        } else {
            colour
        };
        let step = if far { 2 } else { 1 };
        for i in (0..8).step_by(step) {
            let j = (i + step) % 8;
            let face = [low[i], low[j], high[j], high[i]];
            if band == PANE {
                for tri in [[0, 1, 2], [0, 2, 3]] {
                    k.face_mat(
                        inside,
                        tri.map(|q| face[q]),
                        [[0.; 2]; 3],
                        PANE,
                        tri.map(|q| if q < 2 { 0.48 } else { 1. }),
                        [0.; 3],
                        PropMat::CabinGlass,
                        0.,
                    );
                }
            } else {
                k.quad(inside, face, band);
            }
        }
        low = high;
    }
    for (rim, colour) in [(floor, TYRE), (low, TRIM)] {
        let step = if far { 2 } else { 1 };
        for i in (step..8 - step).step_by(step) {
            k.face(inside, [rim[0], rim[i], rim[i + step]], colour);
        }
    }
}

#[test]
fn gondola_shapes_hold_the_cable_and_keep_their_budget() {
    use firn_world::scenery::Model;
    for (model, budget) in [
        (Model::GondolaTower, [1376, 340, 72]),
        (Model::Cabin, [316, 96, 36]),
    ] {
        for (lod, limit) in budget.into_iter().enumerate() {
            let m = super::scenery(model, 0, lod);
            eprintln!("{model:?} {lod} {} triangles", m.indices.len() / 3);
            assert!(m.indices.len() <= limit * 3);
            let mut spans = Vec::new();
            for face in m.indices.as_chunks::<3>().0 {
                let mut low = f32::INFINITY;
                let mut high = f32::NEG_INFINITY;
                for &i in face {
                    let vert = &m.vertices[i as usize];
                    let [x, y, z] = vert.position;
                    low = low.min(y);
                    high = high.max(y);
                    assert!(Vec3::from(vert.normal).is_normalized());
                    if model == Model::Cabin {
                        assert!(
                            x.abs() + 0.05 * z.abs() <= 1.16251
                                && z.abs() + 0.05 * x.abs() <= 1.30501
                        );
                    }
                }
                spans.push((low, high));
            }
            if model == Model::Cabin {
                spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                assert_eq!(spans[0].0, -4.45);
                let mut top = -4.45f32;
                for (low, high) in spans {
                    assert!(low <= top + 0.001);
                    top = top.max(high);
                }
                assert!(top >= 0.);
                assert!(
                    m.vertices
                        .iter()
                        .any(|v| v.meta[2] == PropMat::CabinGlass as u32 as f32)
                );
            } else {
                for sign in [-1., 1.] {
                    assert!(m.vertices.iter().any(|v| v.meta[1] == 1.
                        && sign * v.position[2] > 0.
                        && v.position[1] >= 17.90));
                }
            }
        }
    }
}
