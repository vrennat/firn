//! Skis with their bindings, and poles, in the shape that the simulation uses.

use super::body::{Form, Hold, SIDES};
use super::field::{mix, step};
use super::hands::Hands;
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
pub(crate) const RACE: u8 = 1;
const TOURING: u8 = 2;
const PARK: u8 = 3;
pub(in crate::character) const NO_POLES: u8 = 4;

/// From the middle of the grip to the spike, scaled for this skier.
pub(in crate::character) fn pole_length(style: u8, standard: f64) -> f64 {
    if style == PARK {
        standard * 0.84
    } else {
        standard
    }
}

/// Radius of the outer lip, shared by the drawn dish and the falling skier.
pub(in crate::character) fn basket_radius(style: u8) -> f64 {
    0.053
        * match style {
            RACE => 0.44,
            TOURING => 1.32,
            PARK => 0.62,
            _ => 1.,
        }
}

/// Straps for the wrists.
const WEBBING: [f32; 3] = [0.050, 0.054, 0.062];

pub const POLES: Kind = Kind {
    styles: &[
        Style {
            name: "Freeride",
            like: FREERIDE,
        },
        Style {
            name: "Race",
            like: RACE,
        },
        Style {
            name: "Touring",
            like: TOURING,
        },
        Style {
            name: "Park",
            like: PARK,
        },
        Style {
            name: "None",
            like: NO_POLES,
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
                .gloss(0.59)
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
        (Slot::PoleGrip, plastic([grip, WEBBING, basket]).gloss(0.15)),
        (Slot::Basket, plastic([basket; 3]).gloss(0.3)),
    ]
}

/// A strip along the ski: points across it as `(share of the half width, share
/// of the height)`, the way it faces and its stuff.
type Strip = (&'static [(f32, f32)], Vec3, Slot);

const STRIPS: [Strip; 6] = [
    (
        &[(-0.93, 0.92), (0., 1.05), (0.93, 0.92)],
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
        // Walk clockwise so the ends of all six strips make one rim.
        let mut rims = [Vec::new(), Vec::new()];
        for i in [0, 1, 3, 5, 4, 2] {
            let (points, facing, slot) = STRIPS[i];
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
                        n.x = 0.28 * x.signum() * step(0.7, 0.93, x.abs());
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
            for (rim, row) in rims.iter_mut().zip([0, rows - 1]) {
                let a = base + row * w;
                rim.extend_from_slice(&out.corners[a as usize..(a + w - 1) as usize]);
            }
            for r in 0..rows - 1 {
                for k in 0..w - 1 {
                    let (a, b) = (base + r * w + k, base + (r + 1) * w + k);
                    out.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
                }
            }
        }
        for (rim, n) in rims.into_iter().zip([Vec3::NEG_Z, Vec3::Z]) {
            let p = rim.iter().map(|c| c.p).sum::<Vec3>() / rim.len() as f32;
            let centre = out.push(Corner::new(p, n, Slot::Steel, rim[0].hold));
            let count = rim.len() as u32;
            for (i, c) in rim.into_iter().enumerate() {
                let a = out.push(Corner::new(c.p, n, Slot::Steel, c.hold));
                let b = centre + 1 + (i as u32 + 1) % count;
                out.tris.push([centre, a, b]);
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
    let heel = [Bone::HeelL, Bone::HeelR][side];
    let middle = skeleton.bind[bone.idx()].p.x as f32;
    let ankle = skeleton.bind[Bone::BootL.idx()].p.z as f32;
    let waist = (ski.half_width(0.) as f32).min(0.046);
    let mut brick = |joint, x: f32, y: f32, z: f32, half: [f32; 3], lean: f32, kind: u8| {
        out.brick(
            Vec3::new(middle + x, y, ankle + z),
            Quat::from_rotation_x(lean),
            Vec3::from_array(half),
            0.0035_f32.min(half[0].min(half[1]).min(half[2]) * 0.6),
            |p, n| {
                let mut c = Corner::new(p, n, Slot::Binding, Hold::one(joint));
                c.second = if kind == 1 { 0.2 } else { -0.2 };
                c.trim = if kind == 2 { 0.2 } else { -0.2 };
                c.snow = 0.6;
                c.open = 0.85;
                c
            },
        );
    };
    brick(
        bone,
        0.,
        0.0280,
        0.042,
        [waist * 0.87, 0.0120, 0.201],
        0.,
        0,
    );
    brick(bone, 0., 0.0500, 0.224, [0.031, 0.0200, 0.030], 0.14, 1);
    // The pedestal stays on the plate as the upper jaw and lever tip back.
    brick(bone, 0., 0.0400, -0.144, [0.032, 0.0140, 0.031], 0., 1);
    brick(heel, 0., 0.0620, -0.142, [0.032, 0.0160, 0.032], -0.12, 1);
    // The wide action view can cross into Middle every few frames.
    // Keep the heel lever and both brake arms visible behind the boot.
    if w.detail == Detail::Far {
        return;
    }
    brick(heel, 0., 0.0830, -0.161, [0.014, 0.0070, 0.036], -0.55, 2);
    let brake = [Bone::BrakeL, Bone::BrakeR][side];
    let pivot = skeleton.bind[brake.idx()].p.as_vec3();
    let z = pivot.z - ankle;
    // Fit the arms outside the sidecut, even on wide powder skis.
    let arm = 0.15;
    let reach = ski.half_width((pivot.z - arm) as f64) as f32 + 0.007;
    brick(bone, 0., pivot.y, z, [reach, 0.004, 0.004], 0., 1);
    for s in SIDES {
        brick(
            brake,
            s * reach,
            pivot.y,
            z - arm * 0.5,
            [0.0035, 0.0045, arm * 0.5],
            0.,
            0,
        );
    }
    if !w.detail.small() {
        return;
    }
    brick(bone, 0., 0.0670, 0.213, [0.021, 0.0060, 0.027], 0.24, 2);
    brick(heel, 0., 0.0660, -0.109, [0.032, 0.0080, 0.015], 0., 0);
    for s in SIDES {
        brick(
            bone,
            s * 0.032,
            0.0590,
            0.198,
            [0.0075, 0.0115, 0.027],
            0.,
            0,
        );
    }
}

fn poles(w: &Wearer) -> Piece {
    let skeleton = w.skeleton;
    let mut out = Piece::default();
    let near = w.detail.small();
    let style = w.style(Part::Poles);
    if style == NO_POLES {
        return out;
    }
    let cols = match w.detail {
        Detail::Close => 9,
        Detail::Near => 7,
        _ => 4,
    };
    for side in 0..2 {
        let bone = [Bone::PoleL, Bone::PoleR][side];
        let at = skeleton.bind[bone.idx()].p.as_vec3();
        let length = pole_length(style, skeleton.pole_len) as f32;
        let y = |y: f32| at + Vec3::NEG_Y * y;
        let look = |slot: Slot, second: f32, trim: f32| {
            move |p: Vec3, n: Vec3, q: Vec2| {
                let mut c = Corner::new(p, n, slot, Hold::one(bone));
                (c.cloth, c.second, c.trim, c.snow) = (q, second, trim, 0.15);
                c
            }
        };
        let end = length - 0.055;
        let mut shaft = |path: &[(Vec3, f32)]| {
            out.cord(path, cols, |p, n, q| {
                let mut c = look(Slot::PoleShaft, -0.2, -0.2)(p, n, q);
                c.second = 0.06 - (at.y - p.y - 0.361).abs();
                c
            });
        };
        match style {
            RACE => {
                // One arc round the thigh. Its tangent at three fifths
                // of the shaft runs straight to the basket.
                let outward = Vec3::X * SIDES[side];
                let mut race = [(Vec3::ZERO, 0.); 12];
                let n = if near { 10 } else { 5 };
                for (i, row) in race[..=n].iter_mut().enumerate() {
                    let t = 0.6 * i as f32 / n as f32;
                    let bow = 0.044 * (1. - (1. - t / 0.42).powi(2));
                    *row = (y(mix(0.051, end, t)) + outward * bow, mix(0.007, 0.005, t));
                }
                race[n + 1] = (y(end), 0.005);
                shaft(&race[..n + 2]);
            }
            TOURING => {
                shaft(&[
                    (y(0.03), 0.009),
                    (y(0.28), 0.009),
                    (y(0.51), 0.009),
                    (y(0.52), 0.016),
                    (y(0.57), 0.016),
                    (y(0.58), 0.0065),
                ]);
            }
            _ => {
                shaft(
                    &[0.03, 0.30, 0.302, 0.42, 0.422, end]
                        .map(|d| (y(d), mix(0.0076, 0.0056, d / end))),
                );
            }
        };
        if style == TOURING {
            out.cord(
                &[(y(0.56), 0.007), (y(end), 0.006)],
                cols,
                look(Slot::PoleShaft, -0.2, 0.2),
            );
            let foam = [
                (0.060, 0.013),
                (0.076, 0.017),
                (0.263, 0.015),
                (0.275, 0.019),
                (0.286, 0.010),
            ];
            out.cord(&foam.map(|(d, r)| (y(d), r)), cols, |p, n, q| {
                look(Slot::PoleGrip, -0.2, at.y - p.y - 0.26)(p, n, q)
            });
        }
        let tip = [
            (y(end - 0.03), 0.0062),
            (y(length - 0.02), 0.0052),
            (y(length), 0.0020),
        ];
        out.cord(&tip, cols, look(Slot::PoleShaft, -0.2, 0.2));
        let deep = length - crate::poles::BASKET as f32;
        let dish = [
            (0.024, 0.0095),
            (0.004, 0.0115),
            (0.0015, 0.030),
            (-0.0005, 0.052),
            (-0.0035, 0.053),
            (-0.005, 0.030),
            (-0.008, 0.0100),
        ];
        let wide = (basket_radius(style) / 0.053) as f32;
        if w.detail == Detail::Far {
            // Only its outline is left from here.
            let rows = [(0.004, 0.0115), (-0.002, 0.053 * wide), (-0.008, 0.0100)];
            let rows = rows.map(|(up, r)| (y(deep - up), r));
            out.cord(&rows, 6, |p, n, q| {
                let mut c = look(Slot::Basket, -0.2, -0.2)(p, n, q);
                (c.snow, c.open) = (0.8, 0.9);
                c
            });
            continue;
        }
        // A hub and a dish with arms.
        let rows = dish.map(|(up, r)| (y(deep - up), if r > 0.012 { r * wide } else { r }));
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
    }
    out.add(Hands::of(w).grips(!matches!(style, RACE | PARK)));
    out
}
