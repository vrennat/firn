//! Skis with their bindings, and poles, in the shape that the simulation uses.

use super::body::{Form, Hold, SIDES};
use super::field::{mix, step};
use super::material::{Material, RUBBER, STEEL, Slot, Weave, shade};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::TAU;

/// All skis have the shape of the simulation. The styles are drawings on them,
/// numbered as in `skier.wgsl`.
pub const SKIS: Kind = Kind {
    styles: &[
        Style {
            name: "Bands",
            like: 0,
        },
        Style {
            name: "Chevrons",
            like: 1,
        },
        Style {
            name: "Split",
            like: 2,
        },
        Style {
            name: "Lines",
            like: 3,
        },
        Style {
            name: "Tips",
            like: 4,
        },
    ],
    pieces: &[(&[Part::Skis], skis)],
    paint: paint_skis,
};

const FREERIDE: u8 = 0;

pub const POLES: Kind = Kind {
    styles: &[
        Style {
            name: "Freeride",
            like: FREERIDE,
        },
        Style {
            name: "Race",
            like: FREERIDE,
        },
        Style {
            name: "Touring",
            like: FREERIDE,
        },
    ],
    pieces: &[(&[Part::Poles], poles)],
    paint: paint_poles,
};

fn paint_skis(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Skis);
    let [main, second, trim] = choice.dyes.map(|d| d.linear());
    let plastic = |colours| Material::new(colours, Weave::Smooth);
    vec![
        (
            Slot::SkiTop,
            Material::of(choice, Weave::Smooth)
                .gloss(0.42)
                .drawn(choice.style),
        ),
        (Slot::SkiSide, plastic([trim, RUBBER, trim]).gloss(0.3)),
        (Slot::SkiBase, plastic([RUBBER, second, main]).gloss(0.4)),
        (
            Slot::Binding,
            plastic([RUBBER, shade(second, 0.7), trim]).gloss(0.35),
        ),
        (
            Slot::Steel,
            Material::plain(STEEL, Weave::Smooth).gloss(0.8).metal(1.),
        ),
    ]
}

fn paint_poles(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [shaft, grip, basket] = look.part(Part::Poles).dyes.map(|d| d.linear());
    let plastic = |colours| Material::new(colours, Weave::Smooth);
    vec![
        (
            Slot::PoleShaft,
            plastic([shaft, shade(shaft, 0.3), STEEL])
                .gloss(0.6)
                .metal(0.3),
        ),
        (Slot::PoleGrip, plastic([grip, RUBBER, RUBBER]).gloss(0.12)),
        (Slot::Basket, plastic([basket; 3]).gloss(0.3)),
    ]
}

/// A strip along the ski: points across it as `(share of the half width, share
/// of the height)`, the way it faces and its stuff.
type Strip = (&'static [(f32, f32)], Vec3, Slot);

const STRIPS: [Strip; 6] = [
    (
        &[
            (-0.93, 0.92),
            (-0.80, 1.),
            (0., 1.05),
            (0.80, 1.),
            (0.93, 0.92),
        ],
        Vec3::Y,
        Slot::SkiTop,
    ),
    (&[(0.93, 0.92), (1., 0.30)], Vec3::X, Slot::SkiSide),
    (&[(-1., 0.30), (-0.93, 0.92)], Vec3::NEG_X, Slot::SkiSide),
    (
        &[(1., 0.30), (1., 0.), (0.95, 0.)],
        Vec3::new(1., -0.4, 0.),
        Slot::Steel,
    ),
    (
        &[(-0.95, 0.), (-1., 0.), (-1., 0.30)],
        Vec3::new(-1., -0.4, 0.),
        Slot::Steel,
    ),
    (&[(0.95, 0.), (-0.95, 0.)], Vec3::NEG_Y, Slot::SkiBase),
];

fn skis(w: &Wearer) -> Piece {
    let (skeleton, ski) = (w.skeleton, w.ski);
    let rows = match w.detail {
        Detail::Close => 40,
        Detail::Near => 30,
        Detail::Middle => 20,
        Detail::Far => 11,
    };
    let (tail, tip) = (ski.tail() as f32, ski.tip() as f32);
    let mut out = Piece::default();
    for (side, s) in SIDES.into_iter().enumerate() {
        let middle = skeleton.bind[Bone::ski_bone(side, 3).idx()].p.x as f32;
        for (points, facing, slot) in STRIPS {
            let base = out.corners.len() as u32;
            for r in 0..rows {
                let u = r as f32 / (rows - 1) as f32;
                // Denser toward the round ends.
                let u = u - 0.14 * (TAU * u).sin();
                let z = mix(tail + 0.0015, tip - 0.0015, u);
                let half = (ski.half_width(f64::from(z)) as f32).max(0.004);
                let thick = ski.thickness(f64::from(z)) as f32;
                let low = ski.base(f64::from(z)) as f32;
                for &(x, y) in points {
                    let p = Vec3::new(middle + x * half, low + y * thick, z);
                    let mut n = facing;
                    if slot == Slot::SkiTop {
                        n.x = 0.75 * x.signum() * step(0.7, 0.93, x.abs());
                    }
                    let mut c = Corner::new(
                        p,
                        n.normalize(),
                        slot,
                        Hold::of(&skeleton.ski_weights(side, z)),
                    );
                    c.cloth = Vec2::new(x * half * s, z);
                    let end = (z - tip + 0.45).max(tail + 0.4 - z);
                    c.second = if slot == Slot::SkiTop {
                        -0.2
                    } else {
                        end.min(half * (0.55 - x.abs()))
                    };
                    c.snow = if slot == Slot::SkiTop { 0.85 } else { 0.1 };
                    out.corners.push(c);
                }
            }
            let w = points.len() as u32;
            for r in 0..rows as u32 - 1 {
                for k in 0..w - 1 {
                    let (a, b) = (base + r * w + k, base + (r + 1) * w + k);
                    out.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
                }
            }
        }
        binding(w, side, &mut out);
    }
    out
}

/// Toe piece, heel piece and plate stay on the ski when it comes off.
fn binding(w: &Wearer, side: usize, out: &mut Piece) {
    let (skeleton, ski) = (w.skeleton, w.ski);
    let bone = Bone::ski_bone(side, 3);
    let middle = skeleton.bind[bone.idx()].p.x as f32;
    let ankle = skeleton.bind[Bone::BootL.idx()].p.z as f32;
    let waist = (ski.half_width(0.) as f32).min(0.046);
    let mut brick = |x: f32, y: f32, z: f32, half: [f32; 3], lean: f32, kind: u8| {
        out.brick(
            Vec3::new(middle + x, y, ankle + z),
            Quat::from_rotation_x(lean),
            Vec3::from_array(half),
            0.0035_f32.min(half[0].min(half[1]).min(half[2]) * 0.6),
            |p, n| {
                let mut c = Corner::new(p, n, Slot::Binding, Hold::one(bone));
                c.second = if kind == 1 { 0.2 } else { -0.2 };
                c.trim = if kind == 2 { 0.2 } else { -0.2 };
                c.snow = 0.6;
                c.open = 0.85;
                c
            },
        );
    };
    brick(0., 0.0270, 0.045, [waist * 0.80, 0.0100, 0.195], 0., 0);
    brick(0., 0.0500, 0.236, [0.027, 0.0200, 0.030], 0.14, 1);
    brick(0., 0.0520, -0.156, [0.027, 0.0260, 0.030], -0.12, 1);
    if !w.detail.small() {
        return;
    }
    brick(0., 0.0700, 0.226, [0.016, 0.0060, 0.024], 0.24, 2);
    brick(0., 0.0830, -0.176, [0.014, 0.0070, 0.036], -0.55, 2);
    brick(0., 0.0660, -0.120, [0.031, 0.0080, 0.010], 0., 0);
    for s in SIDES {
        brick(s * 0.033, 0.0560, 0.208, [0.0065, 0.0085, 0.024], 0., 0);
        brick(
            s * (waist + 0.011),
            0.0330,
            -0.150,
            [0.0035, 0.0045, 0.075],
            -0.05,
            0,
        );
    }
}

fn poles(w: &Wearer) -> Piece {
    let (skeleton, small) = (w.skeleton, w.form.small);
    let mut out = Piece::default();
    let near = w.detail.small();
    let cols = match w.detail {
        Detail::Close => 9,
        Detail::Near => 7,
        _ => 4,
    };
    for side in 0..2 {
        let bone = [Bone::PoleL, Bone::PoleR][side];
        let at = skeleton.bind[bone.idx()].p.as_vec3();
        let length = skeleton.pole_len as f32;
        let y = |y: f32| at + Vec3::NEG_Y * y;
        let look = |slot: Slot, second: f32, trim: f32| {
            move |p: Vec3, n: Vec3, q: Vec2| {
                let mut c = Corner::new(p, n, slot, Hold::one(bone));
                (c.cloth, c.second, c.trim, c.snow) = (q, second, trim, 0.15);
                c
            }
        };
        let end = length - 0.055;
        let shaft: Vec<_> = [0.03, 0.30, 0.302, 0.42, 0.422, end]
            .map(|d| (y(d), mix(0.0076, 0.0056, d / end)))
            .to_vec();
        out.cord(&shaft, cols, |p, n, q| {
            let mut c = look(Slot::PoleShaft, -0.2, -0.2)(p, n, q);
            c.second = 0.06 - (at.y - p.y - 0.361).abs();
            c
        });
        let tip = [
            (y(end - 0.03), 0.0062),
            (y(length - 0.02), 0.0052),
            (y(length), 0.0020),
        ];
        out.cord(&tip, cols, look(Slot::PoleShaft, -0.2, 0.2));
        // The grip: a head over the thumb, a waist for each finger, a stop.
        let shape = [
            (-0.082, 0.0105),
            (-0.078, 0.0170),
            (-0.066, 0.0190),
            (-0.052, 0.0165),
            (-0.040, 0.0135),
            (-0.020, 0.0142),
            (0.002, 0.0132),
            (0.024, 0.0140),
            (0.044, 0.0132),
            (0.054, 0.0170),
            (0.062, 0.0165),
            (0.070, 0.0095),
        ];
        let grip: Vec<_> = shape
            .iter()
            .step_by(if near { 1 } else { 3 })
            .map(|&(d, r)| (y(d), r * small))
            .collect();
        out.cord(&grip, cols + 2, |p, n, q| {
            let mut c = look(Slot::PoleGrip, -0.2, -0.2)(p, n, q);
            c.second = p.y - at.y - 0.050;
            c
        });
        if w.detail == Detail::Far {
            continue;
        }
        // The basket: a hub and a dish with arms.
        let deep = length - 0.085;
        let dish = [
            (0.024, 0.0095),
            (0.004, 0.0115),
            (0.0015, 0.030),
            (-0.0005, 0.052),
            (-0.0035, 0.053),
            (-0.005, 0.030),
            (-0.008, 0.0100),
        ];
        let rows: Vec<_> = dish.iter().map(|&(up, r)| (y(deep - up), r)).collect();
        out.cord(&rows, if near { 14 } else { 9 }, |p, n, q| {
            let mut c = look(Slot::Basket, -0.2, -0.2)(p, n, q);
            c.snow = 0.8;
            let flat = p - y(deep);
            let a = flat.x.atan2(flat.z);
            let out = Vec2::new(flat.x, flat.z).length();
            c.open = if out > 0.02 && out < 0.045 {
                0.45 + 0.4 * (a * 3.).cos().abs()
            } else {
                0.95
            };
            c
        });
        if near {
            // The loop for the wrist hangs behind the hand.
            let web: Vec<_> = (0..12)
                .map(|i| {
                    let a = i as f32 / 11. * TAU;
                    let hang = (1. - a.cos()) * 0.5;
                    (
                        at + Vec3::new(
                            a.sin() * 0.016,
                            0.066 - hang * 0.088,
                            -0.014 - hang * 0.026,
                        ),
                        0.0032,
                    )
                })
                .collect();
            out.cord(&web, 5, look(Slot::PoleGrip, -0.2, -0.2));
        }
    }
    out
}
