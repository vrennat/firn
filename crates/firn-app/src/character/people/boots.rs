//! Ski boots: a hard shell with an overlap, a cuff, buckles and a sole. They
//! keep the size of the simulation whoever wears them, and give nowhere.

use super::body::{Form, Hold, SIDES};
use super::field::{blend, block, bump, carve, egg, limb, step};
use super::material::{Material, RUBBER, STEEL, Slot, Weave, shade};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::TAU;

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
    let plastic = |colours| Material::new(colours, Weave::Smooth).gloss(0.45);
    vec![
        (Slot::BootShell, plastic([shell, RUBBER, cuff])),
        (Slot::BootCuff, plastic([cuff, RUBBER, shell])),
        (
            Slot::Buckle,
            plastic([buckle, shade(STEEL, 0.6), RUBBER])
                .gloss(0.6)
                .metal(0.55),
        ),
    ]
}

/// The lower shell in its own frame: x outward, y over the snow, z from the
/// ankle to the toe.
fn shell(q: Vec3) -> f32 {
    let toe = egg(
        q,
        Vec3::new(-0.003, 0.074, 0.128),
        Vec3::new(0.050, 0.040, 0.072),
    );
    let ball = block(
        q - Vec3::new(0.001, 0.080, 0.085),
        Vec3::new(0.050, 0.035, 0.072),
        0.030,
    );
    let mid = block(
        q - Vec3::new(0.000, 0.094, 0.000),
        Vec3::new(0.046, 0.046, 0.088),
        0.034,
    );
    let heel = egg(
        q,
        Vec3::new(0., 0.092, -0.060),
        Vec3::new(0.041, 0.056, 0.052),
    );
    let instep = limb(
        q,
        Vec3::new(0., 0.094, 0.098),
        Vec3::new(0., 0.172, 0.018),
        0.036,
        0.050,
    );
    let ankle = limb(
        q,
        Vec3::new(0., 0.12, -0.022),
        Vec3::new(0., 0.235, 0.),
        0.054,
        0.053,
    );
    let mut d = blend(toe, ball, 0.02);
    d = blend(d, mid, 0.02);
    d = blend(d, heel, 0.02);
    d = blend(d, instep, 0.025);
    d = blend(d, ankle, 0.03);
    // One side of the shell laps over the other.
    let lap = q.x - 0.012 + 0.10 * (q.z - 0.05);
    d -= 0.0035 * step(0.003, -0.003, lap) * step(0.088, 0.100, q.y);
    // A rib round the toe and one along the outside.
    d -= 0.0022 * bump((q.y - 0.066) / 0.006) + 0.0015 * bump((q.y - 0.105 - 0.25 * q.z) / 0.005);
    // Welt and sole.
    let long = if q.z > 0.02 { 0.0 } else { 0.004 };
    let sole = block(
        q - Vec3::new(0., 0.050, 0.043),
        Vec3::new(0.0365 - long, 0.0105, 0.153),
        0.007,
    );
    let arch = bump((q.z - 0.02) / 0.05) * 0.009;
    let sole = carve(sole, 0.040 + arch - q.y, 0.004);
    blend(d.max(0.052 - q.y), sole, 0.004)
}

fn make(w: &Wearer) -> Piece {
    let form = w.form;
    let (gap, target) = match w.detail {
        Detail::Close => (0.0098, 860),
        Detail::Near => (0.012, 520),
        Detail::Middle => (0.018, 330),
        Detail::Far => (0.03, 120),
    };
    let x = lines(-0.075, 0.075, |_| gap);
    let y = lines(0.032, 0.196, |_| gap * 0.85);
    let z = lines(-0.13, 0.215, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &shell);
    skin.cut(&shell, &|q| q.y - 0.176);
    skin.thin(target, |_| 1.);
    skin.rest(&shell);
    let mut out = Piece::default();
    for (side, s) in SIDES.into_iter().enumerate() {
        let foot = [Bone::BootL, Bone::BootR][side];
        let place = |q: Vec3| {
            // Toes a trace outward.
            let q = Vec3::new(q.x + 0.035 * q.z.max(0.), q.y, q.z);
            form.ankle[side] * Vec3::new(1., 0., 1.) + Vec3::new(q.x * s, q.y, q.z)
        };
        let way = |n: Vec3| Vec3::new(n.x * s, n.y, n.z);
        let hold = |q: Vec3| {
            // The cloth above the ankle was cut before sizing.
            let shin = form.shin(0.14 + (q.y - 0.14) / form.scale);
            Hold::of(&[
                ([Bone::ShankL, Bone::ShankR][side], shin),
                (foot, 1. - shin),
            ])
        };
        let hard = |q: Vec3, n: Vec3, slot: Slot| {
            let mut c = Corner::new(place(q), way(n), slot, hold(q));
            c.snow = 0.45;
            c.open = (0.55 + 0.45 * step(0.04, 0.12, q.y)).min(1.) * (0.8 + 0.2 * n.y);
            c
        };
        let lower = Piece::from_skin(
            &skin,
            |_| 0,
            &[10.],
            |q, n, _| {
                let mut c = hard(q, n, Slot::BootShell);
                // Black sole.
                c.second = (0.060 - q.y).max(-0.2);
                let lap = q.x - 0.012 + 0.10 * (q.z - 0.05);
                c.seam = if q.y > 0.095 { lap } else { 0.2 };
                c
            },
        );
        out.add(lower);
        // The hinged cuff flares over the heel. Turn the bottom edge
        // underneath so it casts a narrow shadow across the lower shell.
        let cols = match w.detail {
            Detail::Close => 24,
            Detail::Near => 16,
            Detail::Middle => 10,
            Detail::Far => 7,
        };
        let mut sleeve = Piece::default();
        // Height, half width, half depth, centre from the ankle.
        let rings = [
            (0.129, 0.047, 0.055, -0.018),
            (0.126, 0.058, 0.072, -0.018),
            (0.134, 0.059, 0.072, -0.017),
            (0.175, 0.055, 0.063, -0.008),
            (0.236, 0.051, 0.054, 0.002),
            (0.300, 0.050, 0.053, 0.009),
        ];
        for (r, (y, width, depth, z)) in rings.into_iter().enumerate() {
            if !w.detail.small() && (r == 0 || r == 2 || r == 4) {
                continue;
            }
            for k in 0..=cols {
                let a = (k % cols) as f32 / cols as f32 * TAU;
                let (x, front) = a.sin_cos();
                let rise = 0.021 * front.max(0.) * step(0.18, 0.14, y);
                let q = Vec3::new(width * x, y + rise, z + depth * front);
                let n = Vec3::new(x, [-1., -0.55, 0.12, 0.09, 0., 0.][r], front).normalize();
                let mut c = hard(q, n, Slot::BootCuff);
                c.cloth = Vec2::new(a * 0.06, y);
                c.second = 0.133 - y;
                c.open *= if r == 0 { 0.4 } else { 0.85 };
                sleeve.push(c);
            }
        }
        let across = cols as u32 + 1;
        for r in 0..sleeve.corners.len() as u32 / across - 1 {
            for k in 0..across - 1 {
                let (a, b) = (r * across + k, (r + 1) * across + k);
                sleeve.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
            }
        }
        out.add(sleeve);
        if !w.detail.small() {
            continue;
        }
        // The hard edge of the shell stands out over the rubber sole.
        let edge: Vec<_> = (0..cols)
            .map(|i| {
                let (x, z) = (TAU * i as f32 / cols as f32).sin_cos();
                let round = |a: f32| a.signum() * a.abs().sqrt();
                Vec3::new(0.047 * round(x), 0.064, 0.043 + 0.154 * round(z))
            })
            .collect();
        out.band(
            &shell,
            &edge,
            |_| 0.004,
            0.003,
            true,
            |q, n, _| hard(q, n, Slot::BootCuff),
        );

        // Two straps follow the instep. The catch is on the inside.
        for (y, z, slope) in [(0.124, 0.127, 0.23), (0.162, 0.078, 0.76)] {
            let along = |x: f32| Vec3::new(x, y - 14. * x * x, z - 8. * x * x);
            let strap: [Vec3; 13] = std::array::from_fn(|i| along((i as f32 - 6.) * 0.008));
            out.band(
                &shell,
                &strap,
                |_| 0.010,
                0.005,
                false,
                |q, n, _| {
                    let mut c = hard(q, n, Slot::BootCuff);
                    c.seam = 0.006 - (q.z - z).abs();
                    c
                },
            );
            // A metal lever stands proud of the strap on its hinge.
            for (x, half, lift, dark) in [
                (-0.030, [0.011, 0.012, 0.003], 0.005, true),
                (0.029, [0.006, 0.013, 0.005], 0.006, true),
                (0.008, [0.019, 0.008, 0.003], 0.010, false),
            ] {
                let (at, n) = super::net::settle(&shell, along(x), 0.05);
                let across = Vec3::new(0., slope, -1.).cross(n).normalize_or(Vec3::X);
                let turn = Quat::from_mat3(&glam::Mat3::from_cols(across, n.cross(across), n));
                out.brick(
                    at + n * lift,
                    turn,
                    Vec3::from_array(half),
                    0.0016,
                    |q, n| {
                        let mut c = hard(q, n, Slot::Buckle);
                        c.second = if dark { 0.2 } else { -0.2 };
                        c
                    },
                );
            }
        }
    }
    out
}
