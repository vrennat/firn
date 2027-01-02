//! The lift lodge. The uphill gable faces the cabins, the other
//! entrance opens onto the shared skiable terrace.
use super::kit::*;

pub(super) fn build(k: &mut Kit) {
    let size = v(14.5, 2.55, 7.6);
    k.walls(5.55, size, TIMBER_WALL);
    k.block(v(0., -0.96, 0.), v(15.08, 2.94, 8.18), 0., STONE_WALL);
    k.block(v(0., 1.62, 0.), v(15., 2.38, 8.1), 0., PLASTER);
    k.block(v(0., 2.84, 0.), v(15.46, 0.22, 8.5), 0., TIMBER_WALL);
    for side in [-1., 1.] {
        k.block(
            v(0., 4.2, side * 3.82),
            v(14.47, 2.54, 0.08),
            0.,
            LARCH_WARM,
        );
        for x in [-5.4, -1.84, 1.84, 5.4] {
            k.pane(
                v(x, 4.14, side * 3.88),
                2.75,
                1.56,
                false,
                GLASS,
                TIMBER_WALL,
            );
        }
        for x in [-6.98, -3.62, 0., 3.62, 6.98] {
            k.block(
                v(x, 4.15, side * 3.94),
                v(0.18, 2.57, 0.35),
                0.,
                TIMBER_WALL,
            );
        }
        for x in [-5.52, -2.78, 2.78, 5.52] {
            k.pane(
                v(x, 1.62, side * 4.05),
                1.88,
                1.38,
                false,
                WINDOW,
                TIMBER_WALL,
            );
        }
        for x in [-7.39, -4.15, 4.15, 7.39] {
            k.block(v(x, 1.62, side * 4.07), v(0.22, 2.3, 0.19), 0., TIMBER_WALL);
        }
        k.block(
            v(0., 1.47, side * 4.10),
            v(2.17, 2.53, 0.16),
            0.,
            TIMBER_WALL,
        );
        k.block(
            v(0., 1.43, side * 4.19),
            v(1.80, 2.28, 0.14),
            0.,
            SHUTTER_RED,
        );
        for x in [-0.45, 0.45] {
            k.glass(
                v(x, 1.81, side * 4.31),
                glam::Vec3::Z * side,
                0.61,
                0.93,
                GLASS,
            );
            k.block(
                v(x * 0.27, 1.08, side * 4.3),
                v(0.045, 0.34, 0.10),
                0.,
                BRONZE,
            );
            k.block(v(x, 0.49, side * 4.27), v(0.87, 0.19, 0.04), 0., IRON);
        }
        k.block(v(0., 1.43, side * 4.265), v(0.032, 2.28, 0.025), 0., IRON);
        for z in [-2.24, 0., 2.24] {
            k.pane(
                v(side * 7.25, 4.16, z),
                1.88,
                1.68,
                true,
                WINDOW,
                TIMBER_WALL,
            );
        }
        for z in [-2.57, 2.57] {
            k.pane(
                v(side * 7.50, 1.56, z),
                1.55,
                1.65,
                true,
                GLASS,
                TIMBER_WALL,
            );
        }
        k.block(
            v(side * 7.37, 5.43, 0.),
            v(0.22, 0.23, 7.85),
            0.,
            LARCH_WARM,
        );
        k.pane(
            v(side * 7.26, 6.29, 0.),
            2.19,
            1.04,
            true,
            GLASS,
            TIMBER_WALL,
        );
    }
    entrance(k);
    k.roof(5.55, size, 1.08, ROOF_SLATE, 0.32);
    for side in [-1., 1.] {
        let h = 5.55 - 2.55 * 1.08 / 3.8;
        k.block(v(0., h - 0.06, side * 4.84), v(16.68, 0.24, 0.14), 0., IRON);
        for i in -6..=6 {
            let x = i as f32 * 1.28;
            k.bar(
                v(x, 5.39, side * 3.73),
                v(x, h - 0.09, side * 4.81),
                0.13,
                0.13,
                4,
                TIMBER_WALL,
            );
        }
        for z in [-4.86, 4.86] {
            k.bar(
                v(side * 8.32, 8.12, 0.),
                v(side * 8.32, h, z),
                0.17,
                0.17,
                4,
                TIMBER_WALL,
            );
        }
    }
    k.chimney(3.8, -1.2, 6.8, 10.35, 0.83, STONE_WALL);
    super::built::terrace(k);
}

fn entrance(k: &mut Kit) {
    k.block(v(-7.62, 1.39, 0.), v(0.28, 2.75, 3.18), 0., TIMBER_WALL);
    for side in [-1., 1.] {
        k.block(
            v(-7.83, 1.31, side * 0.54),
            v(0.18, 2.36, 1.05),
            0.,
            SHUTTER_RED,
        );
        k.glass(
            v(-7.97, 1.79, side * 0.54),
            glam::Vec3::NEG_X,
            0.69,
            0.94,
            GLASS,
        );
        k.block(v(-7.94, 0.33, side * 0.54), v(0.06, 0.20, 1.), 0., IRON);
        k.block(v(-8., 1.05, side * 0.14), v(0.12, 0.51, 0.055), 0., BRONZE);
        k.block(
            v(-7.89, 1.44, side * 1.36),
            v(0.34, 2.65, 0.23),
            0.,
            LARCH_WARM,
        );
        k.bar(
            v(-7.98, 1.81, side * 1.36),
            v(-8.47, 2.65, side * 1.36),
            0.095,
            0.095,
            4,
            TIMBER_WALL,
        );
        k.block(v(-8.09, 1.69, side * 1.36), v(0.14, 0.37, 0.17), 0., IRON);
        k.block(v(-8.17, 1.69, side * 1.36), v(0.06, 0.27, 0.12), 0., WINDOW);
    }
    k.block(v(-7.98, 2.74, 0.), v(1.22, 0.18, 3.64), 0., IRON);
    k.block(v(-7.98, 2.88, 0.), v(1.28, 0.16, 3.72), 0., SNOW);
    k.block(v(-7.93, -0.49, 0.), v(1.05, 1.24, 3.22), 0., STONE_QUOIN);
}

#[cfg(test)]
mod tests {
    use crate::mesh::PropMat;
    use firn_world::scenery::Model;

    #[test]
    fn lift_lodge_has_glazed_doors_on_the_uphill_gable_and_a_clear_terrace() {
        let mesh = crate::models::scenery(Model::Refuge, 1, 0);
        for side in [-1., 1.] {
            let pane = mesh.vertices.iter().any(|p| {
                let [x, y, z] = p.position;
                x < -7.9
                    && (1.2..2.4).contains(&y)
                    && (0.0..1.0).contains(&(side * z))
                    && p.meta[2] == PropMat::Window as u8 as f32
            });
            assert!(pane);
        }
        let cap = mesh
            .vertices
            .iter()
            .filter_map(|p| {
                let [_, y, z] = p.position;
                (z > 4.35 && y < 0.5 && p.meta[2] == PropMat::Snow as u8 as f32).then_some(y)
            })
            .fold(0., f32::max);
        assert!((0.16..=0.21).contains(&cap));
    }
}
