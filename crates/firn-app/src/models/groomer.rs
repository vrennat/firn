//! A low, wide crawler. +Z points at the blade, the comb drags behind.
use super::kit::*;
use crate::mesh::PropMat;
use glam::Vec3;

const ENAMEL: Colour = [0.89, 0.071, 0.022, 0.06];
const STRIPE: Colour = [0.94, 0.79, 0.54, 0.04];
const RUBBER: Colour = [0.014, 0.019, 0.025, 0.02];
const SCREEN: Colour = [0.022, 0.084, 0.135, 0.];
const LENS: Colour = [0.76, 0.85, 0.9, 0.];

pub(super) fn build(k: &mut Kit, lod: usize) {
    let first = k.mesh.vertices.len();
    let close = lod == 0;
    k.block(v(0., 0.72, 0.), v(1.78, 0.65, 4.1), 0., BLACK);
    for s in [-1., 1.] {
        track(k, s, lod);
        k.block(v(s * 1.26, 1.03, 0.), v(1.06, 0.1, 3.85), 0., IRON);
    }
    // Vented engine hood behind the high cab.
    k.taper(
        v(0., 1.29, -1.1),
        v(1.89, 0.6, 2.03),
        1.67,
        1.86,
        0.,
        ENAMEL,
    );
    k.block(v(0., 1.57, -1.08), v(1.44, 0.09, 1.61), 0., IRON);
    if close {
        for i in -4..=4 {
            k.block(
                v(0., 1.63, -1.1 + i as f32 * 0.16),
                v(1.27, 0.046, 0.074),
                0.,
                BLACK,
            );
        }
        k.bar(
            v(-0.72, 1.51, -0.6),
            v(-0.72, 2.37, -0.6),
            0.085,
            0.07,
            8,
            IRON,
        );
        k.bar(
            v(-0.72, 2.35, -0.6),
            v(-0.72, 2.44, -0.79),
            0.07,
            0.07,
            8,
            BLACK,
        );
    }
    cab(k, lod);
    blade(k, lod);
    tiller(k, lod);

    // The general palette also serves cliffs and timber. Keep rubber and
    // paint smooth, with a reflective windscreen and bare steel on the scoop.
    for p in &mut k.mesh.vertices[first..] {
        let mat = if [SCREEN, STEEL, IRON].contains(&p.color) {
            PropMat::Metal
        } else {
            PropMat::Plain
        };
        p.meta[2] = f32::from(mat as u8);
        // Negative roughness tags the work lamps and amber domes in objects.wgsl.
        if p.color == LENS {
            p.meta[3] = -1.;
        }
        if p.color == ORANGE && p.position[1] > 2.8 {
            p.meta[3] = -2.;
        }
    }
}

fn track(k: &mut Kit, s: f32, lod: usize) {
    let x = s * 1.29;
    let mid = v(x, 0.46, 0.);
    // Chamfered leading idlers, with a continuous belt around the wheels.
    let rim = [
        (0., -1.67),
        (0., 1.67),
        (0.32, 2.15),
        (0.71, 2.15),
        (0.91, 1.85),
        (0.91, -1.85),
        (0.71, -2.15),
        (0.32, -2.15),
    ]
    .map(|(y, z)| v(x, y, z));
    let half = Vec3::X * 0.55;
    for i in 0..rim.len() {
        let (a, b) = (rim[i], rim[(i + 1) % rim.len()]);
        k.quad(mid, [a - half, b - half, b + half, a + half], RUBBER);
        for edge in [-half, half] {
            k.face(mid, [a + edge, b + edge, mid + edge], BLACK);
        }
        if lod == 0 && i != 0 {
            let count = (a.distance(b) / 0.22).ceil() as usize;
            for j in 0..count {
                let at = a.lerp(b, (j as f32 + 0.5) / count as f32);
                k.block(at, v(1.17, 0.092, 0.092), 0., IRON);
            }
        }
    }
    if lod < 2 {
        for i in -2..=2 {
            let hub = v(x + s * 0.54, 0.46, i as f32 * 0.81);
            let out = Vec3::X * s;
            k.bar(hub, hub + out * 0.05, 0.373, 0.339, 10, IRON);
            if lod == 0 {
                k.bar(hub + out * 0.05, hub + out * 0.073, 0.245, 0.2, 10, STEEL);
                k.bar(
                    hub + out * 0.073,
                    hub + out * 0.107,
                    0.103,
                    0.093,
                    8,
                    ENAMEL,
                );
            }
        }
    }
}

fn cab(k: &mut Kit, lod: usize) {
    k.taper(v(0., 1.23, 1.), v(2.49, 0.56, 2.08), 2.34, 1.88, 0., ENAMEL);
    k.block(v(0., 1.48, 1.), v(2.37, 0.072, 1.94), 0., STRIPE);
    // Sloping windscreen, clipped corners, deep sun visor.
    let corners = |x: f32, y: f32, rear: f32, nose: f32| {
        [
            v(-x, y, rear),
            v(x, y, rear),
            v(x, y, nose - 0.37),
            v(x - 0.35, y, nose),
            v(0., y, nose),
            v(-x + 0.35, y, nose),
            v(-x, y, nose - 0.37),
        ]
    };
    let sill = corners(1.14, 1.51, 0.08, 1.94);
    let top = corners(1.04, 2.66, -0.03, 1.66);
    for i in 0..sill.len() {
        let j = (i + 1) % sill.len();
        k.quad(v(0., 2., 1.), [sill[i], sill[j], top[j], top[i]], SCREEN);
        if lod < 2 && i != 4 {
            k.bar(sill[i], top[i], 0.06, 0.056, 5, BLACK);
        }
    }
    k.block(v(0., 2.66, 0.88), v(2.41, 0.12, 2.12), 0., BLACK);
    k.taper(
        v(0., 2.78, 0.83),
        v(2.46, 0.18, 2.06),
        2.15,
        1.74,
        0.,
        ENAMEL,
    );
    if lod == 0 {
        k.taper(v(0., 2.91, 0.76), v(1.08, 0.12, 0.82), 0.94, 0.73, 0., IRON);
        for i in -2..=2 {
            k.block(
                v(0., 2.98, 0.76 + 0.12 * i as f32),
                v(0.8, 0.043, 0.051),
                0.,
                BLACK,
            );
        }
    }
    for s in [-1., 1.] {
        k.block(v(s * 0.83, 2.67, 1.958), v(0.49, 0.11, 0.055), 0., LENS);
        k.bar(
            v(s * 0.88, 2.84, 0.45),
            v(s * 0.88, 3.085, 0.45),
            0.118,
            0.089,
            8,
            ORANGE,
        );
        if lod == 0 {
            k.bar(
                v(s * 0.88, 2.86, 0.45),
                v(s * 0.88, 2.94, 0.45),
                0.14,
                0.14,
                8,
                IRON,
            );
            k.block(v(s * 0.8, 2.66, -0.19), v(0.54, 0.1, 0.06), 0., LENS);
            k.block(v(s * 1.16, 1.65, 0.34), v(0.068, 0.052, 0.23), 0., BLACK);
            // Mirrors, entry rails, work lights and twin wipers.
            k.bar(
                v(s * 1.03, 2.45, 1.23),
                v(s * 1.48, 2.31, 1.46),
                0.033,
                0.033,
                5,
                IRON,
            );
            k.block(
                v(s * 1.49, 2.22, 1.46),
                v(0.17, 0.31, 0.095),
                s * 0.28,
                BLACK,
            );
            k.bar(
                v(s * 1.28, 1.06, -1.92),
                v(s * 1.28, 1.62, -1.71),
                0.033,
                0.033,
                5,
                STEEL,
            );
            k.bar(
                v(s * 1.28, 1.62, -1.71),
                v(s * 1.28, 1.62, -0.31),
                0.033,
                0.033,
                5,
                STEEL,
            );
            k.bar(
                v(s * 1.28, 1.62, -0.31),
                v(s * 1.28, 1.06, -0.19),
                0.033,
                0.033,
                5,
                STEEL,
            );
            k.block(v(s * 0.86, 1.25, 2.021), v(0.48, 0.23, 0.11), 0., BLACK);
            k.block(v(s * 0.86, 1.26, 2.086), v(0.37, 0.132, 0.043), 0., LENS);
            k.bar(
                v(s * 0.61, 1.52, 1.974),
                v(s * 0.19, 2.02, 1.852),
                0.015,
                0.015,
                4,
                BLACK,
            );
            k.block(
                v(s * 0.68, 1.26, -2.103),
                v(0.34, 0.14, 0.095),
                0.,
                [0.43, 0.01, 0.01, 0.],
            );
        }
    }
}

fn blade(k: &mut Kit, lod: usize) {
    // Three bent panels. The tips curl forwards to carry loose snow.
    let profile = [
        (-0.055, 3.46),
        (0.13, 3.39),
        (0.62, 3.15),
        (1.03, 3.17),
        (1.19, 3.26),
    ];
    let stations = [(-2.5, 0.32), (-1.61, 0.), (0., 0.), (1.61, 0.), (2.5, 0.32)];
    for &[(x, a), (u, b)] in stations.array_windows() {
        for (i, &[(y, z), (h, w)]) in profile.array_windows().enumerate() {
            let colour = [IRON, STEEL, STEEL, ENAMEL][i];
            let face = [
                v(x, y, z + a),
                v(u, y, z + b),
                v(u, h, w + b),
                v(x, h, w + a),
            ];
            let back = face.map(|p| p - Vec3::Z * 0.067);
            let inside = face[0].midpoint(back[2]);
            k.quad(inside, face, colour);
            k.quad(inside, back, colour);
            for (j, m, edge) in [
                (0, 3, x == -2.5),
                (1, 2, u == 2.5),
                (0, 1, i == 0),
                (2, 3, i == 3),
            ] {
                if edge {
                    k.quad(inside, [face[j], face[m], back[m], back[j]], ENAMEL);
                }
            }
        }
        if lod == 0 {
            k.bar(
                v(x, 1.18, 3.24 + a),
                v(u, 1.18, 3.24 + b),
                0.046,
                0.046,
                5,
                ENAMEL,
            );
        }
    }
    k.block(v(0., 0.46, 3.08), v(3.27, 0.21, 0.14), 0., IRON);
    for s in [-1., 1.] {
        k.bar(
            v(s * 0.63, 0.45, 1.78),
            v(s * 1.21, 0.46, 3.08),
            0.12,
            0.104,
            5,
            IRON,
        );
        if lod < 2 {
            k.bar(
                v(s * 0.57, 0.58, 1.87),
                v(s * 0.88, 0.98, 3.09),
                0.071,
                0.045,
                6,
                STEEL,
            );
            k.bar(
                v(s * 2.46, 0.91, 3.46),
                v(s * 2.46, 1.61, 3.46),
                0.035,
                0.035,
                5,
                ORANGE,
            );
            for x in [0.85, 1.61, 2.48] {
                let at = |y, z: f32| v(x * s, y, z + if x > 2. { 0.31 } else { 0. });
                k.bar(at(0.12, 3.29), at(0.62, 3.04), 0.063, 0.063, 5, ENAMEL);
                k.bar(at(0.62, 3.04), at(1.12, 3.1), 0.063, 0.063, 5, ENAMEL);
            }
        }
    }
}

fn tiller(k: &mut Kit, lod: usize) {
    for s in [-1., 1.] {
        k.bar(
            v(s * 0.61, 0.81, -1.91),
            v(s * 1.21, 0.36, -3.25),
            0.111,
            0.084,
            6,
            IRON,
        );
    }
    k.bar(
        v(-2.33, 0.26, -3.41),
        v(2.33, 0.26, -3.41),
        0.29,
        0.29,
        8,
        BLACK,
    );
    k.taper(
        v(0., 0.49, -3.42),
        v(4.91, 0.35, 0.88),
        4.71,
        0.52,
        0.,
        ENAMEL,
    );
    k.block(v(0., 0.093, -3.86), v(4.85, 0.17, 0.44), 0., RUBBER);
    if lod < 2 {
        for x in [-2.28, -1.2, 0., 1.2, 2.28] {
            k.block(v(x, 0.56, -3.42), v(0.13, 0.26, 0.78), 0., IRON);
        }
    }
    if lod == 0 {
        for i in -20..=20 {
            k.block(
                v(i as f32 * 0.117, 0.042, -4.1),
                v(0.066, 0.124, 0.21),
                0.,
                IRON,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_world::scenery::Model;

    #[test]
    fn grouser_detail_drops_away_but_the_groomer_keeps_its_silhouette() {
        let mut counts = vec![];
        for lod in 0..=crate::models::edges(Model::Groomer).len() {
            let mesh = crate::models::scenery(Model::Groomer, 0, lod);
            let mut low = Vec3::splat(f32::INFINITY);
            let mut high = -low;
            for vertex in &mesh.vertices {
                let p = Vec3::from(vertex.position);
                assert!(p.is_finite() && Vec3::from(vertex.normal).is_normalized());
                low = low.min(p);
                high = high.max(p);
            }
            assert!(low.abs_diff_eq(v(-2.5, -0.055, -4.2), 0.13), "{low:?}");
            assert!(high.abs_diff_eq(v(2.5, 3.085, 3.78), 0.05), "{high:?}");
            counts.push(mesh.indices.len() / 3);
        }
        assert_eq!(counts.len(), 3);

        assert!(
            counts[0] > 2 * counts[1] && counts[1] > 2 * counts[2],
            "{counts:?}"
        );
    }
}
