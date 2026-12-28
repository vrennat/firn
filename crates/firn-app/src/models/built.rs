//! What people have put on the mountain, in metres. Fronts look along +z, ridges
//! and ropes run along x unless it says otherwise.
use super::kit::*;
use glam::Vec3;
use std::f32::consts::TAU;

const DOOR: Colour = [0.35, 0.02, 0.012, 0.];

/// One room of stone and timber with a chimney and a flag.
pub fn hut(k: &mut Kit, rime: bool) {
    let (stone, wood, tile) = if rime {
        let frost = [0.62, 0.72, 0.85, 1.];
        (frost, frost, SNOW)
    } else {
        (MASONRY, TIMBER, RUST)
    };
    let size = v(6.6, 1.9, 4.4);
    k.walls(2.5, size, wood);
    k.block(v(0., -0.1, 0.), v(6.9, 2.3, 4.7), 0., stone);
    k.roof(2.5, size, 0.6, tile, if rime { 0.7 } else { 0.5 });
    k.block(v(1.9, 4.2, -0.9), v(0.8, 2., 0.8), 0., stone);
    k.block(v(1.9, 5.3, -0.9), v(0.95, 0.22, 0.95), 0., SNOW);
    for x in [-2.1, 2.1] {
        k.pane(v(x, 1.75, 2.24), 1.1, 0.9, false, WINDOW, RED);
        k.block(v(x - 0.85, 1.75, 2.27), v(0.42, 1.06, 0.07), 0., RED);
        k.block(v(x + 0.85, 1.75, 2.27), v(0.42, 1.06, 0.07), 0., RED);
        k.pane(v(x, 1.75, -2.24), 0.9, 0.8, false, WINDOW, RED);
    }
    k.pane(v(0., 1.2, 2.34), 1., 2.2, false, DOOR, PLANK);
    for x in [-3.34, 3.34] {
        k.pane(v(x, 2.4, 0.), 0.8, 0.8, true, WINDOW, RED);
    }
    k.bar(v(-3.9, -0.5, 1.6), v(-3.9, 6.4, 1.6), 0.06, 0.04, 5, STEEL);
    let cloth = [
        v(-3.9, 6.3, 1.6),
        v(-3.9, 5.5, 1.6),
        v(-5.3, 5.35, 1.9),
        v(-5.3, 6.1, 1.9),
    ];
    k.sheet(cloth, ORANGE);
    if rime {
        // Feathers of rime grow into the wind.
        for _ in 0..40 {
            let (x, y) = (k.range(-3.3, 3.3), k.range(0.2, 3.9));
            let z = 2.2 - (y - 2.5).max(0.) * 1.1;
            let tip = v(x + 0.12, y + 0.06, z + k.range(0.3, 0.75));
            k.bar(v(x, y, z), tip, 0.1, 0., 4, SNOW);
        }
        k.blob(v(-3.9, 6.5, 1.6), v(0.18, 0.3, 0.2), SNOW, SNOW);
    }
}

/// Half way up: two floors of lit windows over a sun deck.
pub fn refuge(k: &mut Kit) {
    let size = v(14.5, 3.6, 7.6);
    k.walls(5.3, size, PLANK);
    k.block(v(0., 0.7, 0.), v(14.9, 4., 8.), 0., MASONRY);
    k.roof(5.3, size, 1.1, RUST, 0.6);
    for x in [-4.6, 3.8] {
        k.block(v(x, 9.2, -1.2), v(1.2, 4.2, 1.2), 0., MASONRY);
        k.block(v(x, 11.4, -1.2), v(1.4, 0.25, 1.4), 0., SNOW);
    }
    for (row, y) in [(0, 1.5), (1, 4.1)] {
        for i in 0..5 {
            let x = -5.6 + 2.8 * i as f32;
            if row == 0 && i == 2 {
                k.pane(v(x, 1.25, 4.04), 1.5, 2.3, false, DOOR, PLANK);
                continue;
            }
            let z = if row == 0 { 4.04 } else { 3.84 };
            k.pane(v(x, y, z), 1.2, 1.25, false, WINDOW, PLANK);
            k.pane(v(x, y, -z), 1.1, 1.1, false, WINDOW, PLANK);
            for s in [-0.92, 0.92] {
                k.block(v(x + s, y, z + 0.03), v(0.46, 1.35, 0.08), 0., RED);
            }
        }
    }
    for x in [-7.48, 7.48] {
        for z in [-1.9, 1.9] {
            k.pane(v(x, 2., z), 1.1, 1.2, true, WINDOW, PLANK);
            k.pane(v(x * 0.973, 4.3, z), 1.1, 1.2, true, WINDOW, PLANK);
        }
        k.pane(v(x * 0.973, 6.7, 0.), 1.2, 1.2, true, WINDOW, PLANK);
    }
    // The balcony, and the deck with its railing and benches.
    k.block(v(0., 3., 4.6), v(13.4, 0.16, 1.5), 0., TIMBER);
    k.block(v(0., 3.95, 5.3), v(13.4, 0.12, 0.1), 0., TIMBER);
    k.block(v(0., 3.13, 4.7), v(13.2, 0.14, 1.2), 0., SNOW);
    k.block(v(0., -0.35, 7.4), v(12.4, 0.9, 6.), 0., TIMBER);
    k.block(v(0., 0.16, 7.4), v(12.2, 0.14, 5.8), 0., SNOW);
    for i in 0..10 {
        let x = -6. + 12. * i as f32 / 9.;
        k.bar(v(x, 0.1, 10.2), v(x, 1.15, 10.2), 0.05, 0.05, 4, TIMBER);
        k.bar(v(x, 2.9, 5.3), v(x, 4., 5.3), 0.05, 0.05, 4, TIMBER);
    }
    k.block(v(0., 1.15, 10.2), v(12.3, 0.1, 0.12), 0., TIMBER);
    for x in [-3.6, 3.6] {
        k.block(v(x, 0.85, 7.8), v(2.4, 0.1, 0.9), 0., PLANK);
        k.bar(v(x, 0.2, 7.8), v(x, 3., 7.8), 0.05, 0.05, 5, STEEL);
        // Closed parasols.
        k.bar(v(x, 1.4, 7.8), v(x, 3.1, 7.8), 0.24, 0., 6, ORANGE);
    }
}

/// Dark hay barn on short legs.
pub fn barn(k: &mut Kit) {
    let size = v(5.4, 1.6, 4.);
    for (x, z) in [(-2.2, -1.5), (2.2, -1.5), (-2.2, 1.5), (2.2, 1.5)] {
        k.bar(v(x, -1.5, z), v(x, 0.5, z), 0.2, 0.26, 5, MASONRY);
    }
    k.walls(2.6, size, TIMBER);
    k.roof(2.6, size, 0.7, SILVER, 0.55);
    // Beams that cross at the corners, and the loft door.
    for (x, z) in [(-2.7, -2.), (2.7, -2.), (-2.7, 2.), (2.7, 2.)] {
        k.block(v(x, 1.4, z), v(0.34, 2.5, 0.34), 0., PLANK);
    }
    k.block(v(0., 1.4, 2.04), v(1.5, 1.7, 0.09), 0., PLANK);
}

pub fn chalet(k: &mut Kit, tint: Colour) {
    let size = v(9.2, 3.1, 7.6);
    k.walls(4.9, size, tint);
    k.block(v(0., 0.5, 0.), v(9.5, 3.4, 7.9), 0., PLASTER);
    k.roof(4.9, size, 1.2, TIMBER, 0.6);
    k.block(v(2.6, 7.7, -1.), v(0.9, 2.2, 0.9), 0., MASONRY);
    k.block(v(2.6, 8.9, -1.), v(1.05, 0.22, 1.05), 0., SNOW);
    k.block(v(0., 2.65, 4.4), v(9., 0.14, 1.2), 0., TIMBER);
    k.block(v(0., 3.5, 4.95), v(9., 0.1, 0.1), 0., TIMBER);
    for y in [1.35, 3.85] {
        for (i, x) in [-3., 0., 3.].into_iter().enumerate() {
            // Not everybody is at home.
            let lit = (i + usize::from(y > 2.)) % 3 != 1;
            let glass = if lit { WINDOW } else { GLASS };
            for z in [-1., 1.] {
                k.pane(
                    v(x, y, 3.98 * z - if y > 2. { 0.14 * z } else { 0. }),
                    1.1,
                    1.2,
                    false,
                    glass,
                    PLANK,
                );
            }
        }
        for x in [-4.78_f32, 4.78] {
            k.pane(
                v(x - if y > 2. { 0.14 * x.signum() } else { 0. }, y, 0.6),
                1.1,
                1.2,
                true,
                WINDOW,
                PLANK,
            );
        }
    }
}

/// White, with a tower at one end and a slender spire.
pub fn church(k: &mut Kit) {
    let size = v(11.5, 4.4, 6.4);
    k.walls(5.4, size, PLASTER);
    k.roof(5.4, size, 0.6, TIMBER, 0.6);
    k.block(v(-7., 6., 0.), v(4.2, 14.4, 4.2), 0., PLASTER);
    k.block(v(-7., 13.4, 0.), v(4.6, 0.4, 4.6), 0., TIMBER);
    k.bar(v(-7., 13.5, 0.), v(-7., 21.5, 0.), 3., 0., 4, TIMBER);
    k.bar(v(-7.05, 17.6, 0.05), v(-7., 21.8, 0.), 1.5, 0., 4, SNOW);
    k.bar(v(-7., 21.4, 0.), v(-7., 23.2, 0.), 0.07, 0.05, 4, YELLOW);
    k.block(v(-7., 22.6, 0.), v(0.9, 0.1, 0.1), 0., YELLOW);
    for z in [-2.14, 2.14] {
        k.pane(v(-7., 11.4, z), 1.3, 2., false, BLACK, PLASTER);
        k.block(v(-7., 8.9, z), v(1.7, 1.7, 0.1), 0.785, YELLOW);
        for x in [-2.4, 0.6, 3.6] {
            k.pane(v(x, 2.9, z * 1.505), 0.9, 2.5, false, WINDOW, MASONRY);
        }
    }
    for x in [-9.14, -4.86] {
        k.pane(v(x, 11.4, 0.), 1.3, 2., true, BLACK, PLASTER);
    }
}

/// The bell the drop is named for: a bronze bell in an oak frame on two cairns.
pub fn bell(k: &mut Kit) {
    for x in [-1.45, 1.45] {
        let before = k.mesh.vertices.len();
        super::stone::cairn(k, 0.3);
        k.shift(before, v(x, 0., 0.));
        k.block(v(x, 2.4, 0.), v(0.3, 4.4, 0.3), 0., PLANK);
        k.bar(v(x, 1.1, 0.95), v(x, 2.9, 0.), 0.09, 0.09, 4, PLANK);
        k.bar(v(x, 1.1, -0.95), v(x, 2.9, 0.), 0.09, 0.09, 4, PLANK);
        k.bar(v(x, 3.5, 0.), v(x * 0.45, 4.4, 0.), 0.09, 0.09, 4, PLANK);
    }
    k.block(v(0., 4.55, 0.), v(3.9, 0.34, 0.36), 0., PLANK);
    k.block(v(0., 4.8, 0.), v(4., 0.2, 0.5), 0., SNOW);
    // Bolt the crown to the beam. The gap shows against the sky at the bell.
    k.bar(v(0., 4.27, 0.), v(0., 4.44, 0.), 0.11, 0.11, 6, BLACK);
    let rings = [
        (4.3, 0.12),
        (4.1, 0.42),
        (3.99, 0.45),
        (3.94, 0.49),
        (3.9, 0.46),
        (3.4, 0.55),
        (2.95, 0.72),
        (2.82, 0.88),
        (2.8, 0.92),
        (2.75, 0.9),
    ];
    for w in rings.windows(2) {
        k.bar(
            v(0., w[0].0, 0.),
            v(0., w[1].0, 0.),
            w[0].1,
            w[1].1,
            10,
            BRONZE,
        );
    }
    k.bar(v(0., 2.78, 0.), v(0., 2.45, 0.), 0.1, 0.17, 6, BLACK);
    k.bar(v(0., 2.45, 0.), v(0.1, 0.9, 0.), 0.022, 0.022, 3, RED);
}
/// A lattice mast, 30 m high, red and white, with a light on top.
pub fn mast(k: &mut Kit) {
    let foot = |i: usize, t: f32| {
        let a = i as f32 * TAU / 3.;
        v(a.cos(), 0., a.sin()) * (0.9 - 0.55 * t) + v(0., 30. * t - 1.2, 0.)
    };
    const N: usize = 14;
    for s in 0..N {
        let (a, b) = (s as f32 / N as f32, (s + 1) as f32 / N as f32);
        let paint = if (s / 2) % 2 == 0 { RED } else { PLASTER };
        for i in 0..3 {
            k.bar(foot(i, a), foot(i, b), 0.075, 0.075, 4, paint);
            k.bar(foot(i, a), foot((i + 1) % 3, b), 0.035, 0.035, 3, paint);
            k.bar(foot(i, b), foot((i + 1) % 3, b), 0.035, 0.035, 3, paint);
        }
    }
    for (y, a, r) in [(21., 0.4, 0.9), (17.5, 2.6, 0.7), (24., 4.4, 0.55)] {
        let d = v(f32::cos(a), 0., f32::sin(a));
        k.bar(
            v(0., y, 0.) + d * 0.45,
            v(0., y, 0.) + d * 0.8,
            r * 0.4,
            r,
            9,
            PLASTER,
        );
    }
    for i in 0..3 {
        let a = i as f32 * TAU / 3. + 0.5;
        let d = v(a.cos(), 0., a.sin());
        k.bar(
            v(0., 23., 0.) + d * 0.4,
            d * 12. - v(0., 1.5, 0.),
            0.022,
            0.022,
            3,
            STEEL,
        );
    }
    k.bar(v(0., 28.6, 0.), v(0., 31.6, 0.), 0.05, 0.03, 4, STEEL);
    k.bar(v(0., 31.5, 0.), v(0., 31.95, 0.), 0.2, 0.2, 6, BEACON);
    // The equipment shed.
    k.block(v(2.2, 0.8, -1.8), v(2.2, 2.6, 1.8), 0.3, STEEL);
    k.block(v(2.2, 2.25, -1.8), v(2.4, 0.4, 2.), 0.3, SNOW);
}

pub fn cross(k: &mut Kit) {
    super::stone::cairn(k, 0.);
    k.block(v(0., 2.5, 0.), v(0.26, 4.6, 0.26), 0., PLANK);
    k.block(v(0., 3.7, 0.), v(2.1, 0.26, 0.26), 0., PLANK);
    k.block(v(0., 3.88, 0.), v(2.1, 0.12, 0.3), 0., SNOW);
    k.block(v(0., 4.86, 0.), v(0.32, 0.14, 0.32), 0., SNOW);
}

/// Finger posts that point every which way.
pub fn sign(k: &mut Kit) {
    k.bar(v(0., -0.6, 0.), v(0., 2.7, 0.), 0.075, 0.065, 6, PLANK);
    for ((y, a, w), paint) in firn_world::scenery::SIGN_BOARDS
        .into_iter()
        .zip([YELLOW, YELLOW, RED])
    {
        let (y, a, w) = (y as f32, a as f32, w as f32);
        let d = v(f32::cos(a), 0., f32::sin(a));
        let up = v(0., 0.14, 0.);
        let (from, to) = (v(0., y, 0.) - d * 0.12, v(0., y, 0.) + d * w);
        k.sheet([from - up, to - up, to + up, from + up], paint);
        k.sheet([to - up, to + d * 0.2, to + d * 0.2, to + up], paint);
    }
    k.blob(v(0., 2.74, 0.), v(0.16, 0.1, 0.16), SNOW, SNOW);
}

/// Marks the edge of a piste. It gives way.
pub fn pole(k: &mut Kit) {
    k.bar(v(0., -0.5, 0.), v(0., 1.45, 0.), 0.028, 0.028, 5, ORANGE);
    k.bar(v(0., 1.45, 0.), v(0., 1.9, 0.), 0.03, 0.03, 5, BLACK);
    k.bar(v(0., 1.55, 0.), v(0., 1.72, 0.), 0.036, 0.036, 5, YELLOW);
}

/// Padded mast with a service box, two outriggers and snow hoods.
pub fn floodlight(k: &mut Kit) {
    k.bar(v(0., -0.72, 0.), v(0., 9.86, 0.), 0.16, 0.10, 8, STEEL);
    k.bar(v(0., -0.3, 0.), v(0., 1.93, 0.), 0.26, 0.26, 10, ORANGE);
    for y in [0.44, 1.56] {
        k.bar(v(0., y, 0.), v(0., y + 0.11, 0.), 0.265, 0.265, 10, BLACK);
    }
    k.block(v(0., 3.24, -0.19), v(0.37, 0.64, 0.26), 0., STEEL);
    k.block(v(0., 9.15, 0.), v(2.95, 0.12, 0.16), 0., STEEL);
    for side in [-1., 1.] {
        let x = side * 0.89;
        k.bar(v(0., 8.11, 0.), v(x, 9.15, 0.), 0.055, 0.055, 5, STEEL);
        k.block(v(x, 9.6, 0.), v(1.03, 0.8, 0.58), 0., BLACK);
        k.block(v(x, 10.04, 0.), v(1.13, 0.13, 0.77), 0., SNOW);
        let glass = [1., 0.85, 0.62, -4.];
        for z in [-0.3, 0.3] {
            k.block(v(x, 9.61, z), v(0.89, 0.61, 0.03), 0., glass);
        }
        k.block(v(x, 9.19, 0.), v(0.89, 0.035, 0.53), 0., glass);
    }
}

/// A lamp on a wooden post, lit day and night.
pub fn lantern(k: &mut Kit) {
    k.bar(v(0., -0.6, 0.), v(0., 2.9, 0.), 0.085, 0.07, 6, TIMBER);
    k.bar(v(0., 2.72, 0.), v(0.72, 2.72, 0.), 0.045, 0.04, 4, TIMBER);
    k.bar(v(0., 2.3, 0.), v(0.42, 2.7, 0.), 0.035, 0.035, 4, TIMBER);
    k.blob(v(0.2, 2.8, 0.), v(0.42, 0.08, 0.1), SNOW, SNOW);
    let x = 0.66;
    k.block(v(x, 2.24, 0.), v(0.26, 0.4, 0.26), 0., LAMP);
    k.taper(v(x, 2.51, 0.), v(0.42, 0.16, 0.42), 0.1, 0.1, 0., BLACK);
    k.block(v(x, 2.01, 0.), v(0.32, 0.06, 0.32), 0., BLACK);
    for (a, b) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
        k.bar(
            v(x + 0.14 * a, 2., 0.14 * b),
            v(x + 0.14 * a, 2.46, 0.14 * b),
            0.018,
            0.018,
            3,
            BLACK,
        );
    }
    k.bar(v(x, 2.55, 0.), v(x, 2.7, 0.), 0.012, 0.012, 3, BLACK);
}

/// A round paper lantern on a bent cane.
pub fn paper_lantern(k: &mut Kit) {
    k.bar(v(0., -0.5, 0.), v(0.04, 1.9, 0.), 0.035, 0.026, 5, PLANK);
    k.bar(v(0.04, 1.9, 0.), v(0.3, 2.25, 0.), 0.026, 0.018, 4, PLANK);
    k.bar(v(0.3, 2.25, 0.), v(0.55, 2.2, 0.), 0.018, 0.012, 4, PLANK);
    let glow = [1., 0.36, 0.12, -2.2];
    let rings = [
        (2.02, 0.11),
        (1.93, 0.21),
        (1.78, 0.25),
        (1.62, 0.2),
        (1.54, 0.11),
    ];
    for w in rings.windows(2) {
        k.bar(
            v(0.55, w[0].0, 0.),
            v(0.55, w[1].0, 0.),
            w[0].1,
            w[1].1,
            9,
            glow,
        );
    }
    k.bar(v(0.55, 2.04, 0.), v(0.55, 2.18, 0.), 0.1, 0.1, 8, BLACK);
    k.bar(v(0.55, 1.52, 0.), v(0.55, 1.2, 0.), 0.02, 0.03, 4, RED);
    k.blob(v(0.55, 2.2, 0.), v(0.14, 0.06, 0.14), SNOW, SNOW);
}

/// Four metres of steel fence that holds a slope's snow back. It looks downhill.
pub fn snow_bridge(k: &mut Kit) {
    for x in [-1.5, 1.5] {
        k.bar(v(x, -0.8, -0.3), v(x, 3., 0.55), 0.09, 0.08, 5, RUST);
        k.bar(v(x, -0.9, 2.1), v(x, 1.9, 0.3), 0.075, 0.075, 5, STEEL);
    }
    for i in 0..6 {
        let y = 0.35 + 0.5 * i as f32;
        let z = -0.12 + 0.22 * y;
        k.block(v(0., y, z - 0.1), v(4., 0.17, 0.09), 0., RUST);
        k.block(v(0., y + 0.11, z - 0.12), v(3.9, 0.06, 0.14), 0., SNOW);
    }
    // Snow has piled up behind it.
    let n = 5;
    for i in 0..n {
        let x = -1.7 + 3.4 * i as f32 / (n - 1) as f32;
        let r = v(0.75, k.range(1.1, 1.8), 0.75);
        k.blob(v(x, 0.1, -0.75), r, SNOW, SNOW);
    }
}

/// Weathered slats and posts, three metres of them.
pub fn slat_fence(k: &mut Kit) {
    for x in [-1.5, 0., 1.5] {
        let lean = k.range(-0.12, 0.12);
        k.bar(
            v(x, -0.5, 0.),
            v(x + lean, 1.45, lean),
            0.055,
            0.05,
            5,
            SILVER,
        );
    }
    for i in 0..3 {
        let y = 0.4 + 0.42 * i as f32;
        let (a, b) = (k.range(-0.09, 0.09), k.range(-0.09, 0.09));
        let mid = v(0., y + (a + b) * 0.5, 0.06);
        k.block(mid, v(3.1, 0.15, 0.05), 0., SILVER);
        k.block(mid + v(0., 0.09, 0.), v(3., 0.05, 0.09), 0., SNOW);
    }
}

/// An arched wooden bridge, 13 m long in x.
pub fn footbridge(k: &mut Kit) {
    let at = |t: f32| {
        v(
            -6.5 + 13. * t,
            0.35 + 1.5 * (1. - (2. * t - 1.).powi(2)),
            0.,
        )
    };
    const N: usize = 10;
    for i in 0..N {
        let (a, b) = (at(i as f32 / N as f32), at((i + 1) as f32 / N as f32));
        let tilt = (b - a).normalize();
        let up = v(-tilt.y, tilt.x, 0.);
        let deck = |s: f32, h: f32| [a + v(0., 0., s) + up * h, b + v(0., 0., s) + up * h];
        let ([p, q], [r, s]) = (deck(-1., 0.), deck(1., 0.));
        let ([e, f], [g, h]) = (deck(-1., 0.22), deck(1., 0.22));
        let mid = (a + b) * 0.5 + up * 0.11;
        k.quad(mid, [p, q, s, r], TIMBER);
        k.quad(mid, [p, q, f, e], TIMBER);
        k.quad(mid, [r, s, h, g], TIMBER);
        for z in [-1., 1.] {
            let rail = up * 1.25 + v(0., 0., z);
            k.bar(a + rail, b + rail, 0.06, 0.06, 4, PLANK);
            k.bar(a + v(0., 0., z), a + rail, 0.055, 0.055, 4, PLANK);
        }
    }
    // One layer of snow along the whole deck, round at the sides and thin at both ends.
    const SIDE: [(f32, f32); 7] = [
        (-0.97, 0.),
        (-0.94, 0.2),
        (-0.8, 0.31),
        (0., 0.35),
        (0.8, 0.31),
        (0.94, 0.2),
        (0.97, 0.),
    ];
    let ends = [(0., 0.1), (0.02, 0.8)];
    let rows = (ends.into_iter())
        .chain((1..N).map(|i| (i as f32 / N as f32, 1.)))
        .chain(ends.into_iter().rev().map(|(t, high)| (1. - t, high)));
    let mut points = Vec::new();
    for (t, high) in rows {
        let high = high * k.range(0.92, 1.08);
        points.extend(SIDE.map(|(z, y)| at(t) + v(0., y * high, z)));
    }
    let mut tris = Vec::new();
    for i in (0..points.len() - SIDE.len()).filter(|i| i % SIDE.len() + 1 < SIDE.len()) {
        let next = i + SIDE.len();
        tris.extend([[i, i + 1, next], [i + 1, next + 1, next]]);
    }
    k.snow(&points, &tris, |i| {
        [0, SIDE.len() - 1].contains(&(i % SIDE.len()))
    });
    for x in [-6.5, 6.5] {
        k.block(v(x, -0.4, 0.), v(1.3, 2., 2.8), 0., MASONRY);
        for z in [-1., 1.] {
            k.bar(v(x, -0.3, z), v(x, 1.8, z), 0.09, 0.08, 5, PLANK);
            k.blob(v(x, 1.85, z), v(0.15, 0.08, 0.15), SNOW, SNOW);
        }
    }
}

/// Where a lift ends: a shed roof on four posts over the big wheel. The rope
/// leaves along +z.
pub fn station(k: &mut Kit) {
    for (x, z) in [(-2.4, -2.6), (2.4, -2.6), (-2.4, 2.6), (2.4, 2.6)] {
        k.block(v(x, 2.2, z), v(0.34, 6.6, 0.34), 0., STEEL);
    }
    let before = k.mesh.vertices.len();
    k.roof(5.4, v(6.4, 1.1, 5.6), 0.6, RUST, 0.55);
    // The ridge runs along the rope.
    for p in &mut k.mesh.vertices[before..] {
        let [x, y, z] = p.position;
        p.position = [-z, y, x];
        let [x, y, z] = p.normal;
        p.normal = [-z, y, x];
    }
    k.bar(v(0., 4.5, 0.), v(0., 4.75, 0.), 2.05, 2.05, 14, RUST);
    k.bar(v(0., 4.4, 0.), v(0., 5.4, 0.), 0.3, 0.3, 7, BLACK);
    k.block(v(0., -0.4, 0.), v(6., 1.1, 6.6), 0., MASONRY);
    k.block(v(0., 0.2, 0.), v(5.8, 0.16, 6.4), 0., SNOW);
    // The operator's cabin.
    k.block(v(3.6, 1.2, -3.8), v(2.4, 3., 2.4), 0., PLANK);
    k.block(v(3.6, 2.85, -3.8), v(2.9, 0.4, 2.9), 0., SNOW);
    k.pane(v(3.6, 1.8, -2.56), 1.4, 0.8, false, GLASS, TIMBER);
    k.pane(v(2.36, 1.8, -3.8), 1.4, 0.8, true, GLASS, TIMBER);
}

/// Rusty tower of the old chairlift, 10 m high, its arms along x.
pub fn pylon(k: &mut Kit) {
    k.bar(v(0., -8., 0.), v(0., 10., 0.), 0.4, 0.24, 7, RUST);
    k.block(v(0., 9.9, 0.), v(4.8, 0.3, 0.34), 0., RUST);
    for x in [-2.1, 2.1] {
        k.bar(v(0., 8.6, 0.), v(x * 0.8, 9.8, 0.), 0.07, 0.07, 4, RUST);
        k.block(v(x, 10., 0.), v(0.16, 0.22, 2.), 0., STEEL);
        for z in [-0.75, -0.25, 0.25, 0.75] {
            k.bar(
                v(x - 0.08, 9.96, z),
                v(x + 0.08, 9.96, z),
                0.17,
                0.17,
                7,
                BLACK,
            );
        }
    }
    k.block(v(0., 10.12, 0.), v(4.6, 0.16, 0.42), 0., SNOW);
    for i in 0..16 {
        let y = 0.4 + 0.56 * i as f32;
        k.bar(v(-0.22, y, 0.3), v(0.22, y, 0.3), 0.02, 0.02, 3, STEEL);
    }
}

/// Two seats on a bar. It hangs from its origin, facing z.
pub fn chair(k: &mut Kit) {
    k.bar(v(0., 0.1, 0.), v(0., -0.9, 0.), 0.035, 0.035, 4, STEEL);
    k.bar(v(0., -0.9, 0.), v(0.75, -1.5, -0.1), 0.035, 0.035, 4, STEEL);
    k.bar(
        v(0.75, -1.5, -0.1),
        v(0.75, -2.9, 0.),
        0.035,
        0.035,
        4,
        STEEL,
    );
    k.block(v(0., -2.9, 0.12), v(1.5, 0.07, 0.5), 0., RED);
    k.block(v(0., -2.5, -0.2), v(1.5, 0.6, 0.07), 0., RED);
    k.block(v(0., -2.8, 0.1), v(1.4, 0.16, 0.44), 0., SNOW);
    k.block(v(0., -2.16, -0.2), v(1.45, 0.1, 0.16), 0., SNOW);
    k.bar(
        v(-0.75, -2.9, 0.),
        v(-0.75, -2.3, -0.2),
        0.03,
        0.03,
        4,
        STEEL,
    );
}
/// One that came down, on its side in the snow.
pub fn fallen_chair(k: &mut Kit) {
    chair(k);
    for p in &mut k.mesh.vertices {
        let [x, y, z] = p.position;
        p.position = [y + 2.4, 0.42 + 0.62 * x + 0.2 * z, z - 0.5 * x];
        let [x, y, z] = p.normal;
        p.normal = Vec3::new(y, 0.62 * x + 0.2 * z, z - 0.5 * x)
            .normalize_or(Vec3::Y)
            .to_array();
    }
    k.blob(v(0., 0., 0.), v(0.9, 0.3, 0.8), SNOW, SNOW);
}

/// Slim new tower, 18 m high, its arms along x.
pub fn gondola_tower(k: &mut Kit) {
    k.bar(v(0., -18., 0.), v(0., 17.6, 0.), 0.88, 0.42, 9, PLASTER);
    k.block(v(0., 17.7, 0.), v(7.6, 0.5, 0.7), 0., STEEL);
    for x in [-3.4, 3.4] {
        k.block(v(x, 17.95, 0.), v(0.3, 0.45, 4.4), 0., STEEL);
        for i in 0..6 {
            let z = -1.9 + 0.76 * i as f32;
            k.bar(
                v(x - 0.14, 17.95, z),
                v(x + 0.14, 17.95, z),
                0.3,
                0.3,
                8,
                BLACK,
            );
        }
    }
    k.block(v(0., 18.05, 0.), v(7.4, 0.2, 0.8), 0., SNOW);
    k.block(v(0., 9., 0.), v(1.1, 0.8, 1.1), 0.4, YELLOW);
}

/// Hangs from its origin, 4.4 m high in all. It looks along z.
pub fn cabin(k: &mut Kit) {
    k.bar(v(0., 0.12, 0.), v(0., -1.7, 0.), 0.06, 0.06, 5, BLACK);
    k.block(v(0., -0.02, 0.), v(0.3, 0.3, 0.9), 0., STEEL);
    k.taper(v(0., -4., 0.), v(1.9, 0.9, 2.1), 2.2, 2.5, 0., RED);
    k.taper(v(0., -2.95, 0.), v(2.2, 1.2, 2.5), 1.9, 2.1, 0., GLASS);
    k.taper(v(0., -2.2, 0.), v(2.05, 0.34, 2.3), 1.2, 1.4, 0., RED);
    k.block(v(0., -2., 0.), v(1.2, 0.14, 1.4), 0., SNOW);
    for (x, z) in [(-1.06, -1.2), (1.06, -1.2), (1.06, 1.2), (-1.06, 1.2)] {
        k.bar(
            v(x, -3.55, z),
            v(x * 0.88, -2.35, z * 0.86),
            0.06,
            0.06,
            4,
            RED,
        );
    }
}

/// A chough: wings up, level or down.
pub fn bird(k: &mut Kit, wing: f32) {
    k.bar(v(0., 0., -0.24), v(0., 0.02, 0.2), 0.03, 0.05, 5, BLACK);
    k.bar(v(0., 0.02, 0.2), v(0., 0.03, 0.33), 0.045, 0., 5, YELLOW);
    k.sheet(
        [
            v(-0.03, 0., -0.2),
            v(0.03, 0., -0.2),
            v(0.09, 0., -0.42),
            v(-0.09, 0., -0.42),
        ],
        BLACK,
    );
    for s in [-1., 1.] {
        let elbow = v(0.3 * s, 0.24 * wing, 0.03);
        let tip = v(0.66 * s, 0.24 * wing + 0.12 * wing.abs() * wing, -0.1);
        k.sheet(
            [
                v(0.02 * s, 0.03, 0.13),
                v(0.02 * s, 0.03, -0.12),
                elbow - v(0., 0., 0.18),
                elbow + v(0., 0., 0.12),
            ],
            BLACK,
        );
        k.sheet(
            [elbow + v(0., 0., 0.12), elbow - v(0., 0., 0.18), tip, tip],
            BLACK,
        );
    }
}
