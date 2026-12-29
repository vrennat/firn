//! The solid boulders on a run, in units of their collision radius.
use super::kit::{Kit, halved, subdivided_sphere};
use crate::mesh::{PropMat, PropMesh, PropVertex};
use glam::Vec3;

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Match Obstacle::axis. Only the tall variant has a vertical segment.
fn rise(kind: usize) -> f32 {
    if kind == 1 { 0.35 } else { 0. }
}

/// Centre height and radius for view and shadow culling, in metres.
/// The underside can be exposed on a steep slope. Enclose both ends
/// of the capsule, allowing a centimetre for rounding at a view plane.
pub(crate) fn bounds(kind: usize, radius: f32) -> (f32, f32) {
    let mid = 0.5 * rise(kind) * radius;
    (mid, radius + mid + 0.01)
}

pub(super) fn rock(kind: usize, lod: usize) -> PropMesh {
    let rise = rise(kind);
    let mut kit = Kit::new(110 + kind as u64 * 13);
    // Choose the fracture planes and bedding before tessellation, so that
    // each coarser mesh samples the very same ledges as the close one.
    let planes = std::array::from_fn::<_, 15, _>(|i| {
        let angle = i as f32 * 2.4 + kit.range(-0.37, 0.37);
        let up = kit.range(-0.42, 1.45);
        let normal = Vec3::new(angle.cos(), up, angle.sin()).normalize();
        (normal, kit.range(0.86, 0.95))
    });
    let tilt = Vec3::new(kit.range(-0.5, 0.5), 1., kit.range(-0.4, 0.4));
    let split = Vec3::new(1., kit.range(-0.58, 0.58), kit.range(-0.78, 0.78));
    let layer = |d: Vec3| d.dot(tilt) + 0.041 * (9. * d.x + 4. * d.z).sin();
    let (mut points, mut faces) = subdivided_sphere([3, 2, 1, 0][lod]);
    let mesh = &mut kit.mesh;
    for &d in &points {
        let bed = layer(d);
        let cut = d.dot(split) + 0.032 * (12. * d.y + 4. * d.x).sin();
        let grain = (bed * 27. + (cut * 4.).cos()).sin();
        let crack = 1. - ramp(0., 0.095, (cut.abs() - 0.46).abs().min((bed - 0.26).abs()));
        let facet = planes
            .iter()
            .fold(0.977_f32, |r, &(n, h)| r.min(h / d.dot(n).max(0.1)));
        let r = (facet + 0.012 * grain - 0.075 * crack).clamp(0.84, 0.976);
        let base = Vec3::Y * rise * ramp(-0.43, 0.43, d.y);
        let tint = 0.113 + 0.026 * grain - 0.067 * crack;
        let shade = (0.89 + 0.16 * d.y - 0.31 * crack).min(1.);
        // A continuous projection over the exposed top and sides.
        let uv = 2.55 / (1. + d.y * 0.74);
        mesh.vertices.push(PropVertex::new(
            (base + d * r).to_array(),
            [0.; 3],
            [tint, tint * 1.04, tint * 1.09, 0.035],
            [2. + d.x * uv, 2. + d.z * uv],
            shade,
            0.,
            PropMat::Stone,
            0.,
        ));
    }
    // Area-weighted normals keep the broad planes without lighting each
    // little triangle separately.
    for &tri in &faces {
        let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.vertices[i].position));
        let normal = (b - a).cross(c - a);
        for i in tri {
            let v = &mut mesh.vertices[i];
            v.normal = (Vec3::from_array(v.normal) + normal).to_array();
            mesh.indices.push(i as u32);
        }
    }
    for v in &mut mesh.vertices {
        v.normal = Vec3::from_array(v.normal).normalize().to_array();
    }

    // Roll the snow rim into the rock. A separate surface at every distance
    // keeps the uphill face dark even when only a few triangles describe it.
    if lod == 0 {
        faces = halved(&mut points, faces, |a, b| (a + b).normalize());
    }
    let mut cover = Vec::with_capacity(points.len());
    for d in &mut points {
        let level = d.y + 0.61 * (layer(*d) - d.y) + 0.020 * (10. * d.z - 6. * d.x).cos();
        let cap = ramp(0.77, 0.965, level);
        *d = Vec3::Y * rise + *d * (0.8 + 0.2 * cap);
        cover.push(cap);
    }
    faces.retain(|tri| tri.iter().any(|&i| cover[i] > 0.));
    kit.snow(&points, &faces, |i| cover[i] < 0.8);
    kit.mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_plane_cannot_cut_off_the_downhill_side() {
        for kind in 0..3 {
            for lod in 0..4 {
                let mesh = rock(kind, lod);
                for radius in [0.75, 2.5] {
                    let (mid, bound) = bounds(kind, radius);
                    for v in &mesh.vertices {
                        let p = Vec3::from_array(v.position) * radius;
                        assert!(p.distance(Vec3::Y * mid) <= bound);
                    }
                }
            }
        }
    }

    #[test]
    fn stone_and_snow_follow_the_solid_obstacle_at_every_distance() {
        let directions = subdivided_sphere(2).0;
        for (kind, rise) in [0., 0.35, 0.].into_iter().enumerate() {
            for (lod, gap) in [0.15, 0.16, 0.21, 0.32].into_iter().enumerate() {
                let mesh = rock(kind, lod);
                let point = |v: &PropVertex| Vec3::from_array(v.position);
                let axis = |p: Vec3| Vec3::Y * p.y.clamp(0., rise);
                for v in &mesh.vertices {
                    let p = point(v);
                    assert!(p.distance_squared(axis(p)) <= 1.00001);
                    assert!(Vec3::from_array(v.normal).is_normalized());
                }
                for &face in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = face.map(|i| point(&mesh.vertices[i as usize]));
                    let p = (a + b + c) / 3.;
                    assert!((b - a).cross(c - a).dot(p - axis(p)) > 0.);
                }
                // Also catch a mesh shrunk well inside a still-solid collider.
                for &d in &directions {
                    let extent = 1. + rise * d.y.max(0.);
                    assert!(
                        mesh.vertices
                            .iter()
                            .any(|v| point(v).dot(d) >= extent - gap),
                        "kind {kind}, lod {lod}, direction {d:?}"
                    );
                }
            }
        }
    }
}
