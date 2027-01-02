//! Cut the visible slabs from the same closed planes as ski and body contact.
//! Small chips and the thickness of the wind pack are visible only up close.
use super::{Kit, PropMat, SNOW, stone};
use crate::models::tri_ext;
use firn_sim::terrain::RockPlane;
use firn_world::scenery::{Model, granite};
use glam::{DVec3, Vec3};

/// Intersection of three outward planes. Parallel planes have no corner.
fn corner(a: RockPlane, b: RockPlane, c: RockPlane) -> Option<DVec3> {
    let [x, y, z] = [a.normal, b.normal, c.normal];
    let d = x.dot(y.cross(z));
    (d.abs() > 1e-9).then(|| {
        (y.cross(z) * x.dot(a.point) + z.cross(x) * y.dot(b.point) + x.cross(y) * z.dot(c.point))
            / d
    })
}

/// Wind each face outwards around its centre. Construction runs once when
/// making the prop meshes, independent of how many stand on the mountain.
fn faces(block: &[RockPlane], mut draw: impl FnMut(usize, Vec3, &[Vec3])) {
    for (i, &plane) in block.iter().enumerate() {
        let mut points = Vec::new();
        for (j, &b) in block.iter().enumerate() {
            for &c in &block[j + 1..] {
                let Some(p) = corner(plane, b, c) else {
                    continue;
                };
                if block.iter().all(|f| (p - f.point).dot(f.normal) < 1e-8)
                    && !points
                        .iter()
                        .any(|q: &DVec3| p.distance_squared(*q) < 1e-14)
                {
                    points.push(p);
                }
            }
        }
        if points.len() < 3 {
            continue;
        }
        let centre = points.iter().copied().sum::<DVec3>() / points.len() as f64;
        let (x, y) = plane.normal.any_orthonormal_pair();
        let angle = |p: DVec3| (p - centre).dot(y).atan2((p - centre).dot(x));
        points.sort_by(|a, b| angle(*a).total_cmp(&angle(*b)));
        let poly: Vec<_> = points.into_iter().map(|p| p.as_vec3()).collect();
        draw(i, plane.normal.as_vec3(), &poly);
    }
}

/// Neighboring faces sample shared cuts from the same end. Deep scores
/// on the exposed shoulders die out before the foot goes into the snow.
fn chip(p: Vec3, core: Vec3) -> Vec3 {
    let wave = |dir: Vec3| (p.dot(dir)).sin();
    let a = wave(Vec3::new(64., 87., 21.));
    let b = wave(Vec3::new(-97., 52., 93.));
    let c = wave(Vec3::new(32., -129., 113.));
    let grain = 0.5 + 0.25 * a + 0.14 * b + 0.11 * c;
    p + (core - p).normalize_or_zero() * (0.0042 * grain) * (p.y * 5.).clamp(0., 1.)
}
fn rim_points(rim: &[Vec3], lod: usize, core: Vec3) -> Vec<Vec3> {
    let mut result = vec![];
    for (i, &a) in rim.iter().enumerate() {
        let b = rim[(i + 1) % rim.len()];
        let steps = if lod == 0 {
            (a.distance(b) * 6.5).ceil() as usize
        } else {
            1
        };
        for j in 0..steps {
            let pt = if a.to_array() < b.to_array() {
                a.lerp(b, j as f32 / steps as f32)
            } else {
                b.lerp(a, (steps - j) as f32 / steps as f32)
            };
            result.push(chip(pt, core));
        }
    }
    result
}

pub fn build(k: &mut Kit, model: Model, shape: usize, lod: usize) {
    let mut slab = 0;
    granite::blocks(model, shape, &mut |planes| {
        // Moving toward the middle of the footprint keeps every chipped
        // corner inside the horizontal extent of the contact shape.
        let sides = &planes[1..planes.len() - 3];
        let core = sides.iter().map(|p| p.point.as_vec3()).sum::<Vec3>() / sides.len() as f32;
        let shelf = slab >= 2 || (model == Model::Crag && shape == 1 && slab == 1);
        faces(planes, |index, n, rim| {
            let cap = index == planes.len() - 3;
            let joint = matches!((slab, index), (0, 3..=4) | (1, 1 | 8 | 11));
            let tone = if joint {
                0.07
            } else {
                [0.48, 0.33, 0.53, 0.42][slab] + 0.12 * (index as f32 * 3.87).sin()
            };
            let centre = rim.iter().copied().sum::<Vec3>() / rim.len() as f32;
            let snow = cap && n.y > 0.65;
            let lid = planes[planes.len() - 3];
            let mut face = |p: [Vec3; 3], shade: f32, cover: bool| {
                let cross = (p[1] - p[0]).cross(p[2] - p[0]);
                let Some(normal) = cross.try_normalize() else {
                    return;
                };
                let ao = p.map(|v| {
                    if cover {
                        shade
                    } else {
                        shade * (0.29 + 0.71 * (v.y * 3.6).clamp(0., 1.))
                    }
                });
                let (tint, mat) = if cover {
                    (SNOW, PropMat::Snow)
                } else {
                    (stone(tone), PropMat::Stone)
                };
                tri_ext(
                    &mut k.mesh,
                    p,
                    [normal; 3],
                    // Distance below the slanting lip, in model units.
                    // The last few centimetres hold wind-packed snow.
                    if cover {
                        [[0.; 2]; 3]
                    } else {
                        p.map(|v| [(lid.point.as_vec3() - v).dot(lid.normal.as_vec3()), 0.])
                    },
                    tint,
                    ao,
                    [0.; 3],
                    mat,
                    // A negative spare channel identifies exposed granite.
                    if cover { 0. } else { -1. },
                );
            };
            let ring = rim_points(rim, lod, core);
            for (j, &a) in ring.iter().enumerate() {
                let b = ring[(j + 1) % ring.len()];
                if snow {
                    // Taper into the same perimeter as the rock. A ragged
                    // strip of exposed stone remains on the windward lip.
                    let patch = |p: Vec3| {
                        let lee = if shelf {
                            0.85 + 0.52 * p.x
                        } else {
                            0.68 + 0.31 * p.x
                        };
                        let rough = (p.x * 23. + p.z * 12.).sin() * 0.26
                            + (p.z * 13. - p.x * 22.).cos() * 0.17;
                        let load = (lee + rough).clamp(0., 1.);
                        let edge = p.lerp(centre, 0.012 + 0.58 * (1. - load).powi(2));
                        let soft = edge.lerp(centre, 0.34) + Vec3::Y * (0.0038 * load);
                        (edge, soft)
                    };
                    let ((u, x), (v, y)) = (patch(a), patch(b));
                    face([a, b, v], 0.96, false);
                    face([a, v, u], 0.91, false);
                    let peak = centre + Vec3::Y * 0.004;
                    if lod == 0 {
                        face([u, v, y], 0.91, true);
                        face([u, y, x], 0.97, true);
                        face([x, y, peak], 1., true);
                    } else {
                        face([u, v, peak], 1., true);
                    }
                } else if lod > 0 {
                    if j > 0 && j + 1 < ring.len() {
                        face([ring[0], a, b], 1., false);
                    }
                } else {
                    let cut = |v: Vec3| {
                        let d = centre - v;
                        let grain = (v.x * 71. + v.y * 37. + v.z * 49.).sin();
                        let delta = (0.017 + 0.012 * grain).min(d.length() * 0.36);
                        let p = v + d.normalize_or_zero() * delta;
                        // Score the plate inwards, never out over a run.
                        p + (core - p).normalize_or_zero() * (0.0017 * (1. + grain))
                    };
                    let (u, v) = (cut(a), cut(b));
                    face([a, b, v], 0.81, false);
                    face([a, v, u], 0.91, false);
                    face([u, v, centre], 1., false);
                }
            }
        });
        slab += 1;
    });
}
