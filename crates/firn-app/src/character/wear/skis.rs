//! Skis with their bindings, in the shape that the simulation rides.

use super::cloth::{Hold, Node, Surface, mix};
use super::figure::SIDES;
use super::material::{Material, RUBBER, STEEL, Slot, Weave};
use super::{Detail, Maker, Style};
use crate::character::look::Part;
use crate::character::skeleton::{Bone, SKI_BONES};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// A place on the top sheet, m.
struct Place {
    /// Along the ski from the boot, positive toward the tip.
    s: f32,
    /// Across, positive on the outside of the pair.
    x: f32,
    half: f32,
    tail: f32,
    tip: f32,
}

/// Signed distances into the second colour and the trim, m.
type Design = fn(&Place) -> (f32, f32);

const BANDS: Design = |p| {
    let d = p.s + 0.9 * p.x;
    let band = |at: f32, half: f32| half - (d - at).abs();
    (
        band(0.52, 0.13).max(band(-0.46, 0.09)),
        band(0.34, 0.016).max(band(-0.32, 0.016)),
    )
};
const CHEVRONS: Design = |p| {
    let d = p.s + 1.3 * p.x.abs();
    let row = |at: f32, half: f32| half - (d - at).abs();
    (
        (row(0.30, 0.022).max(row(0.40, 0.030)))
            .max(row(0.52, 0.042))
            .max(d - 0.62),
        (row(-0.34, 0.022).max(row(-0.44, 0.030))).max(-0.56 - d),
    )
};
const SPLIT: Design = |p| (p.x, 0.0035 - p.x.abs());
const LINES: Design = |p| {
    let from = (p.s - p.tail - 0.10).min(p.tip - 0.16 - p.s) * 0.3;
    let line = |at: f32, wide: f32| (wide - (p.x / p.half - at).abs()) * p.half;
    (
        line(-0.42, 0.16).min(from),
        line(0.10, 0.07).max(line(0.36, 0.07)).min(from),
    )
};
const TIPS: Design = |p| {
    let tip = p.s - (p.tip - 0.30 - 0.8 * p.x);
    let d = tip.max(p.tail + 0.20 - 0.8 * p.x - p.s);
    (d, 0.012 - (d + 0.026).abs())
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Bands",
        make: |m| skis(m, BANDS),
    },
    Style {
        name: "Chevrons",
        make: |m| skis(m, CHEVRONS),
    },
    Style {
        name: "Split",
        make: |m| skis(m, SPLIT),
    },
    Style {
        name: "Lines",
        make: |m| skis(m, LINES),
    },
    Style {
        name: "Tips",
        make: |m| skis(m, TIPS),
    },
];

/// Bones that bend a ski at a distance from the boot.
fn hold(m: &Maker<'_>, side: usize, s: f32) -> Hold {
    let bone = |i: usize| Bone::ski_bone(side, i);
    let at = |i: usize| m.skeleton.bind[bone(i).idx()].p.z as f32;
    let next = (1..SKI_BONES - 1)
        .find(|&i| s < at(i))
        .unwrap_or(SKI_BONES - 1);
    let t = ((s - at(next - 1)) / (at(next) - at(next - 1))).clamp(0., 1.);
    Hold::of(&[(bone(next - 1), 1. - t), (bone(next), t)])
}

/// One strip along the ski. Points are `(x, y)`: `x` of the half width, `y`
/// from 0 at the base over 0.5 at the top of the steel edge to 1 at the top.
type Strip = (&'static [(f32, f32)], Vec3, Slot);

const STRIPS: [Strip; 6] = [
    // The top is flat with a bevel that catches the light.
    (
        &[
            (-0.95, 0.90),
            (-0.86, 1.),
            (-0.45, 1.03),
            (0., 1.04),
            (0.45, 1.03),
            (0.86, 1.),
            (0.95, 0.90),
        ],
        Vec3::Y,
        Slot::SkiTop,
    ),
    (&[(0.95, 0.90), (1., 0.5)], Vec3::X, Slot::SkiSide),
    (&[(-1., 0.5), (-0.95, 0.90)], Vec3::NEG_X, Slot::SkiSide),
    (
        &[(1., 0.5), (1., 0.), (0.94, 0.)],
        Vec3::new(1., -0.4, 0.),
        Slot::Steel,
    ),
    (
        &[(-1., 0.5), (-1., 0.), (-0.94, 0.)],
        Vec3::new(-1., -0.4, 0.),
        Slot::Steel,
    ),
    (
        &[(-0.94, 0.), (0., 0.), (0.94, 0.)],
        Vec3::NEG_Y,
        Slot::SkiBase,
    ),
];

fn skis(m: &mut Maker<'_>, design: Design) {
    let choice = m.choice(Part::Skis);
    let [main, second, trim] = choice.dyes.map(|d| d.linear());
    let plastic = |colours| Material::new(colours, Weave::Smooth).gloss(0.4);
    m.paint(Slot::SkiTop, Material::of(choice, Weave::Smooth).gloss(0.5));
    m.paint(Slot::SkiSide, plastic([trim, RUBBER, trim]));
    m.paint(Slot::SkiBase, plastic([RUBBER, second, main]));
    m.paint(Slot::Binding, plastic([RUBBER, main, trim]));
    let steel = Material::plain(STEEL, Weave::Smooth);
    m.paint(Slot::Steel, steel.gloss(0.85).metal(1.));

    let (tail, tip) = (m.ski.tail() as f32, m.ski.tip() as f32);
    let rows = m.n(46);
    let stations: Vec<f32> = (0..rows)
        .map(|i| {
            let u = i as f32 / (rows - 1) as f32;
            // Denser toward the round ends.
            let u = u - 0.14 * (TAU * u).sin();
            mix(tail + 0.0015, tip - 0.0015, u)
        })
        .collect();
    let mut s = Surface::default();
    for (side, out) in SIDES.into_iter().enumerate() {
        let middle = m.skeleton.bind[Bone::ski_bone(side, 3).idx()].p.x as f32;
        for (points, facing, slot) in STRIPS {
            s.sheet(rows, points.len(), facing, |r, c| {
                let z = stations[r];
                let half = (m.ski.half_width(f64::from(z)) as f32).max(0.004);
                let thick = m.ski.thickness(f64::from(z)) as f32;
                let (x, y) = points[c];
                let x = x * half;
                let edge = 0.0022_f32.min(thick * 0.4);
                let high = if y > 0.5 {
                    mix(edge, thick, (y - 0.5) * 2.)
                } else {
                    edge * y * 2.
                };
                let (second, trim) = if slot == Slot::SkiTop {
                    design(&Place {
                        s: z,
                        x: x * out,
                        half,
                        tail,
                        tip,
                    })
                } else {
                    // The base has a stripe of colour at both ends.
                    let end = (z - tip + 0.45).max(tail + 0.4 - z);
                    (end.min(0.55 * half - x.abs()), -0.2)
                };
                Node::new(Vec3::new(middle + x, high, z), slot, hold(m, side, z))
                    .cloth(x * out, z)
                    .panels(second, trim)
                    .snow(if slot == Slot::SkiTop { 0.85 } else { 0.1 })
            });
        }
        binding(m, &mut s, side);
    }
    m.add(&s);
}

/// Toe piece, heel piece and plate, on the ski and not on the boot, so that
/// they stay behind when the ski comes off.
fn binding(m: &Maker<'_>, s: &mut Surface, side: usize) {
    const BLACK: [f32; 2] = [-0.2, -0.2];
    const MAIN: [f32; 2] = [0.2, -0.2];
    const TRIM: [f32; 2] = [-0.2, 0.2];
    let bone = Bone::ski_bone(side, 3);
    let on = Hold::one(bone);
    // The ankle lies a little behind the middle of the ski.
    let middle = m.skeleton.bind[bone.idx()].p.x as f32;
    let ankle = m.skeleton.bind[Bone::BootL.idx()].p.z as f32;
    let at = |x: f32, y: f32, z: f32| Vec3::new(middle + x, y, ankle + z);
    let waist = (m.ski.half_width(0.) as f32).min(0.046);
    #[rustfmt::skip]
    let mut blocks = vec![
        // Plate, toe piece and its cap; heel piece, lever and cup.
        (at(0., 0.0265, 0.045), Vec3::new(waist * 0.82, 0.0115, 0.200), 0., BLACK),
        (at(0., 0.050, 0.232), Vec3::new(0.030, 0.024, 0.036), 0.12, MAIN),
        (at(0., 0.070, 0.222), Vec3::new(0.020, 0.010, 0.026), 0.22, TRIM),
        (at(0., 0.055, -0.150), Vec3::new(0.030, 0.032, 0.036), -0.10, MAIN),
        (at(0., 0.080, -0.170), Vec3::new(0.017, 0.009, 0.042), -0.55, TRIM),
        (at(0., 0.062, -0.116), Vec3::new(0.034, 0.010, 0.012), 0., BLACK),
    ];
    if m.detail == Detail::Near {
        for sign in SIDES {
            // The wings that hold the toe.
            let half = Vec3::new(0.0085, 0.010, 0.024);
            blocks.push((at(sign * 0.034, 0.055, 0.206), half, 0., BLACK));
            // Brakes, folded up along the ski.
            let wire = [
                (at(sign * (waist + 0.006), 0.026, -0.060), 0.0028),
                (at(sign * (waist + 0.012), 0.030, -0.140), 0.0028),
                (at(sign * (waist + 0.013), 0.032, -0.180), 0.0030),
            ];
            s.cord(&wire, Vec3::Y, 1., 6, |_, _| {
                Node::new(Vec3::ZERO, Slot::Steel, on)
            });
            let pad = [
                (at(sign * (waist + 0.013), 0.032, -0.176), 0.006),
                (at(sign * (waist + 0.013), 0.036, -0.225), 0.0075),
            ];
            s.cord(&pad, Vec3::Y, 1.6, 7, |_, _| {
                Node::new(Vec3::ZERO, Slot::Binding, on)
            });
        }
    }
    for (centre, half, lean, [second, trim]) in blocks {
        let turn = Quat::from_rotation_x(lean);
        s.lump(centre, turn, half, 0.45, [m.n(6), m.n(12)], |_| {
            Node::new(Vec3::ZERO, Slot::Binding, on)
                .panels(second, trim)
                .snow(0.6)
        });
    }
}
