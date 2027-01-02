//! Rock beds and the undersides of the snow. The top is woven in pipes.
use super::{Kit, SNOW, stone};
use firn_world::scenery::perch;

pub(in crate::models) fn build(k: &mut Kit, lod: usize) {
    perch::walls(lod, |inside, points, tone| {
        k.quad(inside, points, tone.map_or(SNOW, stone))
    });
}

#[test]
fn perch_rock_keeps_its_sloping_snow_cap_at_every_distance() {
    use crate::mesh::PropMat;
    use firn_world::scenery::Model;
    use glam::Vec3;
    let mut triangles = usize::MAX;
    for lod in 0..=crate::models::edges(Model::PerchRock).len() {
        let mesh = crate::models::scenery(Model::PerchRock, 0, lod);
        assert!(mesh.indices.len() / 3 < triangles);
        triangles = mesh.indices.len() / 3;
        let mut extent = [0_f32; 2];
        let rows = perch::drift();
        let high = rows[2][3];
        for row in rows {
            assert!(row.windows(2).all(|pair| pair[0].z < pair[1].z));
            assert_eq!(row[2].y, row[4].y);
            assert!(row[0].y < row[2].y && row[6].y < row[4].y);
        }
        for p in &mesh.vertices {
            let point = Vec3::from(p.position);
            assert!(point.is_finite());
            extent[0] = extent[0].min(point.x);
            extent[1] = extent[1].max(point.x);
            if p.color == SNOW {
                assert!(point.y > 0.);
                if point.x > 1.2 {
                    assert!(point.y < 0.35);
                }
            } else {
                assert_eq!(p.meta[2], PropMat::Stone as u8 as f32);
            }
        }
        assert_eq!(extent, [-1.5, 1.5]);
        assert!(high.x < -1. && (1. ..1.05).contains(&high.y));
    }
}
