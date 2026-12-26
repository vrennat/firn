//! Goggles, before the eyes or pushed up.

use super::body::Form;
use super::field::{bump, egg, mix, step};
use super::hats::{self, helmet_away, on_head};
use super::material::{Material, Slot, Weave};
use super::sew::Piece;
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const GOGGLES: u8 = 0;
const UP: u8 = 3;
const NONE: u8 = 4;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Shield",
            like: GOGGLES,
        },
        Style {
            name: "Classic",
            like: GOGGLES,
        },
        Style {
            name: "Shades",
            like: GOGGLES,
        },
        Style {
            name: "Goggles up",
            like: UP,
        },
        Style {
            name: "None",
            like: NONE,
        },
    ],
    pieces: &[(&[Part::Headwear, Part::Eyewear], goggles)],
    paint,
};

/// Whether nobody sees the eyes.
pub fn over_eyes(w: &Wearer) -> bool {
    w.style(Part::Eyewear) == GOGGLES
}

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [lens, frame, strap] = look.part(Part::Eyewear).dyes.map(|d| d.linear());
    vec![
        (
            Slot::Lens,
            Material::new([lens, frame, strap], Weave::Mirror),
        ),
        (
            Slot::Frame,
            Material::new([frame, strap, lens], Weave::Smooth).gloss(0.3),
        ),
        (
            Slot::Strap,
            Material::new([strap, strap, frame], Weave::Knit).folds(0.),
        ),
    ]
}

/// A point of the lens. `u` goes across from -1 to 1, `v` up; `lift` out.
fn lens(u: f32, v: f32, lift: f32) -> (Vec3, Vec3) {
    let a = u * 1.10;
    let (s, c) = a.sin_cos();
    let r = 0.1010 - 0.0075 * v * v;
    let n = Vec3::new(s, 0.15 * v, c).normalize();
    let p = Vec3::new(s * r * 0.965, 1.7285 + 0.0435 * v, 0.0185 + c * r * 1.03);
    (p + n * lift, n)
}

/// The outline of the lens: a rounded bar with a notch for the nose.
fn outline(a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    let q = Vec2::new(s, c);
    let k = (q.x.abs().powf(2.8) + q.y.abs().powf(2.8)).powf(-1. / 2.8);
    let mut q = q * k;
    if q.y < 0. {
        q.y *= 1. - 0.42 * bump(q.x / 0.30) - 0.10 * step(0.55, 1., q.x.abs());
    } else {
        q.y *= 1. - 0.05 * bump(q.x / 0.5);
    }
    q
}

fn goggles(w: &Wearer) -> Piece {
    let style = w.style(Part::Eyewear);
    if style == NONE {
        return Piece::default();
    }
    let hat = hats::worn(w);
    let (rings, cols) = match w.detail {
        Detail::Close => (4, 36),
        Detail::Near => (3, 26),
        Detail::Middle => (2, 18),
        Detail::Far => (1, 10),
    };
    let mut out = Piece::default();
    // Glass, from the middle out.
    let (p, n) = lens(0., 0.05, 0.);
    let look = |p: Vec3, n: Vec3| {
        let mut c = on_head(p, n, Slot::Lens);
        c.snow = 0.12;
        c
    };
    let centre = out.push(look(p, n));
    for r in 1..=rings {
        let t = r as f32 / rings as f32;
        for k in 0..cols {
            let q = outline(k as f32 / cols as f32 * TAU) * t;
            let (p, n) = lens(q.x * 0.97, mix(0.05, q.y, t) * 0.97, 0.);
            out.push(look(p, n));
        }
    }
    let id = |r: usize, k: usize| centre + 1 + ((r - 1) * cols + k % cols) as u32;
    for k in 0..cols {
        out.tris.push([centre, id(1, k + 1), id(1, k)]);
        for r in 1..rings {
            out.tris.push([id(r, k), id(r + 1, k + 1), id(r + 1, k)]);
            out.tris.push([id(r, k), id(r, k + 1), id(r + 1, k + 1)]);
        }
    }
    // The frame: a lip over the glass, a wall, and foam against the face.
    const ROWS: [(f32, f32, f32, f32); 7] = [
        (0.945, -0.001, 0.9, -0.5),
        (0.960, 0.0045, 0.9, -0.4),
        (1.000, 0.0060, 1.0, 0.1),
        (1.045, 0.0030, 0.5, 0.9),
        (1.060, -0.0080, 0.0, 1.0),
        (1.050, -0.0085, 0.0, 1.0),
        (1.010, -0.0400, -0.1, 1.0),
    ];
    let base = out.corners.len() as u32;
    for k in 0..cols {
        let a = k as f32 / cols as f32 * TAU;
        let q = outline(a);
        for (r, (size, lift, face, wall)) in ROWS.into_iter().enumerate() {
            let (p, n) = lens(q.x * size, q.y * mix(1., size, 1.6), lift);
            let (o, _) = lens(q.x * (size + 0.1), q.y * (size + 0.1), lift);
            let away = (o - p).normalize_or(n);
            let slot = if r < 5 { Slot::Frame } else { Slot::HeadTrim };
            let mut c = on_head(p, (n * face + away * wall).normalize(), slot);
            c.open = if r < 5 { 0.95 } else { 0.4 };
            c.snow = 0.3;
            c.loose = 0.;
            out.corners.push(c);
        }
    }
    let across = ROWS.len() as u32;
    for k in 0..cols as u32 {
        let (a, b) = (base + k * across, base + (k + 1) % cols as u32 * across);
        for r in (0..across - 1).filter(|r| *r != 4) {
            out.tris.push([a + r, b + r + 1, a + r + 1]);
            out.tris.push([a + r, b + r, b + r + 1]);
        }
    }
    let up = style == UP;
    if up {
        // Turned up round the middle of the head, and out onto the hat.
        let turn = Quat::from_rotation_x(-0.66);
        let middle = Vec3::new(0., 1.750, -0.012);
        let out_by = turn * (p - middle).normalize() * if hat { 0.030 } else { -0.004 };
        for c in &mut out.corners {
            c.p = middle + turn * (c.p - middle) + out_by;
            c.n = turn * c.n;
        }
    }
    // The strap from hinge to hinge behind the head.
    let count = match w.detail {
        Detail::Close => 34,
        Detail::Near => 24,
        Detail::Middle => 12,
        Detail::Far => 7,
    };
    let from = if up { 0.78 } else { 1.02 };
    let around: Vec<Vec3> = (0..count)
        .map(|i| {
            let a = mix(from, TAU - from, i as f32 / (count - 1) as f32);
            let front = if up {
                0.062 * step(-0.6, 0.7, a.cos())
            } else {
                0.
            };
            let y = 1.7275 + 0.012 * bump((a - PI) / 1.5) + front;
            Vec3::new(a.sin() * 0.108, y, -0.012 + a.cos() * 0.135)
        })
        .collect();
    out.band(
        &|p| if hat { helmet_away(p) } else { over_hair(p) },
        &around,
        |t| {
            // It narrows to the hinges.
            mix(0.0125, 0.0195, step(0., 0.10, t.min(1. - t)))
        },
        0.0032,
        false,
        |p, n, at| {
            let mut c = on_head(p, n, Slot::Strap);
            c.cloth = Vec2::new(at.x, at.y);
            c.trim = 0.0035 - (at.x.abs() - 0.0105).abs();
            c
        },
    );
    out.sized_head(w.form)
}

/// A head with hair on it, as a strap sees it.
fn over_hair(p: Vec3) -> f32 {
    let half = Vec3::new(0.0865, 0.125, 0.1065);
    egg(p, Vec3::new(0., 1.735, -0.002), half)
}
