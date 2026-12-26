//! Ski boots: a hard shell with an overlap, a cuff, buckles and a sole. They
//! keep the size of the simulation whoever wears them, and give nowhere.

use super::body::{Form, Hold, SIDES};
use super::field::{Tube, blend, block, bump, carve, curve, egg, limb, step};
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
    let y = lines(0.032, 0.235, |_| gap * 0.85);
    let z = lines(-0.13, 0.215, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &shell);
    skin.cut(&shell, &|q| q.y - 0.222);
    skin.thin(target, |_| 1.);
    skin.rest(&shell);
    let cuff = cuff();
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
            let shin = form.shin(q.y);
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
                c.hold = Hold::one(foot);
                // Black sole.
                c.second = (0.060 - q.y).max(-0.2);
                let lap = q.x - 0.012 + 0.10 * (q.z - 0.05);
                c.seam = if q.y > 0.095 { lap } else { 0.2 };
                c
            },
        );
        out.add(lower);
        // The cuff, open at the top, with the liner in it.
        let (rows, cols) = match w.detail {
            Detail::Close => (9, 28),
            Detail::Near => (7, 20),
            Detail::Middle => (5, 12),
            Detail::Far => (3, 7),
        };
        let mut sleeve = Piece::default();
        for r in 0..rows + 2 {
            let t = r.min(rows - 1) as f32 / (rows - 1) as f32;
            for k in 0..=cols {
                let a = k as f32 / cols as f32 * TAU;
                let inner = if r >= rows { 0.007 } else { 0. };
                let low = if r == rows + 1 { 0.05 } else { 0. };
                let p = cuff.point((t * cuff.length - low).max(0.), a);
                let axis = cuff.point(t * cuff.length, a + TAU / 2.);
                let level = (p - (p + axis) * 0.5).with_y(0.).normalize_or(Vec3::Z);
                let q = p - level * inner;
                let n = if r > rows {
                    -level
                } else if r == rows {
                    Vec3::Y
                } else {
                    level
                };
                let slot = if r >= rows {
                    Slot::Lining
                } else {
                    Slot::BootCuff
                };
                let mut c = hard(q, n, slot);
                c.cloth = Vec2::new(a * 0.07, q.y);
                c.seam = (q.x - 0.016).abs() + if q.z > 0. { 0. } else { 0.2 };
                c.open *= 0.7;
                sleeve.push(c);
            }
        }
        let across = cols as u32 + 1;
        for r in 0..rows as u32 + 1 {
            for k in 0..across - 1 {
                let (a, b) = (r * across + k, (r + 1) * across + k);
                sleeve.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
            }
        }
        out.add(sleeve);
        if !w.detail.small() {
            continue;
        }
        // Buckles: a ladder on the outside, a lever that folds over the front.
        const BUCKLES: [(f32, f32, f32, bool); 3] = [
            (0.104, 0.102, -0.55, true),
            (0.146, 0.062, -0.75, true),
            (0.262, 0.074, -0.12, false),
        ];
        for (y, z, lean, on_shell) in BUCKLES {
            let field = |q: Vec3| if on_shell { shell(q) } else { cuff.away(q) };
            let mut part = Piece::default();
            // A band of plastic from the lever to its catch.
            let strap: Vec<Vec3> = (0..7)
                .map(|i| {
                    let x = 0.034 - 0.011 * i as f32;
                    Vec3::new(x, y - 0.45 * x.abs() * lean.abs(), z - 0.9 * x.abs())
                })
                .collect();
            part.band(
                &field,
                &strap,
                |_| 0.0068,
                0.0032,
                false,
                |q, n, _| {
                    let mut c = hard(q, n, Slot::Buckle);
                    if on_shell {
                        c.hold = Hold::one(foot);
                    }
                    c.trim = 0.2;
                    c
                },
            );
            for (dx, half, lift, slot) in [
                (0.026, Vec3::new(0.021, 0.0095, 0.0035), 0.004, Slot::Buckle),
                (
                    -0.026,
                    Vec3::new(0.017, 0.0080, 0.0028),
                    0.0022,
                    Slot::Buckle,
                ),
            ] {
                let near = Vec3::new(dx, y - 0.45 * dx.abs() * lean.abs(), z - 0.9 * dx.abs());
                let (at, n) = super::net::settle(&field, near, 0.05);
                let up = Vec3::new(0., lean.cos(), lean.sin());
                let across = up.cross(n).normalize_or(Vec3::X);
                let up = n.cross(across);
                let turn = Quat::from_mat3(&glam::Mat3::from_cols(across, up, n));
                part.brick(at + n * lift, turn, half, 0.0018, |q, n| {
                    let mut c = hard(q, n, slot);
                    if on_shell {
                        c.hold = Hold::one(foot);
                    }
                    c.open = 1.;
                    c
                });
            }
            out.add(part);
        }
        // The strap round the top of the cuff.
        let ring: Vec<Vec3> = (0..18)
            .map(|k| cuff.point(cuff.length - 0.024, k as f32 / 18. * TAU))
            .collect();
        out.band(
            &|q| cuff.away(q),
            &ring,
            |_| 0.017,
            0.0035,
            true,
            |q, n, _| hard(q, n, Slot::Zip),
        );
    }
    out
}

fn cuff() -> Tube {
    let side = [(0., 0.0545), (0.05, 0.0565), (0.14, 0.0585), (0.22, 0.0635)];
    let front = [(0., 0.070), (0.05, 0.074), (0.14, 0.072), (0.22, 0.074)];
    let back = [(0., 0.074), (0.05, 0.075), (0.14, 0.074), (0.22, 0.078)];
    Tube::new(
        [Vec3::new(0., 0.128, -0.012), Vec3::new(0., 0.345, 0.004)],
        [Vec3::Z, Vec3::X],
        14,
        |_| Vec2::ZERO,
        |a, angle| {
            let (si, co) = angle.sin_cos();
            let deep = curve(if co > 0. { &front } else { &back }, a);
            let wide = curve(&side, a);
            ((si / wide).powi(2) + (co / deep).powi(2)).powf(-0.5)
        },
    )
}
