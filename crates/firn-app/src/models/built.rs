//! What people have put on the mountain, in metres. Fronts look along +z, ridges
//! and ropes run along x unless it says otherwise.
use super::kit::*;
use glam::Vec3;
use std::f32::consts::TAU;

const DOOR: Colour = [0.35, 0.02, 0.012, 0.];

/// One room of stone and timber with a single stone hearth chimney, shuttered
/// recessed windows, projecting purlins and a mountain flag.
pub fn hut(k: &mut Kit, rime: bool) {
    let (stone, wood, frame, tile, shutter) = if rime {
        let frost = [0.62, 0.72, 0.85, 1.];
        (frost, frost, frost, SNOW, None)
    } else {
        (
            STONE_WALL,
            LARCH_WARM,
            TIMBER_WALL,
            ROOF_SLATE,
            Some(SHUTTER_RED),
        )
    };
    let size = v(6.6, 1.9, 4.4);
    k.walls(2.5, size, wood);
    // Deeply grounded stone foundation base (y = -1.6 .. 1.05).
    k.block(v(0., -0.28, 0.), v(6.95, 2.66, 4.75), 0., stone);
    k.block(
        v(0., 1.08, 0.),
        v(7.06, 0.12, 4.86),
        0.,
        if rime { stone } else { STONE_QUOIN },
    );
    // Corner timber posts & projecting gable purlins.
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            k.block(
                v(sx * 3.28, 1.82, sz * 2.18),
                v(0.22, 1.54, 0.22),
                0.,
                frame,
            );
        }
        for (py, pz) in [(4.28, 0.), (3.32, -1.1), (3.32, 1.1)] {
            k.block(v(sx * 3.62, py, pz), v(0.90, 0.16, 0.16), 0., frame);
        }
    }
    k.roof(2.5, size, 0.72, tile, if rime { 0.7 } else { 0.5 });
    k.chimney(1.9, -0.9, 3.6, 5.35, 0.78, stone);
    for x in [-2.05, 2.05] {
        k.window_ex(v(x, 1.78, 2.20), 0.96, 0.90, false, WINDOW, frame, shutter);
        k.window_ex(v(x, 1.78, -2.20), 0.90, 0.82, false, WINDOW, frame, shutter);
    }
    // Paneled timber entry door with iron hinges & small transom lite.
    k.block(v(0., 1.24, 2.26), v(1.18, 2.34, 0.16), 0., frame);
    k.block(v(0., 1.20, 2.30), v(0.96, 2.18, 0.12), 0., DOOR);
    for hy in [0.65_f32, 1.55] {
        k.block(v(-0.24, hy, 2.37), v(0.42, 0.05, 0.03), 0., IRON);
    }
    for x in [-3.30, 3.30] {
        k.window_ex(v(x, 2.58, 0.), 0.82, 0.78, true, WINDOW, frame, shutter);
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
                let (qw, qd) = if row % 2 == 0 {
                    (0.68, 0.44)
                } else {
                    (0.44, 0.68)
                };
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
            k.block(
                v(sx * 7.22, 4.08, sz * 3.77),
                v(0.28, 2.66, 0.28),
                0.,
                TIMBER_WALL,
            );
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
        for (py, pz) in [
            (8.76, 0.),
            (7.02, -1.9),
            (7.02, 1.9),
            (5.28, -3.72),
            (5.28, 3.72),
        ] {
            k.block(v(sx * 7.95, py, pz), v(1.48, 0.22, 0.20), 0., TIMBER_WALL);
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
    k.chimney(3.8, -1.2, 8.0, 11.4, 1.30, STONE_WALL);

    // Front (+z) and back (-z) recessed windows, shutters, and grand lodge entry porch.
    let frame = TIMBER_WALL;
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
                    k.taper(
                        v(x + sx, 2.11, 4.30),
                        v(0.24, 0.10, 0.24),
                        0.06,
                        0.06,
                        0.,
                        IRON,
                    );
                }
                continue;
            }
            let z = if row == 0 { 4.05 } else { 3.80 };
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
            // Raised ground-floor timber windows (cleanly above uphill snowdrifts).
            k.window_ex(v(sx * 7.50, 2.04, z), 1.08, 0.88, true, WINDOW, frame, None);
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
        // Upper gable queen posts framing the attic window & shutters.
        for qz in [-1.72_f32, 1.72] {
            k.block(v(sx * 7.28, 6.26, qz), v(0.14, 1.92, 0.16), 0., TIMBER_WALL);
        }
        // Featured twin-pane attic gable window + cedar sill flowerbox rail.
        k.window_ex(
            v(sx * 7.25, 6.48, 0.),
            1.52,
            1.14,
            true,
            WINDOW,
            TIMBER_WALL,
            Some(SHUTTER_GREEN),
        );
        // Projecting carved timber flowerbox below the attic window sill.
        k.block(v(sx * 7.54, 5.66, 0.), v(0.32, 0.22, 1.76), 0., TIMBER_WALL);
        k.block(v(sx * 7.56, 5.79, 0.), v(0.26, 0.08, 1.66), 0., SNOW);
    }

    terrace(k);
}

pub(super) fn terrace(k: &mut Kit) {
    // Cantilevered upper front timber balcony with angled knee brackets & slatted balustrade.
    k.block(v(0., 2.98, 4.62), v(13.6, 0.18, 1.62), 0., TIMBER_WALL);
    k.block(v(0., 3.12, 4.68), v(13.3, 0.13, 1.32), 0., SNOW);
    // Projecting floor joists & diagonal brackets anchoring the balcony back to the stone wall.
    for i in 0..7 {
        let bx = -6.2 + 12.4 * i as f32 / 6.;
        k.block(v(bx, 2.86, 4.58), v(0.16, 0.18, 1.72), 0., TIMBER_WALL);
        k.bar(
            v(bx, 2.04, 4.02),
            v(bx, 2.82, 5.18),
            0.085,
            0.085,
            4,
            TIMBER_WALL,
        );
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
    // Keep a snow cap above the coping where coarse terrain cuts through
    // the edge. Leave 3 cm below the skiable snow so the two faces never
    // compete across the flat deck.
    k.block(v(0., 0.11, 7.35), v(12.56, 0.10, 6.24), 0., TIMBER_WALL);
    k.block(v(0., 0.16, 7.35), v(12.2, 0.08, 5.9), 0., SNOW);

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
        k.block(v(sx, 1.34, 8.98), v(0.18, 0.06, 0.18), 0., SNOW);
        k.block(v(sx, 1.15, 9.59), v(0.16, 0.12, 1.28), 0., TIMBER_WALL);
        k.block(v(sx, 1.24, 9.59), v(0.13, 0.07, 1.18), 0., SNOW);
        k.block(v(sx, 0.68, 9.59), v(0.09, 0.09, 1.22), 0., LARCH_WARM);
        k.block(v(sx, 0.30, 9.59), v(0.09, 0.09, 1.22), 0., TIMBER_WALL);
        for rz in [9.26_f32, 9.59, 9.92] {
            k.block(v(sx, 0.72, rz), v(0.05, 0.80, 0.085), 0., LARCH_WARM);
        }
    }

    // Handcrafted alpine A-frame timber picnic tables with attached side benches at x = ±3.6, z = 7.8.
    for tx in [-3.6_f32, 3.6] {
        let tz = 7.8_f32;
        // Three-plank thick oiled larch tabletop framed by dark timber end cleats (kept clear
        // of full snow cover so warm wood planks read unmistakably against the snow deck).
        for pz in [-0.30_f32, 0.0, 0.30] {
            k.block(v(tx, 0.86, tz + pz), v(2.40, 0.095, 0.27), 0., LARCH_WARM);
        }
        for ex in [-1.14_f32, 1.14] {
            k.block(v(tx + ex, 0.83, tz), v(0.10, 0.11, 0.90), 0., TIMBER_WALL);
        }
        // Taper the drift into the planks, with a longer tail on one table.
        let spread = if tx < 0. { 1. } else { 0.74 };
        let drift = [
            v(0.43, 0.07, 0.23),
            v(0., 0., 0.14),
            v(0.04, 0., 0.37),
            v(0.30, 0., 0.55),
            v(0.56, 0., 0.50),
            v(0.69, 0., 0.39),
            v(1.24, 0., 0.27),
            v(1.39, 0., 0.13),
            v(0.90, 0., 0.03),
            v(0.21, 0., 0.),
        ]
        .map(|p| v(tx - 1.12, 0.9, tz - 0.41) + p * spread);
        let fan = std::array::from_fn::<_, 9, _>(|i| [0, i + 1, (i + 1) % 9 + 1]);
        k.snow(&drift, &fan, |i| i != 0);
        // Heavy A-frame timber trestle legs & lower stretcher anchored cleanly to the deck.
        for lx in [-0.84_f32, 0.84] {
            k.bar(
                v(tx + lx, 0.15, tz - 0.60),
                v(tx + lx, 0.84, tz - 0.26),
                0.068,
                0.068,
                4,
                TIMBER_WALL,
            );
            k.bar(
                v(tx + lx, 0.15, tz + 0.60),
                v(tx + lx, 0.84, tz + 0.26),
                0.068,
                0.068,
                4,
                TIMBER_WALL,
            );
            // Horizontal bench bearer beam across each A-frame.
            k.block(v(tx + lx, 0.44, tz), v(0.12, 0.11, 1.66), 0., TIMBER_WALL);
            // Diagonal under-table stabilizer brace.
            k.bar(
                v(tx + lx * 0.45, 0.44, tz),
                v(tx + lx, 0.82, tz),
                0.055,
                0.055,
                4,
                TIMBER_WALL,
            );
        }
        k.block(v(tx, 0.38, tz), v(1.88, 0.10, 0.11), 0., TIMBER_WALL);
        // Parallel attached alpine timber side benches (warm wood fully legible against snow).
        for bz in [-0.74_f32, 0.74] {
            k.block(v(tx, 0.53, tz + bz), v(2.38, 0.085, 0.35), 0., LARCH_WARM);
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

/// Dark weathered alpine hay barn seated on stone mushroom piers.
pub fn barn(k: &mut Kit) {
    let size = v(5.4, 1.6, 4.);
    for (x, z) in [(-2.2, -1.5), (2.2, -1.5), (-2.2, 1.5), (2.2, 1.5)] {
        k.bar(v(x, -1.8, z), v(x, 0.42, z), 0.24, 0.28, 6, STONE_WALL);
        k.block(v(x, 0.48, z), v(0.68, 0.12, 0.68), 0., STONE_QUOIN);
    }
    k.walls(2.6, size, TIMBER_WALL);
    k.roof(2.6, size, 0.78, ROOF_SLATE, 0.55);
    // Heavy crossed log corner framing & projecting gable purlins.
    for (x, z) in [(-2.7, -2.), (2.7, -2.), (-2.7, 2.), (2.7, 2.)] {
        k.block(v(x, 1.52, z), v(0.32, 2.36, 0.32), 0., LARCH_WARM);
    }
    for sx in [-1.0f32, 1.0] {
        for (py, pz) in [(4.06, 0.), (3.26, -1.05), (3.26, 1.05)] {
            k.block(v(sx * 3.04, py, pz), v(0.88, 0.16, 0.16), 0., TIMBER_WALL);
        }
    }
    // Framed double timber loft doors with wrought-iron strap hinges.
    k.block(v(0., 1.46, 2.04), v(1.66, 1.84, 0.12), 0., TIMBER_WALL);
    k.block(v(0., 1.46, 2.08), v(1.42, 1.64, 0.08), 0., LARCH_WARM);
    k.block(v(0., 1.46, 2.13), v(0.05, 1.62, 0.03), 0., TIMBER_WALL);
    for sx in [-0.46_f32, 0.46] {
        for hy in [1.02_f32, 1.86] {
            k.block(v(sx, hy, 2.14), v(0.46, 0.055, 0.03), 0., IRON);
        }
    }
}

/// Village alpine chalet: dressed-stone base, plastered ground floor, oiled timber
/// upper story, single corbeled stone chimney, shuttered recessed windows & balcony.
pub fn chalet(k: &mut Kit, tint: Colour) {
    let wood = if tint == TIMBER {
        TIMBER_WALL
    } else {
        LARCH_WARM
    };
    let trim = TIMBER_WALL;
    let shutter = if tint == TIMBER {
        Some(SHUTTER_RED)
    } else {
        Some(SHUTTER_GREEN)
    };
    let size = v(9.2, 3.1, 7.6);
    k.walls(4.9, size, wood);
    // Deeply grounded alpine stone foundation base + crisp plastered ground floor.
    k.block(v(0., -0.95, 0.), v(9.64, 2.30, 8.04), 0., STONE_WALL);
    k.block(v(0., 1.32, 0.), v(9.52, 2.40, 7.92), 0., PLASTER);
    k.block(v(0., 2.54, 0.), v(9.72, 0.14, 8.12), 0., trim);
    // Upper corner posts & gable eaves tie beam.
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            k.block(v(sx * 4.58, 3.74, sz * 3.78), v(0.24, 2.38, 0.24), 0., trim);
        }
        for (py, pz) in [
            (7.84, 0.),
            (6.36, -1.85),
            (6.36, 1.85),
            (4.88, -3.72),
            (4.88, 3.72),
        ] {
            k.block(v(sx * 5.20, py, pz), v(1.36, 0.18, 0.18), 0., trim);
        }
        k.block(v(sx * 4.64, 6.62, 0.), v(0.16, 0.16, 2.8), 0., trim);
        k.block(v(sx * 4.64, 7.28, 0.), v(0.16, 1.24, 0.16), 0., trim);
    }
    k.block(v(0., 4.86, 0.), v(9.48, 0.18, 7.88), 0., trim);
    k.roof(4.9, size, 1.25, ROOF_SLATE, 0.6);
    k.chimney(2.6, -1.0, 7.1, 9.0, 0.92, STONE_WALL);

    // Front timber balcony on cantilevered brackets with slatted balustrade (z = 4.95).
    k.block(v(0., 2.65, 4.44), v(9.1, 0.16, 1.28), 0., trim);
    k.block(v(0., 2.76, 4.48), v(8.9, 0.10, 1.06), 0., SNOW);
    for i in 0..5 {
        let bx = -4.0 + 8.0 * i as f32 / 4.;
        k.bar(v(bx, 1.98, 3.96), v(bx, 2.58, 4.92), 0.07, 0.07, 4, trim);
        k.block(v(bx, 3.12, 4.96), v(0.12, 0.92, 0.12), 0., trim);
    }
    k.block(v(0., 3.52, 4.96), v(9.12, 0.10, 0.12), 0., trim);
    k.block(v(0., 3.59, 4.96), v(8.96, 0.05, 0.10), 0., SNOW);
    k.block(v(0., 2.88, 4.96), v(8.96, 0.07, 0.07), 0., trim);
    for i in 0..17 {
        let bx = -4.25 + 8.5 * i as f32 / 16.;
        k.block(v(bx, 3.18, 4.96), v(0.085, 0.62, 0.045), 0., LARCH_WARM);
    }
    for sx in [-4.50_f32, 4.50] {
        k.block(v(sx, 3.52, 4.44), v(0.12, 0.10, 1.18), 0., trim);
        k.block(v(sx, 2.88, 4.44), v(0.07, 0.07, 1.12), 0., trim);
    }

    for y in [1.42, 3.82] {
        for (i, x) in [-3., 0., 3.].into_iter().enumerate() {
            let lit = (i + usize::from(y > 2.)) % 3 != 1;
            let glass = if lit { WINDOW } else { GLASS };
            let wz = if y > 2. { 3.80 } else { 3.96 };
            let sh = if y > 2. { shutter } else { None };
            for s in [-1.0f32, 1.0] {
                k.window_ex(v(x, y, wz * s), 1.04, 1.12, false, glass, trim, sh);
            }
        }
        let wx = if y > 2. { 4.60 } else { 4.76 };
        let sh = if y > 2. { shutter } else { None };
        for s in [-1.0f32, 1.0] {
            k.window_ex(v(wx * s, y, 0.6), 1.04, 1.12, true, WINDOW, trim, sh);
        }
    }
    // Attic gable window cleanly tucked beneath the collar beam.
    for s in [-1.0f32, 1.0] {
        k.window_ex(
            v(4.60 * s, 5.76, 0.),
            1.04,
            0.92,
            true,
            WINDOW,
            trim,
            shutter,
        );
    }
}

/// Alpine parish church: stone plinth, plastered nave, slender timber-shingle spire.
pub fn church(k: &mut Kit) {
    let size = v(11.5, 4.4, 6.4);
    k.walls(5.4, size, PLASTER);
    k.block(v(0., -0.75, 0.), v(11.9, 2.3, 6.8), 0., STONE_WALL);
    k.block(v(0., 0.44, 0.), v(12.06, 0.14, 6.96), 0., STONE_QUOIN);
    k.roof(5.4, size, 0.72, ROOF_SLATE, 0.6);
    // Stone plinth, cornice and timber-shingle spire.
    k.block(v(-7., -0.75, 0.), v(4.56, 2.5, 4.56), 0., STONE_WALL);
    k.block(v(-7., 6.8, 0.), v(4.2, 12.8, 4.2), 0., PLASTER);
    k.block(v(-7., 13.38, 0.), v(4.68, 0.36, 4.68), 0., TIMBER_WALL);
    k.bar(v(-7., 13.5, 0.), v(-7., 21.5, 0.), 3., 0., 4, ROOF_SLATE);
    k.bar(v(-7.05, 17.6, 0.05), v(-7., 21.8, 0.), 1.5, 0., 4, SNOW);
    k.bar(v(-7., 21.4, 0.), v(-7., 23.2, 0.), 0.07, 0.05, 4, GILT);
    k.block(v(-7., 22.6, 0.), v(0.9, 0.1, 0.1), 0., GILT);
    for z in [-2.12, 2.12] {
        k.pane(v(-7., 11.4, z), 1.3, 2., false, BLACK, STONE_QUOIN);
        k.block(v(-7., 8.9, z), v(1.7, 1.7, 0.12), 0.785, GILT);
        for x in [-2.4, 0.6, 3.6] {
            k.pane(
                v(x, 2.9, z.signum() * 3.20),
                0.92,
                2.4,
                false,
                WINDOW,
                STONE_QUOIN,
            );
        }
    }
    for x in [-9.12, -4.88] {
        k.pane(v(x, 11.4, 0.), 1.3, 2., true, BLACK, STONE_QUOIN);
    }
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
        let (top, end) = (v(0., 23., 0.) + d * 0.4, d * 12. - v(0., 1.5, 0.));
        // A joint just over the foot, as the part below it goes down with the slope.
        let joint = top.lerp(end, (top.y - 0.05) / (top.y - end.y));
        k.bar(top, joint, 0.022, 0.022, 3, STEEL);
        k.bar(joint, end, 0.022, 0.022, 3, STEEL);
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
    // Fluorescent paint still takes the light and fog of the slope.
    // The glossy sleeve keeps its yellow in shade, with black on both
    // sides so the band reads against snow as well as trees.
    const SHAFT: Colour = [2., 0.144, 0.004, 0.];
    const TAPE: Colour = [2.05, 1.77, 0.024, 2.2];
    // The shader bends vertices along a circular arc. Give it a ring at
    // the snow and share rings across the sleeve so the tape cannot float.
    let mut low = -0.5;
    for (high, paint) in [
        (0., SHAFT),
        (0.45, SHAFT),
        (0.9, SHAFT),
        (1.3, SHAFT),
        (1.46, BLACK),
        (1.76, TAPE),
        (1.9, BLACK),
    ] {
        let mid = Vec3::Y * (0.5 * (low + high));
        let rim = |i: usize, y| {
            let (s, c) = (TAU * (i % 5) as f32 / 5.).sin_cos();
            v(c * 0.035, y, s * 0.035)
        };
        for i in 0..5 {
            let [a, b] = [i, i + 1].map(|j| rim(j, low));
            let [c, d] = [i, i + 1].map(|j| rim(j, high));
            k.quad(mid, [a, b, d, c], paint);
            if low < 0. {
                k.face(mid, [a, b, Vec3::Y * low], paint);
            }
            if high == 1.9 {
                k.face(mid, [c, d, Vec3::Y * high], paint);
            }
        }
        low = high;
    }
}

#[test]
fn piste_marker_has_a_clear_band_within_its_contact() {
    use crate::mesh::PropMat;

    let mut k = Kit::new(0);
    pole(&mut k);
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for vertex in &k.mesh.vertices {
        let [x, y, z] = vertex.position;
        // Match the flexible marker in scenery/contact.rs.
        assert!(x.hypot(z) <= 0.035_001 && y <= 1.9);
        if vertex.color[1] > 0.5 {
            assert_eq!(vertex.meta[2], PropMat::Plain as u8 as f32);
            assert!(vertex.color[3] >= 2.);
            low = low.min(y);
            high = high.max(y);
        }
    }
    assert!(high - low >= 0.28);
    for face in k.mesh.indices.as_chunks::<3>().0 {
        let y = face.map(|i| k.mesh.vertices[i as usize].position[1]);
        for a in y {
            for b in y {
                assert!(b - a <= 0.5 && !(a < 0. && b > 0.), "rigid span {a}..{b}");
            }
        }
    }
}

/// A slim mast with a dark pad in drifted snow. Two pairs of flat lamps at its top
/// lean out over either side.
pub fn floodlight(k: &mut Kit) {
    // The wide lens bends long faces differently from short ones. Join
    // the straps and mast to the pad so none can project through it.
    let ring = |y, radius: f32| -> [Vec3; 10] {
        std::array::from_fn(|i| {
            let (s, c) = ((i as f32 + 0.5) * TAU / 10.).sin_cos();
            v(c * radius, y, s * radius)
        })
    };
    let mut low = ring(-0.30, 0.25);
    for (height, radius, paint) in [
        (0., 0.25, BLACK),
        (0.78, 0.25, BLACK),
        (1.56, 0.25, BLACK),
        (1.66, 0.25, ORANGE),
        (1.76, 0.25, BLACK),
        (1.86, 0.25, ORANGE),
        (1.94, 0.25, BLACK),
        (1.99, 0.20, BLACK),
        (2.00, 0.150, BLACK),
        (3.80, 0.130, STEEL),
        (5.60, 0.110, STEEL),
        (7.40, 0.090, STEEL),
        (9.22, 0.070, STEEL),
    ] {
        let high = ring(height, radius);
        let mid = Vec3::Y * (0.5 * (low[0].y + height));
        for i in 0..low.len() {
            let j = (i + 1) % low.len();
            k.quad(mid, [low[i], low[j], high[j], high[i]], paint);
            if low[0].y < 0. {
                k.face(mid, [low[i], low[j], Vec3::Y * low[0].y], paint);
            }
            if height == 9.22 {
                k.face(mid, [high[i], high[j], Vec3::Y * height], paint);
            }
        }
        low = high;
    }
    // Wind packs snow around the foot, more of it on one side.
    let (foot, rim) = (ring(0.16, 0.25), ring(0., 0.52));
    for i in 0..foot.len() {
        let j = (i + 1) % foot.len();
        let drift = |p: Vec3| p + v(0.1, 0., 0.06);
        let (a, b) = (drift(rim[i]), drift(rim[j]));
        k.quad(Vec3::NEG_Y, [a, b, foot[j], foot[i]], SNOW);
        k.quad(
            Vec3::NEG_Y * 0.15,
            [a, b, b - Vec3::Y * 0.3, a - Vec3::Y * 0.3],
            SNOW,
        );
    }
    k.block(v(0., 3.05, -0.19), v(0.24, 0.46, 0.16), 0., STEEL);
    k.block(v(0., 9.15, 0.), v(2.74, 0.09, 0.11), 0., STEEL);
    let glass = [1., 0.85, 0.62, -4.];
    for side in [-1., 1.] {
        let x = side * 0.89;
        k.bar(v(0., 8.45, 0.), v(x * 0.72, 9.13, 0.), 0.03, 0.03, 5, STEEL);
        k.block(v(x, 9.36, 0.), v(0.07, 0.36, 0.05), 0., STEEL);
        for face in [-1., 1.] {
            // Out of the lamp, along its width and up its back.
            let out = v(0., -0.42, 0.907 * face);
            let up = v(0., 0.907, 0.42 * face);
            let mid = v(x, 9.60, 0.17 * face);
            let mut slab = |mid: Vec3, half: Vec3, paint| {
                let at = |a: f32, b: f32, c: f32| {
                    mid + Vec3::X * (a * half.x) + up * (b * half.y) + out * (c * half.z)
                };
                for s in [-1., 1.] {
                    for quad in [
                        [
                            at(-1., -1., s),
                            at(1., -1., s),
                            at(1., 1., s),
                            at(-1., 1., s),
                        ],
                        [
                            at(-1., s, -1.),
                            at(1., s, -1.),
                            at(1., s, 1.),
                            at(-1., s, 1.),
                        ],
                        [
                            at(s, -1., -1.),
                            at(s, 1., -1.),
                            at(s, 1., 1.),
                            at(s, -1., 1.),
                        ],
                    ] {
                        k.quad(mid, quad, paint);
                    }
                }
            };
            slab(mid, v(0.46, 0.27, 0.035), BLACK);
            for half in [-1., 1.] {
                let pane = mid + Vec3::X * (0.225 * half) + out * 0.036;
                slab(pane, v(0.195, 0.225, 0.006), glass);
            }
            slab(mid + up * 0.285 + out * 0.03, v(0.48, 0.02, 0.085), SNOW);
        }
    }
}

#[test]
fn floodlight_padding_and_straps_share_one_surface() {
    let mut k = Kit::new(0);
    floodlight(&mut k);
    // A horizontal cut through the pad should see exactly one paint.
    // With the curved camera, buried walls can show through an outer strap.
    for (height, paint) in [
        (0.5, BLACK),
        (1.2, BLACK),
        (1.6, ORANGE),
        (1.7, BLACK),
        (1.8, ORANGE),
    ] {
        let mut crossing = 0;
        for face in k.mesh.indices.as_chunks::<3>().0 {
            let vertices = face.map(|i| &k.mesh.vertices[i as usize]);
            let y = vertices.map(|v| v.position[1]);
            if y.iter().any(|&h| h < height) && y.iter().any(|&h| h > height) {
                for vertex in vertices {
                    let [x, _, z] = vertex.position;
                    assert_eq!(vertex.color, paint, "at {height} m");
                    assert!(x.hypot(z) <= 0.260_001);
                }
                crossing += 1;
            }
        }
        assert!(crossing > 0);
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
            PAPER_LAMP,
        );
    }
    k.bar(v(0.55, 2.04, 0.), v(0.55, 2.18, 0.), 0.1, 0.1, 8, BLACK);
    k.bar(v(0.55, 1.52, 0.), v(0.55, 1.2, 0.), 0.02, 0.03, 4, RED);
    k.blob(v(0.55, 2.2, 0.), v(0.14, 0.06, 0.14), SNOW, SNOW);
}

/// Alpine lift terminal: steel-and-timber canopy over the bullwheel with grounded
/// platform and timber operator cabin. The rope leaves along +z.
pub fn station(k: &mut Kit) {
    // Shelter the bullwheel between the two cabin lanes. Keep the eaves
    // clear of the hangers as the cable rises away from the platform.
    let post = firn_world::scenery::STATION_POST as f32;
    for (x, z) in [(-post, -2.6), (post, -2.6), (-post, 2.6), (post, 2.6)] {
        k.block(v(x, 0.36, z), v(0.62, 0.56, 0.62), 0., STONE_QUOIN);
        k.block(v(x, 2.5, z), v(0.34, 6.0, 0.34), 0., STEEL);
        // Only the piers extend down to the low side of the bank.
        k.taper(v(x, -0.6, z), v(0.66, 1.5, 1.1), 0.58, 0.72, 0., STEEL);
        // High corner knee braces (above 4.3 m so skiers glide cleanly underneath).
        k.bar(v(x, 4.35, z), v(x * 0.65, 5.30, z), 0.08, 0.08, 4, IRON);
        k.bar(v(x, 4.35, z), v(x, 5.30, z * 0.65), 0.08, 0.08, 4, IRON);
    }
    // Overhead steel-and-timber fascia ring beams carrying the shed roof.
    for x in [-post, post] {
        k.block(v(x, 5.34, 0.), v(0.24, 0.28, 5.8), 0., TIMBER_WALL);
        // The rope runs into a guide on the back of the drive, behind
        // even the last cabin. Leave the full height open in front.
        let z = -firn_world::scenery::STATION_LEAD as f32;
        let side = x.signum();
        k.block(v(x, 5.09, z), v(0.22, 0.56, 0.42), 0., IRON);
        k.block(v(side * 2.55, 4.63, z), v(2.32, 0.64, 0.64), 0., STEEL);
        k.block(v(side * 2.55, 4.94, z), v(2.36, 0.09, 0.68), 0., IRON);
        let entry = v(side * 3.4, 4.6, z);
        k.bar(entry, entry + Vec3::Z * 0.42, 0.24, 0.16, 8, BLACK);
    }
    for z in [-2.6_f32, 2.6] {
        k.block(v(0., 5.34, z), v(3.8, 0.28, 0.24), 0., TIMBER_WALL);
    }
    let before = k.mesh.vertices.len();
    k.roof(5.4, v(6.4, 1.15, 2. * post), 0.24, ROOF_SLATE, 0.52);
    // The ridge runs along the rope.
    for p in &mut k.mesh.vertices[before..] {
        let [x, y, z] = p.position;
        p.position = [-z, y, x];
        let [x, y, z] = p.normal;
        p.normal = [-z, y, x];
    }
    // Detailed bullwheel with cast rim, center drive hub, and 6 spokes.
    k.bar(v(0., 4.50, 0.), v(0., 4.76, 0.), 2.05, 2.05, 16, RUST);
    k.bar(v(0., 4.44, 0.), v(0., 5.40, 0.), 0.32, 0.32, 10, IRON);
    for i in 0..6 {
        let a = i as f32 * TAU / 6.;
        k.bar(
            v(0., 4.62, 0.),
            v(a.cos() * 1.98, 4.62, a.sin() * 1.98),
            0.055,
            0.055,
            4,
            IRON,
        );
    }
    // Level with the cabin sills, leaving the ski approach down the
    // middle on snow. Keep each slab above zero so it stays rigid.
    for x in [-1.78, 1.78] {
        k.block(v(x, 0.09, 0.), v(0.80, 0.17, 6.7), 0., STEEL);
        k.block(v(x, 0.14, 0.), v(0.84, 0.12, 6.84), 0., STONE_QUOIN);
        k.block(v(x, 0.23, 0.), v(0.80, 0.14, 6.4), 0., SNOW);
    }
    for (mid, size) in firn_world::scenery::station_rails() {
        let colour = if size.y > size.z { IRON } else { RUST };
        k.block(mid.as_vec3(), size.as_vec3(), 0., colour);
    }
    // Snow stops short of the sill. Dark treads and a painted edge
    // run right out to the cabin, leaving the middle lane on snow.
    for side in [-1., 1.] {
        k.block(v(side * 1.78, 0.302, 0.), v(0.81, 0.015, 1.55), 0., IRON);
        k.block(v(side * 2.10, 0.309, 0.), v(0.09, 0.010, 1.55), 0., YELLOW);
        for i in -3..=3 {
            k.block(
                v(side * 1.72, 0.31, i as f32 * 0.19),
                v(0.61, 0.01, 0.044),
                0.,
                STEEL,
            );
        }
    }
    // Alpine timber operator's cabin with corner framing, pitched snow cap & recessed glazing.
    k.taper(v(3.6, -0.6, -3.8), v(2., 1.5, 2.), 1.6, 1.6, 0., STEEL);
    k.block(v(3.5, 0.10, -3.8), v(2.90, 0.18, 2.56), 0., STEEL);
    k.block(v(3.6, 1.45, -3.8), v(2.42, 2.60, 2.42), 0., LARCH_WARM);
    for dx in [-1.20_f32, 1.20] {
        for dz in [-1.20_f32, 1.20] {
            k.block(
                v(3.6 + dx, 1.45, -3.8 + dz),
                v(0.18, 2.66, 0.18),
                0.,
                TIMBER_WALL,
            );
        }
    }
    k.block(v(3.6, 2.82, -3.8), v(2.96, 0.18, 2.96), 0., TIMBER_WALL);
    k.taper(v(3.6, 3.04, -3.8), v(2.90, 0.34, 2.90), 2.1, 2.1, 0., SNOW);
    k.pane(v(3.6, 1.84, -2.59), 1.36, 0.82, false, WINDOW, TIMBER_WALL);
    k.pane(v(2.39, 1.84, -3.8), 1.36, 0.82, true, WINDOW, TIMBER_WALL);
}

/// Slim tower, 18 m high, its arms along x.
pub fn gondola_tower(k: &mut Kit) {
    use super::lift::{GRAPHITE, OCHRE, STEEL, TYRE, ZINC};
    let mut ring = |low: f32, high: f32, r: f32, s: f32, colour| {
        let mat = crate::mesh::PropMat::Plain;
        k.smooth_bar(
            v(0., low, 0.),
            v(0., high, 0.),
            r,
            s,
            14,
            colour,
            mat,
            [0.; 2],
        );
    };
    // When a tower is raised, the buried shaft extends to reach the
    // snow. It keeps the width it has at the origin down to the footing.
    // Otherwise the flare can extend through a passing ski.
    let wide = |y: f32| 0.65 - 0.23 * y.max(0.) / 16.3;
    let ends = [-18., -12., -6., 0., 2.7, 5.4, 8.1, 10.8, 13.5, 16.3];
    for w in ends.windows(2) {
        ring(w[0], w[1], wide(w[0]), wide(w[1]), ZINC);
    }
    // Bolted joints and the painted band, each with a sloped edge.
    for (y, half, out, colour) in [
        (5.4, 0.09, 0.08, STEEL),
        (10.8, 0.09, 0.08, STEEL),
        (8.4, 0.4, 0.025, OCHRE),
    ] {
        let (low, high) = (y - half, y + half);
        let r = |y| wide(y) + out;
        ring(low - out, low, wide(low - out), r(low), colour);
        ring(low, high, r(low), r(high), colour);
        ring(high, high + out, r(high), wide(high + out), colour);
    }
    // A ladder up the side that faces down the rope.
    let face = |y: f32| wide(y) + 0.16;
    for x in [-0.2, 0.2] {
        k.bar(
            v(x, 2.4, face(2.4)),
            v(x, 15.8, face(15.8)),
            0.028,
            0.028,
            3,
            GRAPHITE,
        );
    }
    for i in 0..=26 {
        let y = 2.6 + 0.5 * i as f32;
        k.bar(
            v(-0.2, y, face(y)),
            v(0.2, y, face(y)),
            0.022,
            0.022,
            3,
            GRAPHITE,
        );
    }
    k.block(v(0., 16.1, 0.), v(1.0, 0.62, 1.0), 0., STEEL);
    for side in [-1_f32, 1.] {
        let at = |x: f32, y, z| v(side * x, y, z);
        let brace = 2.94;
        k.bar(at(0., 16., 0.), at(brace, 17.78, 0.), 0.38, 0.23, 6, STEEL);
        k.bar(
            at(brace - 0.16, 17.78, 0.),
            at(brace + 0.20, 17.78, 0.),
            0.24,
            0.24,
            8,
            STEEL,
        );

        // Mark the moving parts with the flex weight. Each bank ends short
        // of z = 0 so the two sides can pitch independently in placed().
        let start = k.mesh.vertices.len();
        for sign in [-1_f32, 1.] {
            k.block(at(3.1, 17.78, sign * 0.44), v(0.22, 0.19, 0.84), 0., STEEL);
            for z in [0.25, 0.65] {
                let hub = |x| at(x, 17.81, sign * z);
                k.bar(hub(3.18), hub(3.44), 0.18, 0.18, 8, TYRE);
            }
        }
        for vertex in &mut k.mesh.vertices[start..] {
            vertex.meta[1] = 1.;
        }
    }
}

/// The jaws of a gondola grip wrap around the rope along z. A narrow crown
/// leaves a ledge on either side of the cast keeper in the middle.
fn grip_jaws(k: &mut Kit) {
    const JAW: Colour = [0.048, 0.059, 0.077, 2.16];
    let rim = |z| [v(-0.145, -0.10, z), v(0.145, -0.10, z), v(0., 0.145, z)];
    let (a, b) = (rim(-0.51), rim(0.51));
    for i in 0..3 {
        let j = (i + 1) % 3;
        k.quad(Vec3::ZERO, [a[i], a[j], b[j], b[i]], JAW);
    }
    k.face(Vec3::ZERO, a, JAW);
    k.face(Vec3::ZERO, b, JAW);
}

const RUBBER: Colour = [0.018, 0.024, 0.032, 2.12];

/// The same detachable grip and hanger serve open and enclosed carriers.
pub(super) fn hanger(k: &mut Kit) {
    grip_jaws(k);
    k.taper(
        v(-0.12, -0.04, 0.),
        v(0.54, 0.43, 0.38),
        0.48,
        0.26,
        0.,
        [0.31, 0.38, 0.45, 2.25],
    );
    // The hanger passes outside the rollers on both trips. Both ends are
    // buried in the fittings, so it needs no end caps.
    k.smooth_bar(
        v(-0.29, -0.1, 0.),
        v(-0.22, -1.9, 0.),
        0.092,
        0.12,
        4,
        RUBBER,
        crate::mesh::PropMat::Plain,
        [0.; 2],
    );
}

/// Hangs from the grip at the origin, looking along z.
pub fn cabin(k: &mut Kit) {
    use crate::mesh::PropMat;

    use super::lift::{ENAMEL, PANE, TRIM};

    hanger(k);
    k.taper(v(0., -1.9, 0.), v(0.72, 0.32, 0.84), 0.24, 0.32, 0., STEEL);

    // One skin all the way around. The short edges at +/-x split the doors
    // through the sill and glass without laying strips over the windows.
    // Three chords round each corner. Extend the curve along the flat
    // panels to stay close to the single bevel of the next mesh.
    let ring = |y, x: f32, z: f32, bevel: f32| {
        let radius = bevel * 1.45;
        let (a, b) = (x - radius, z - radius);
        let (half, wide) = (radius * 0.5, radius * 0.866_025_4);
        [
            v(-a, y, z),
            v(a, y, z),
            v(a + half, y, b + wide),
            v(a + wide, y, b + half),
            v(x, y, b),
            v(x, y, 0.07),
            v(x, y, -0.07),
            v(x, y, -b),
            v(a + wide, y, -b - half),
            v(a + half, y, -b - wide),
            v(a, y, -z),
            v(-a, y, -z),
            v(-a - half, y, -b - wide),
            v(-a - wide, y, -b - half),
            v(-x, y, -b),
            v(-x, y, -0.07),
            v(-x, y, 0.07),
            v(-x, y, b),
            v(-a - wide, y, b + half),
            v(-a - half, y, b + wide),
        ]
    };
    let floor = ring(-4.45, 0.78, 0.91, 0.3);
    let roof = ring(-2., 0.8, 0.94, 0.3);
    let inside = v(0., -3.2, 0.);
    let mut low = floor;
    for (high, panel, jamb) in [
        (ring(-4.28, 0.96, 1.09, 0.26), RUBBER, RUBBER),
        (ring(-3.72, 1.1, 1.25, 0.15), ENAMEL, RUBBER),
        (ring(-3.6, 1.1, 1.25, 0.15), TRIM, RUBBER),
        (ring(-2.4, 1.01, 1.15, 0.15), PANE, TRIM),
        (ring(-2.22, 1.01, 1.15, 0.15), ENAMEL, ENAMEL),
        (roof, TRIM, TRIM),
    ] {
        // Share normals around the bevels so the sky rolls across the glass
        // and paint. Keep the creases between bands sharp.
        let n = low.len();
        let normal = |i: usize| {
            let a = (low[i] - low[(i + n - 1) % n]).normalize();
            let b = (low[(i + 1) % n] - low[i]).normalize();
            (a + b).cross(high[i] - low[i])
        };
        for i in 0..n {
            let j = (i + 1) % n;
            let face = [low[i], low[j], high[j], high[i]];
            let (a, b) = (normal(i), normal(j));
            let normals = [a, b, b, a];
            let colour = match i {
                5 | 15 => jamb,
                1..=3 | 7..=9 | 11..=13 | 17..=19 if panel == PANE => RUBBER,
                _ => panel,
            };
            // Darken the glass at the sill. Mark only the clear panes,
            // keeping the jamb and rubber seals in front of the seats.
            let sill = if colour == PANE { 0.48 } else { 1. };
            let mat = if colour == PANE {
                PropMat::CabinGlass
            } else {
                PropMat::Plain
            };
            for tri in [[0, 1, 2], [0, 2, 3]] {
                super::tri_ext(
                    &mut k.mesh,
                    tri.map(|p| face[p]),
                    tri.map(|p| normals[p]),
                    [[0.; 2]; 3],
                    colour,
                    tri.map(|p| if p < 2 { sill } else { 1. }),
                    [0.; 3],
                    mat,
                    0.,
                );
            }
        }
        low = high;
    }
    for (rim, colour) in [(floor, RUBBER), (roof, SNOW)] {
        for i in 1..rim.len() - 1 {
            k.face(inside, [rim[0], rim[i], rim[i + 1]], colour);
        }
    }
}

#[test]
fn gondola_grip_surrounds_the_cable() {
    let mut k = Kit::new(0);
    grip_jaws(&mut k);
    // Both jaws must cover the 3 cm radius rope well beyond the keeper.
    for face in k.mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = face.map(|v| Vec3::from(k.mesh.vertices[v as usize].position));
        let n = (b - a).cross(c - a).normalize();
        assert!(n.dot(a) > 0.34 * n.z.abs() + 0.04);
    }
}

#[test]
fn gondola_clears_the_station_at_full_swing() {
    let mut car = Kit::new(0);
    cabin(&mut car);
    // Allow for the yaw in Rope::carriers all the way to the end of
    // each rope. The operator's hut sits behind the end of the track.
    let mut half = Vec3::ZERO;
    for v in &car.mesh.vertices {
        let p = Vec3::from(v.position).abs();
        half = half.max(p + 0.05 * Vec3::new(p.z, 0., p.x));
    }
    let mut shed = Kit::new(0);
    station(&mut shed);
    let mut platform = [0_f32; 2];
    for v in &shed.mesh.vertices {
        let [x, y, z] = v.position;
        if z >= -half.z {
            assert!(x.abs() + half.x < 3.4, "station at {:?}", v.position);
        }
        if x.abs() >= 2.1 && y < 0.5 {
            let lane = usize::from(x > 0.);
            platform[lane] = platform[lane].max(y);
        }
    }
    let sill = car
        .mesh
        .vertices
        .iter()
        .filter(|v| v.position[0].abs() > 0.9)
        .map(|v| 4.6 + v.position[1])
        .fold(f32::INFINITY, f32::min);
    for y in platform {
        assert!((y - sill).abs() < 0.03);
    }
    // The gate is on the snow between the posts, even on raised drives.
    for face in shed.mesh.indices.as_chunks::<3>().0 {
        let p = face.map(|i| shed.mesh.vertices[i as usize].position);
        if p.iter().any(|v| v[1] < 2.) {
            assert!(p.iter().all(|v| v[0] > 1.3) || p.iter().all(|v| v[0] < -1.3));
        }
    }
}

#[test]
fn gondola_rollers_clear_the_cabin_on_a_steep_span() {
    // The short span above White Arrow rises 1.20 m per horizontal metre.
    // In the cable frame a roller stays put as the cabin swings past it.
    let mut car = Kit::new(0);
    cabin(&mut car);
    let grade = 1.21_f32;
    let mut room = f32::INFINITY;
    for vertex in &car.mesh.vertices {
        let [x, y, z] = vertex.position;
        if y <= -2. {
            let reach = z.abs() + 0.05 * x.abs();
            room = room.min((-y - grade * reach) / grade.hypot(1.));
        }
    }
    let mut tower = Kit::new(0);
    gondola_tower(&mut tower);
    let mut closest = f32::INFINITY;
    for vertex in &tower.mesh.vertices {
        let [x, y, z] = vertex.position;
        if x.abs() >= 3.2 {
            assert!(vertex.meta[1] > 0. && z != 0., "fixed rail in cabin path");
            assert!(18. - y < room);
            closest = closest.min(18. - y);
        }
    }
    assert!((0. ..=0.03).contains(&closest), "roller missed the rope");
}

#[test]
fn cabin_reaches_the_grip_without_a_gap() {
    let mut k = Kit::new(0);
    cabin(&mut k);
    let faces = k.mesh.indices.as_chunks::<3>().0;
    assert!(faces.len() <= 316);

    // The old hanger ended 23 cm above the roof. Check the vertical silhouette
    // all the way from the floor to the cable, including the spaces between parts.
    let mut spans: Vec<_> = faces
        .iter()
        .map(|face| {
            let [a, b, c] = face.map(|i| k.mesh.vertices[i as usize].position[1]);
            (a.min(b).min(c), a.max(b).max(c))
        })
        .collect();
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut top = -4.45_f32;
    for (bottom, upper) in spans {
        assert!(bottom <= top + 1e-4, "cabin gap from {top} to {bottom}");
        top = top.max(upper);
    }
    assert!(top >= 0.);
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
