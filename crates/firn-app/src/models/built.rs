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

/// Half way up: Bell House alpine lodge — dressed-stone ground floor, oiled larch
/// timber upper stories, single corbeled stone hearth chimney, recessed shuttered
/// windows, cantilevered timber balcony, grounded sun-deck and handcrafted tables.
pub fn refuge(k: &mut Kit) {
    let size = v(14.5, 3.6, 7.6);
    // Upper oiled larch timber walls with continuous gable UVs.
    k.walls(5.3, size, LARCH_WARM);
    // Deeply rooted dressed-stone ground floor plinth (y = -2.4 .. 2.75).
    k.block(v(0., 0.18, 0.), v(15.0, 5.16, 8.1), 0., STONE_WALL);
    // Alternating cut-stone corner quoins on all four stone plinth corners (above y = 0.06).
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            for row in 0..6 {
                let y = 0.28 + row as f32 * 0.45;
                let (qw, qd) = if row % 2 == 0 { (0.68, 0.44) } else { (0.44, 0.68) };
                k.block(
                    v(sx * (7.56 - qw * 0.5), y, sz * (4.11 - qd * 0.5)),
                    v(qw, 0.40, qd),
                    0.,
                    STONE_QUOIN,
                );
            }
        }
    }
    // Projecting stone/timber water-table belt course between masonry and upper timber.
    k.block(v(0., 2.74, 0.), v(15.32, 0.18, 8.42), 0., STONE_QUOIN);
    k.block(v(0., 2.86, 0.), v(15.22, 0.08, 8.32), 0., TIMBER_WALL);

    // Structural dark-spruce corner posts, intermediate pilasters, and floor-line tie beam.
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            k.block(v(sx * 7.22, 4.08, sz * 3.77), v(0.28, 2.66, 0.28), 0., TIMBER_WALL);
        }
        // Gable-end vertical framing posts dividing the facade into rhythmic bays.
        for sz in [-0.95_f32, 0.95] {
            k.block(v(sx * 7.26, 4.08, sz), v(0.14, 2.52, 0.16), 0., TIMBER_WALL);
        }
    }
    for x in [-4.2_f32, -1.4, 1.4, 4.2] {
        for sz in [-1.0f32, 1.0] {
            k.block(v(x, 4.08, sz * 3.81), v(0.16, 2.52, 0.12), 0., TIMBER_WALL);
        }
    }
    // Horizontal eaves tie-beam wrapping the timber story at y = 5.26.
    k.block(v(0., 5.26, 0.), v(14.82, 0.22, 7.92), 0., TIMBER_WALL);

    // Deep overhanging chalet gable roof in dark alpine slate/wood shakes + thick snow pillow.
    k.roof(5.3, size, 1.35, ROOF_SLATE, 0.58);

    // Exposed dark-timber rafter tails along front & back eaves under the overhang.
    for sz in [-1.0f32, 1.0] {
        for i in 0..13 {
            let rx = -7.8 + 15.6 * i as f32 / 12.;
            k.bar(
                v(rx, 5.24, sz * 3.75),
                v(rx, 4.06, sz * 5.02),
                0.08,
                0.075,
                4,
                TIMBER_WALL,
            );
        }
    }

    // Authentic alpine gable trusswork & projecting carved purlin beams on BOTH gable ends.
    for sx in [-1.0f32, 1.0] {
        let gx = sx * 7.31;
        // Heavy gable collar beam & central king post framing the attic window.
        k.block(v(gx, 7.52, 0.), v(0.22, 0.20, 3.2), 0., TIMBER_WALL);
        k.block(v(gx, 8.20, 0.), v(0.20, 1.35, 0.20), 0., TIMBER_WALL);
        // Angled principal gable braces & diagonal struts under the eaves.
        for sz in [-1.0f32, 1.0] {
            k.bar(
                v(gx, 5.30, sz * 3.72),
                v(gx, 8.82, 0.),
                0.11,
                0.11,
                4,
                TIMBER_WALL,
            );
            k.bar(
                v(gx, 7.52, 0.),
                v(gx, 8.20, sz * 0.95),
                0.08,
                0.08,
                4,
                TIMBER_WALL,
            );
            // Outer rake bargeboard framing the projecting roof gable.
            k.bar(
                v(sx * 8.62, 4.04, sz * 5.10),
                v(sx * 8.62, 8.95, 0.),
                0.10,
                0.10,
                4,
                TIMBER_WALL,
            );
        }
        // Projecting carved timber purlin beams & ridge beam extending out to the gable eaves.
        for (py, pz) in [(8.76, 0.), (7.02, -1.9), (7.02, 1.9), (5.28, -3.72), (5.28, 3.72)] {
            k.block(
                v(sx * 7.95, py, pz),
                v(1.48, 0.22, 0.20),
                0.,
                TIMBER_WALL,
            );
            // Angled timber corbel bracket supporting each projecting purlin.
            k.bar(
                v(sx * 7.26, py - 0.58, pz),
                v(sx * 8.25, py - 0.08, pz),
                0.075,
                0.075,
                4,
                TIMBER_WALL,
            );
        }
    }

    // Single sensible alpine stone hearth chimney aligned with the world smoke plume at (3.8, 11.4, -1.2).
    let (cx, cz) = (3.8_f32, -1.2_f32);
    // Dark metal roof flashing collar where the chimney pierces the shingle slope.
    k.block(v(cx, 8.05, cz), v(1.54, 0.42, 1.54), 0., IRON);
    // Tapered dressed-stone chimney shaft with stone shoulder setback.
    k.block(v(cx, 9.25, cz), v(1.30, 2.35, 1.30), 0., STONE_WALL);
    k.block(v(cx, 10.45, cz), v(1.16, 0.52, 1.16), 0., STONE_WALL);
    // Corbeled projecting stone crown.
    k.block(v(cx, 10.78, cz), v(1.38, 0.18, 1.38), 0., STONE_QUOIN);
    // Four corner flue piers supporting an open-sided alpine slate rain hood.
    for px in [-0.46_f32, 0.46] {
        for pz in [-0.46_f32, 0.46] {
            k.block(v(cx + px, 11.06, cz + pz), v(0.20, 0.44, 0.20), 0., STONE_QUOIN);
        }
    }
    k.taper(v(cx, 11.34, cz), v(1.46, 0.16, 1.46), 0.72, 0.72, 0., ROOF_SLATE);
    k.taper(v(cx, 11.46, cz), v(1.32, 0.12, 1.32), 0.62, 0.62, 0., SNOW);

    // Front (+z) and back (-z) recessed windows, shutters, and grand lodge entry porch.
    for (row, y) in [(0, 1.68), (1, 4.10)] {
        for i in 0..5 {
            let x = -5.6 + 2.8 * i as f32;
            if row == 0 && i == 2 {
                // Paneled alpine timber lodge entry door with transom lite & pitched porch canopy.
                k.block(v(x, 1.30, 4.10), v(1.76, 2.52, 0.18), 0., STONE_QUOIN);
                k.block(v(x, 1.24, 4.12), v(1.42, 2.34, 0.14), 0., TIMBER_WALL);
                // Upper glazed transom pane in the door.
                k.pane(v(x, 1.98, 4.14), 0.88, 0.52, false, WINDOW, TIMBER_WALL);
                // Wrought-iron hinge straps & pull handle.
                for hy in [0.65_f32, 1.45] {
                    k.block(v(x - 0.42, hy, 4.21), v(0.54, 0.06, 0.03), 0., IRON);
                }
                k.block(v(x + 0.48, 1.10, 4.22), v(0.06, 0.26, 0.08), 0., IRON);
                // Twin warm wrought-iron wall sconces flanking the doorway.
                for sx in [-1.18_f32, 1.18] {
                    k.block(v(x + sx, 2.08, 4.22), v(0.10, 0.30, 0.24), 0., IRON);
                    k.block(v(x + sx, 1.94, 4.30), v(0.16, 0.24, 0.16), 0., LAMP);
                    k.taper(v(x + sx, 2.11, 4.30), v(0.24, 0.10, 0.24), 0.06, 0.06, 0., IRON);
                }
                continue;
            }
            let z = if row == 0 { 4.05 } else { 3.80 };
            let frame = if row == 0 { STONE_QUOIN } else { TIMBER_WALL };
            let shutter = if row == 1 { Some(SHUTTER_GREEN) } else { None };
            let front_glass = if row == 1 && i == 4 { GLASS } else { WINDOW };
            let back_glass = if (row + i) % 3 == 0 { GLASS } else { WINDOW };
            k.window_ex(v(x, y, z), 1.16, 1.20, false, front_glass, frame, shutter);
            k.window_ex(v(x, y, -z), 1.08, 1.12, false, back_glass, frame, shutter);
        }
    }

    // Gable ends (x = ±7.50 stone ground floor, x = ±7.25 upper larch story & attic).
    for sx in [-1.0f32, 1.0] {
        for z in [-1.85_f32, 1.85] {
            // Raised ground-floor stone-framed windows (cleanly above uphill snowdrifts).
            k.window_ex(v(sx * 7.50, 1.88, z), 1.12, 1.04, true, WINDOW, STONE_QUOIN, None);
            // Upper-floor shuttered timber windows.
            k.window_ex(
                v(sx * 7.25, 4.18, z),
                1.16,
                1.22,
                true,
                WINDOW,
                TIMBER_WALL,
                Some(SHUTTER_GREEN),
            );
        }
        // Featured twin-pane attic gable window framed cleanly under the collar beam.
        k.window_ex(
            v(sx * 7.25, 6.46, 0.),
            1.52,
            1.14,
            true,
            WINDOW,
            TIMBER_WALL,
            Some(SHUTTER_GREEN),
        );
    }

    // Cantilevered upper front timber balcony with angled knee brackets & slatted balustrade.
    k.block(v(0., 2.98, 4.62), v(13.6, 0.18, 1.62), 0., TIMBER_WALL);
    k.block(v(0., 3.12, 4.68), v(13.3, 0.13, 1.32), 0., SNOW);
    // Projecting floor joists & diagonal brackets anchoring the balcony back to the stone wall.
    for i in 0..7 {
        let bx = -6.2 + 12.4 * i as f32 / 6.;
        k.block(v(bx, 2.86, 4.58), v(0.16, 0.18, 1.72), 0., TIMBER_WALL);
        k.bar(v(bx, 2.04, 4.02), v(bx, 2.82, 5.18), 0.085, 0.085, 4, TIMBER_WALL);
    }
    // Balcony front & side railings with stout newel posts and vertical alpine slats.
    k.block(v(0., 3.96, 5.34), v(13.6, 0.11, 0.14), 0., TIMBER_WALL);
    k.block(v(0., 4.05, 5.34), v(13.4, 0.06, 0.12), 0., SNOW);
    k.block(v(0., 3.22, 5.34), v(13.4, 0.08, 0.08), 0., TIMBER_WALL);
    for i in 0..7 {
        let bx = -6.72 + 13.44 * i as f32 / 6.;
        k.block(v(bx, 3.52, 5.34), v(0.14, 1.06, 0.14), 0., TIMBER_WALL);
    }
    for i in 0..25 {
        let bx = -6.4 + 12.8 * i as f32 / 24.;
        k.block(v(bx, 3.58, 5.34), v(0.10, 0.72, 0.045), 0., LARCH_WARM);
    }
    for sx in [-6.72_f32, 6.72] {
        k.block(v(sx, 3.96, 4.62), v(0.14, 0.11, 1.56), 0., TIMBER_WALL);
        k.block(v(sx, 3.22, 4.62), v(0.08, 0.08, 1.50), 0., TIMBER_WALL);
        for k_s in 0..3 {
            let bz = 4.18 + k_s as f32 * 0.42;
            k.block(v(sx, 3.58, bz), v(0.045, 0.72, 0.10), 0., LARCH_WARM);
        }
    }

    // Grounded alpine sun-deck on a deep dressed-stone mountain terrace retaining plinth
    // (preserves skiable surface at y = 0.23, z = 4.4..10.4, x = ±6.2 and grounds cleanly on steep slopes).
    k.block(v(0., -1.35, 7.35), v(12.3, 2.86, 6.0), 0., STONE_WALL);
    // Proud dressed-stone terrace buttress piers around the perimeter, anchored deep to y = -2.8.
    for i in 0..5 {
        let px = -6.05 + 12.1 * i as f32 / 4.;
        k.block(v(px, -1.35, 10.22), v(0.56, 2.94, 0.46), 0., STONE_QUOIN);
    }
    for sx in [-6.12_f32, 6.12] {
        for pz in [5.4_f32, 7.8] {
            k.block(v(sx, -1.35, pz), v(0.42, 2.94, 0.56), 0., STONE_QUOIN);
        }
    }
    // Timber deck coping & snow cap sitting flush atop the stone terrace (y = 0.08..0.23).
    k.block(v(0., 0.11, 7.35), v(12.56, 0.10, 6.24), 0., TIMBER_WALL);
    k.block(v(0., 0.175, 7.35), v(12.2, 0.11, 5.9), 0., SNOW);

    // Alpine timber front terrace balustrade (z = 10.2) with stout newel posts & corner returns
    // (leaves z = 4.4..8.8 open at both ends and center lane skiable).
    k.block(v(0., 1.15, 10.2), v(12.44, 0.12, 0.16), 0., TIMBER_WALL);
    k.block(v(0., 1.24, 10.2), v(12.30, 0.07, 0.13), 0., SNOW);
    k.block(v(0., 0.68, 10.2), v(12.24, 0.09, 0.09), 0., LARCH_WARM);
    k.block(v(0., 0.30, 10.2), v(12.24, 0.09, 0.09), 0., TIMBER_WALL);
    for i in 0..7 {
        let px = -6.12 + 12.24 * i as f32 / 6.;
        k.block(v(px, 0.66, 10.2), v(0.18, 1.18, 0.18), 0., TIMBER_WALL);
        k.block(v(px, 1.28, 10.2), v(0.22, 0.07, 0.22), 0., STONE_QUOIN);
        k.block(v(px, 1.34, 10.2), v(0.18, 0.06, 0.18), 0., SNOW);
    }
    for i in 0..25 {
        let px = -5.85 + 11.7 * i as f32 / 24.;
        k.block(v(px, 0.72, 10.2), v(0.085, 0.80, 0.05), 0., LARCH_WARM);
    }
    // Short corner return wing railings at outer corners (z = 8.95..10.2) framing the terrace.
    for sx in [-6.12_f32, 6.12] {
        k.block(v(sx, 0.66, 8.98), v(0.18, 1.18, 0.18), 0., TIMBER_WALL);
        k.block(v(sx, 1.28, 8.98), v(0.22, 0.07, 0.22), 0., STONE_QUOIN);
        k.block(v(sx, 1.15, 9.59), v(0.16, 0.12, 1.28), 0., TIMBER_WALL);
        k.block(v(sx, 0.68, 9.59), v(0.09, 0.09, 1.22), 0., LARCH_WARM);
        k.block(v(sx, 0.30, 9.59), v(0.09, 0.09, 1.22), 0., TIMBER_WALL);
    }

    // Handcrafted alpine A-frame timber picnic tables with attached side benches at x = ±3.6, z = 7.8.
    for tx in [-3.6_f32, 3.6] {
        let tz = 7.8_f32;
        // Three-plank thick oiled larch tabletop + gentle snow dusting.
        for pz in [-0.30_f32, 0.0, 0.30] {
            k.block(v(tx, 0.85, tz + pz), v(2.38, 0.085, 0.26), 0., LARCH_WARM);
        }
        k.block(v(tx, 0.92, tz), v(2.26, 0.055, 0.82), 0., SNOW);
        // Heavy A-frame timber trestle legs & lower stretcher anchored cleanly to the deck.
        for lx in [-0.84_f32, 0.84] {
            k.bar(v(tx + lx, 0.15, tz - 0.58), v(tx + lx, 0.83, tz - 0.24), 0.065, 0.065, 4, TIMBER_WALL);
            k.bar(v(tx + lx, 0.15, tz + 0.58), v(tx + lx, 0.83, tz + 0.24), 0.065, 0.065, 4, TIMBER_WALL);
            // Horizontal bench bearer beam across each A-frame.
            k.block(v(tx + lx, 0.44, tz), v(0.11, 0.10, 1.62), 0., TIMBER_WALL);
            // Diagonal under-table stabilizer brace.
            k.bar(v(tx + lx * 0.45, 0.44, tz), v(tx + lx, 0.82, tz), 0.05, 0.05, 4, TIMBER_WALL);
        }
        k.block(v(tx, 0.38, tz), v(1.86, 0.09, 0.10), 0., TIMBER_WALL);
        // Parallel attached alpine timber side benches.
        for bz in [-0.72_f32, 0.72] {
            k.block(v(tx, 0.52, tz + bz), v(2.34, 0.075, 0.34), 0., LARCH_WARM);
            k.block(v(tx, 0.575, tz + bz), v(2.22, 0.04, 0.28), 0., SNOW);
        }
    }

    // Timber ski racks tucked flush against the lodge stone wall (clear of the skiable deck lane).
    for rx in [-2.15_f32, 2.15] {
        for sx in [-0.78_f32, 0.78] {
            k.block(v(rx + sx, 0.78, 4.34), v(0.11, 1.32, 0.11), 0., TIMBER_WALL);
        }
        k.block(v(rx, 1.24, 4.38), v(1.76, 0.09, 0.12), 0., LARCH_WARM);
        k.block(v(rx, 0.34, 4.44), v(1.76, 0.08, 0.24), 0., TIMBER_WALL);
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

/// The Bell House bell: a 24-sided hollow cast bronze alpine bell with inscription
/// mouldings, arched crown canons, counterweighted hardwood headstock, spoked iron
/// ringing wheel, lathed internal cast-iron clapper, and a pitched timber belfry
/// seated on stepped dressed-stone plinths.
pub fn bell(k: &mut Kit) {
    // 1. Stepped dressed-stone plinth pedestals & mortise-and-tenon alpine timber bents.
    for sx in [-1.0f32, 1.0] {
        let x = sx * 1.62;
        // Deeply rooted lower masonry base covering main post & splayed raker footings.
        k.block(v(x, -0.62, 0.), v(1.10, 2.40, 2.48), 0., STONE_WALL);
        // Chamfered dressed-stone cap plinth + snow shoulder cushions.
        k.taper(v(x, 0.72, 0.), v(0.92, 0.36, 2.04), 0.78, 1.88, 0., STONE_QUOIN);
        for sz in [-0.74_f32, 0.74] {
            k.block(v(x, 0.94, sz), v(0.68, 0.08, 0.34), 0., SNOW);
        }
        // Dark wrought-iron post-base shoe anchor.
        k.block(v(x, 1.00, 0.), v(0.34, 0.24, 0.34), 0., IRON);
        // Main heavy oiled larch belfry post.
        k.block(v(x, 2.80, 0.), v(0.28, 3.74, 0.28), 0., TIMBER_WALL);
        // Front & rear battered raker struts with horizontal tie-bar & wrought-iron bolts.
        for sz in [-1.0f32, 1.0] {
            k.bar(
                v(x, 0.86, sz * 0.86),
                v(x, 3.65, sz * 0.14),
                0.095,
                0.09,
                4,
                TIMBER_WALL,
            );
            k.block(v(x, 0.94, sz * 0.86), v(0.24, 0.14, 0.24), 0., IRON);
        }
        k.block(v(x, 1.72, 0.), v(0.18, 0.16, 1.38), 0., TIMBER_WALL);
        // Heavy interior angled knee brace up to the twin head beams + iron gusset plate.
        k.bar(
            v(x - sx * 0.10, 3.45, 0.),
            v(x - sx * 0.82, 4.46, 0.),
            0.095,
            0.095,
            4,
            TIMBER_WALL,
        );
        k.block(v(x - sx * 0.14, 4.42, 0.), v(0.18, 0.34, 0.38), 0., IRON);
    }

    // 2. Twin heavy timber head tie-beams carrying the bell's iron trunnion bearings.
    for sz in [-0.25_f32, 0.25] {
        k.block(v(0., 4.54, sz), v(4.24, 0.28, 0.18), 0., TIMBER_WALL);
    }
    for x in [-1.62_f32, 1.62] {
        k.block(v(x, 4.56, 0.), v(0.34, 0.26, 0.92), 0., TIMBER_WALL);
    }

    // 3. Pitched alpine timber gable belfry roof (ridge at y = 5.64, well clear of 6.3 m test ceiling).
    let roof_size = v(3.96, 0.92, 1.88);
    k.roof(4.68, roof_size, 0.42, ROOF_SLATE, 0.26);
    // Open alpine gable rafters & ridge beam visible underneath the belfry eaves.
    k.block(v(0., 5.54, 0.), v(4.74, 0.18, 0.16), 0., TIMBER_WALL);
    for sx in [-1.0f32, 1.0] {
        let gx = sx * 1.92;
        k.block(v(gx, 4.74, 0.), v(0.16, 0.16, 2.04), 0., TIMBER_WALL);
        k.block(v(gx, 5.14, 0.), v(0.14, 0.78, 0.14), 0., TIMBER_WALL);
        for sz in [-1.0f32, 1.0] {
            k.bar(v(gx, 4.66, sz * 1.12), v(gx, 5.56, 0.), 0.08, 0.08, 4, TIMBER_WALL);
        }
    }
    // Small wrought-iron ridge finial accent.
    k.bar(v(0., 5.78, 0.), v(0., 6.08, 0.), 0.035, 0.012, 6, IRON);

    // 4. Carved hardwood headstock / yoke beam + iron trunnion axle & pillow-block bearings.
    k.taper(v(0., 4.46, 0.), v(1.56, 0.26, 0.34), 1.24, 0.26, 0., LARCH_WARM);
    // Wrought-iron clamping straps around the headstock.
    for x in [-0.36_f32, 0.0, 0.36] {
        k.block(v(x, 4.46, 0.), v(0.065, 0.30, 0.38), 0., IRON);
    }
    // Horizontal steel trunnion axle resting on twin bearing blocks on the head beams.
    k.smooth_bar(
        v(-1.12, 4.46, 0.),
        v(1.12, 4.46, 0.),
        0.048,
        0.048,
        10,
        IRON,
        super::super::mesh::PropMat::Metal,
        [0., 0.],
    );
    for x in [-1.08_f32, 1.08] {
        k.block(v(x, 4.54, 0.), v(0.16, 0.26, 0.64), 0., IRON);
    }

    // 5. Arched cast-bronze crown canons (4 mounting loops) joining bell crown to headstock.
    for i in 0..4 {
        let a = i as f32 * TAU * 0.25 + 0.35;
        let d = v(a.cos(), 0., a.sin());
        k.smooth_bar(
            v(0., 4.18, 0.) + d * 0.26,
            v(0., 4.35, 0.) + d * 0.14,
            0.055,
            0.050,
            7,
            BELL_BRONZE,
            super::super::mesh::PropMat::Metal,
            [0., 0.],
        );
    }
    k.block(v(0., 4.26, 0.), v(0.18, 0.26, 0.18), 0., IRON);

    // 6. High-fidelity 24-segment smooth lathed cast bronze bell (outer profile + raised
    // shoulder/sound-bow casting rings + hollow dark patinated interior cavity).
    const BELL_OUTER: &[(f32, f32, f32)] = &[
        (4.24, 0.04, 0.88),
        (4.21, 0.24, 0.90),
        (4.15, 0.38, 0.92),
        (4.06, 0.44, 0.94),
        // Raised double shoulder inscription bands.
        (4.02, 0.475, 0.98),
        (3.98, 0.455, 0.86),
        (3.93, 0.485, 0.98),
        (3.88, 0.460, 0.88),
        // Graceful concave campanile waist.
        (3.72, 0.485, 0.92),
        (3.52, 0.535, 0.94),
        (3.32, 0.615, 0.95),
        (3.15, 0.725, 0.96),
        (2.98, 0.845, 0.97),
        // Raised sound-bow casting beads.
        (2.92, 0.905, 1.00),
        (2.88, 0.890, 0.86),
        (2.84, 0.935, 1.00),
        // Flared lip & thick rim bottom returning inward.
        (2.77, 0.965, 0.98),
        (2.73, 0.945, 0.82),
        (2.73, 0.855, 0.65),
    ];
    k.lathe(
        Vec3::ZERO,
        BELL_OUTER,
        24,
        BELL_BRONZE,
        super::super::mesh::PropMat::Metal,
        false,
    );
    const BELL_INNER: &[(f32, f32, f32)] = &[
        (4.12, 0.04, 0.32),
        (4.06, 0.31, 0.34),
        (3.86, 0.37, 0.36),
        (3.48, 0.44, 0.42),
        (3.12, 0.62, 0.50),
        (2.88, 0.78, 0.58),
        (2.73, 0.855, 0.65),
    ];
    k.lathe(
        Vec3::ZERO,
        BELL_INNER,
        24,
        BELL_DARK,
        super::super::mesh::PropMat::Metal,
        true,
    );

    // 7. Smooth lathed cast-iron internal clapper aligned to the sound-bow strike line.
    const CLAPPER: &[(f32, f32, f32)] = &[
        (4.06, 0.032, 0.45),
        (3.12, 0.034, 0.60),
        (3.02, 0.072, 0.78),
        (2.92, 0.132, 0.92),
        (2.84, 0.145, 0.95),
        (2.75, 0.115, 0.86),
        (2.68, 0.056, 0.76),
        (2.54, 0.032, 0.78),
        (2.47, 0.058, 0.84),
        (2.43, 0.020, 0.70),
    ];
    k.lathe(
        Vec3::ZERO,
        CLAPPER,
        12,
        IRON,
        super::super::mesh::PropMat::Metal,
        false,
    );

    // 8. Spoked cast-iron ringing wheel mounted on the right headstock trunnion + natural hemp pull rope.
    let wx = 0.88_f32;
    let wy = 4.46_f32;
    let wr = 0.62_f32;
    let wheel_segs = 16usize;
    for i in 0..wheel_segs {
        let a0 = i as f32 * TAU / wheel_segs as f32;
        let a1 = (i + 1) as f32 * TAU / wheel_segs as f32;
        let p0 = v(wx, wy + a0.sin() * wr, a0.cos() * wr);
        let p1 = v(wx, wy + a1.sin() * wr, a1.cos() * wr);
        k.bar(p0, p1, 0.034, 0.034, 5, IRON);
    }
    for i in 0..6 {
        let a = i as f32 * TAU / 6.;
        k.bar(
            v(wx, wy, 0.),
            v(wx, wy + a.sin() * wr, a.cos() * wr),
            0.022,
            0.022,
            4,
            TIMBER_WALL,
        );
    }
    // Natural braided hemp ringing rope descending from the wheel rim & clapper lanyard.
    k.smooth_bar(
        v(wx, wy - wr * 0.15, wr),
        v(wx * 0.88, 1.25, wr * 0.65),
        0.022,
        0.024,
        6,
        HEMP,
        super::super::mesh::PropMat::Timber,
        [0., 0.],
    );
    // Wrapped handle knot at bottom of the pull rope.
    k.smooth_bar(
        v(wx * 0.88, 1.25, wr * 0.65),
        v(wx * 0.86, 0.96, wr * 0.60),
        0.040,
        0.032,
        6,
        SHUTTER_RED,
        super::super::mesh::PropMat::Timber,
        [0., 0.],
    );
    // Subtle central hemp lanyard under the clapper matching the contact marker.
    k.smooth_bar(
        v(0., 2.45, 0.),
        v(0.08, 0.95, 0.),
        0.018,
        0.020,
        5,
        HEMP,
        super::super::mesh::PropMat::Timber,
        [0., 0.],
    );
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
