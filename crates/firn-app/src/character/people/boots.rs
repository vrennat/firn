//! Ski boots: a hard shell with an overlap, a cuff, buckles and a sole. They
//! keep the size of the simulation whoever wears them, and give nowhere.

use super::body::{Form, Hold, SIDES};
use super::material::{Material, RUBBER, STEEL, Slot, Weave, shade};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec3};

const OVERLAP: u8 = 0;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Overlap",
            like: OVERLAP,
        },
        Style {
            name: "Three-piece",
            like: OVERLAP,
        },
        Style {
            name: "Touring",
            like: OVERLAP,
        },
    ],
    pieces: &[(&[Part::Boots], make)],
    paint,
};

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [shell, cuff, buckle] = look.part(Part::Boots).dyes.map(|d| d.linear());
    // A satin finish lifts the dark cuffs out of the lower shell.
    let cuff = cuff.map(|v| v * 0.82 + 0.085);
    let sole = if shell.iter().sum::<f32>() < 0.18 {
        [0.15, 0.16, 0.18]
    } else {
        RUBBER
    };
    let plastic = |colours| Material::new(colours, Weave::Smooth).gloss(0.45);
    vec![
        (Slot::BootShell, plastic([shell, sole, cuff])),
        (Slot::BootCuff, plastic([cuff, RUBBER, shell])),
        (
            Slot::Buckle,
            plastic([buckle, shade(STEEL, 0.6), RUBBER])
                .gloss(0.6)
                .metal(0.55),
        ),
    ]
}

/// A mould is a stack of outlines. Each gives the height, half width,
/// heel, toe and how far the toe rises, all in millimetres. A flat
/// between two bevels has its own normal so the light breaks at the edge.
fn mould(out: &mut Piece, rows: &[[f32; 5]], hard: impl Fn(Vec3, Vec3) -> Corner) {
    let ring = |[h, w, back, front, rise]: [f32; 5]| {
        let cut = w * 0.43;
        [
            (0.63 * w, front),
            (0.90 * w, front - cut * 0.4),
            (w, front - cut),
            (w, back + cut),
            (0.84 * w, back + cut * 0.33),
            (0.53 * w, back),
            (-0.53 * w, back),
            (-0.84 * w, back + cut * 0.33),
            (-w, back + cut),
            (-w, front - cut),
            (-0.90 * w, front - cut * 0.4),
            (-0.63 * w, front),
        ]
        .map(|(x, z)| Vec3::new(x, h + rise * (z - back) / (front - back), z) * 0.001)
    };
    let mut lower = ring(rows[0]);
    let count = lower.len();
    for (r, &row) in rows.iter().enumerate() {
        let upper = ring(row);
        if r > 0 {
            for i in 0..count {
                let j = (i + 1) % count;
                let [a, b, c, d] = [lower[i], lower[j], upper[j], upper[i]];
                let n = (c - a).cross(d - b).normalize();
                let [a, b, c, d] = [a, b, c, d].map(|p| out.push(hard(p, n)));
                out.tris.extend([[a, b, c], [a, c, d]]);
            }
        }
        if r == 0 || r + 1 == rows.len() {
            let n = if r == 0 { Vec3::NEG_Y } else { Vec3::Y };
            let rim = upper.map(|p| out.push(hard(p, n)));
            for pair in rim[1..].windows(2) {
                out.tris.push([rim[0], pair[0], pair[1]]);
            }
        }
        lower = upper;
    }
}

fn make(w: &Wearer) -> Piece {
    let form = w.form;
    let mut out = Piece::default();
    for (side, s) in SIDES.into_iter().enumerate() {
        let foot = [Bone::BootL, Bone::BootR][side];
        let hard = |q: Vec3, n: Vec3, slot| {
            let sign = Vec3::new(s, 1., 1.);
            let p = form.ankle[side].with_y(0.) + q * sign;
            // The trouser cloth was cut before sizing.
            let shin = form.shin(0.14 + (q.y - 0.14) / form.scale);
            let hold = Hold::of(&[
                ([Bone::ShankL, Bone::ShankR][side], shin),
                (foot, 1. - shin),
            ]);
            let mut c = Corner::new(p, n * sign, slot, hold);
            c.snow = 0.3;
            c.open = 0.80 + 0.18 * n.y;
            c
        };
        // The toe and heel lugs fill the jaws. Only the rubber below
        // them meets the plate.
        if w.detail == Detail::Far {
            mould(
                &mut out,
                &[
                    [40., 38., -110., 196., 0.],
                    [92., 48., -92., 169., 0.],
                    [150., 48., -72., 53., 0.],
                ],
                |p, n| hard(p, n, Slot::BootShell),
            );
            continue;
        }
        mould(
            &mut out,
            &[
                [40., 34., -109., 195., 0.],
                [46., 38., -111., 197., 0.],
                [60., 38., -111., 197., 0.],
            ],
            |p, n| {
                let mut c = hard(p, n, Slot::BootShell);
                c.second = 0.2;
                c
            },
        );
        mould(
            &mut out,
            &[
                [59., 44., -94., 177., 0.],
                [66., 50., -94., 177., 0.],
                [72., 48., -90., 173., 0.],
                [88., 48., -90., 170., 0.],
                [100., 44., -88., 157., 0.],
                [108., 43., -87., 113., 0.],
                [151., 44., -75., 54., 0.],
            ],
            |p, n| hard(p, n, Slot::BootShell),
        );
        // The cuff overlaps the heel, leaving the instep free. The
        // narrow return at the bottom casts a shadow on the shell.
        mould(
            &mut out,
            &[
                [84., 45., -87., 27., 43.],
                [82., 57., -99., 41., 42.],
                [89., 60., -99., 44., 42.],
                [128., 57., -87., 54., 19.],
                [172., 53., -72., 56., 2.],
                [257., 50., -49., 61., 0.],
            ],
            |p, n| {
                let mut c = hard(p, n, Slot::BootCuff);
                c.second = 0.092 + 0.30 * (p.z + 0.099) - p.y;
                c
            },
        );
        if !w.detail.small() {
            continue;
        }

        // The hinge pin goes through both shells.
        out.cord(
            &[
                (Vec3::new(0.048, 0.117, -0.023), 0.014),
                (Vec3::new(0.060, 0.117, -0.023), 0.014),
                (Vec3::new(0.063, 0.117, -0.023), 0.010),
            ],
            12,
            |p, n, _| hard(p, n, Slot::Buckle),
        );
        for (z, y, tilt) in [(0.131, 0.105, 0.18), (0.084, 0.129, 0.63)] {
            let turn = Quat::from_rotation_x(tilt);
            let centre = Vec3::new(0., y, z);
            // Across the instep, then down each side into the shell.
            let mut plate = |x, up, roll, half: [f32; 3], slot, dark| {
                out.brick(
                    centre + turn * Vec3::new(x, up, 0.),
                    turn * Quat::from_rotation_z(roll),
                    Vec3::from_array(half),
                    0.0015,
                    |p, n| {
                        let mut c = hard(p, n, slot);
                        if dark {
                            c.second = 0.2;
                        }
                        c
                    },
                );
            };
            plate(0., 0.003, 0., [0.043, 0.004, 0.011], Slot::BootCuff, false);
            for dir in SIDES {
                plate(
                    dir * 0.044,
                    -0.006,
                    -dir * 1.05,
                    [0.013, 0.004, 0.011],
                    Slot::BootCuff,
                    false,
                );
            }
            plate(-0.028, 0.008, 0., [0.012, 0.004, 0.012], Slot::Buckle, true);
            plate(0.029, 0.009, 0., [0.007, 0.006, 0.013], Slot::Buckle, true);
            plate(
                0.005,
                0.013,
                -0.08,
                [0.024, 0.003, 0.008],
                Slot::Buckle,
                false,
            );
        }
    }
    out
}
