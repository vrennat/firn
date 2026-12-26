//! What covers the lower face, and the face itself.

use super::cloth::{Node, Surface, curve, mix, noise, step};
use super::head::{Head, fold, head};
use super::material::{Material, Slot, Weave, shade};
use super::{Maker, Style, eyewear};
use crate::character::look::Part;
use glam::{Vec2, Vec3};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Bare",
        make: |m| bare(m),
    },
    Style {
        name: "Beard",
        make: |m| {
            bare(m);
            beard(m, 0.013, 0.030);
        },
    },
    Style {
        name: "Buff",
        make: |m| {
            bare(m);
            buff(m);
        },
    },
    Style {
        name: "Balaclava",
        make: |m| {
            bare(m);
            balaclava(m);
        },
    },
    Style {
        name: "Stubble",
        make: |m| {
            bare(m);
            beard(m, 0.0022, 0.);
        },
    },
];

fn bare(m: &mut Maker<'_>) {
    m.paint(
        Slot::Eye,
        Material::new(
            [
                [0.52, 0.51, 0.49],
                [0.12, 0.072, 0.036],
                [0.010, 0.008, 0.007],
            ],
            Weave::Smooth,
        )
        .gloss(0.78),
    );
    let eyes = eyewear::shows_eyes(m.choice(Part::Eyewear).style);
    head(m, eyes);
}

fn beard(m: &mut Maker<'_>, thick: f32, long: f32) {
    let h = Head::new(m);
    let mut s = Surface::default();
    let hair = m.choice(Part::Hair).dyes[0].linear();
    let skin = m.table[Slot::Skin as usize].main();
    // Stubble lets the skin through.
    let colour = if long > 0. {
        hair
    } else {
        std::array::from_fn(|i| mix(skin[i], hair[i], 0.42))
    };
    m.paint(
        Slot::Face,
        Material::new([colour, shade(colour, 0.7), colour], Weave::Hair).gloss(0.15),
    );
    let (rows, cols) = (m.n(14), m.n(30));
    s.sheet(rows, cols, Vec3::Z, |r, c| {
        let v = r as f32 / (rows - 1) as f32;
        let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
        let a = u * 1.62;
        // Up to the ears at the sides, under the nose in front.
        let top = curve(
            &[
                (0., 0.015),
                (0.20, 0.011),
                (0.42, -0.008),
                (0.75, 0.012),
                (1., 0.052),
            ],
            u.abs(),
        );
        let y = mix(-0.054, top, v);
        let edge = step(0., 0.18, v)
            .min(step(1., 0.78, v))
            .min(step(1., 0.92, u.abs()));
        // Moustache overhangs the upper lip; only a subtle lower-lip seam shows.
        let mouth =
            0.68 * step(0.007, 0.002, (y + 0.0085).abs()) * step(0.020, 0.011, (a * 0.09).abs());
        let tuft = noise(Vec2::new(a * 16., y * 160.)) - 0.4;
        let full = edge * (1. - mouth);
        let lift = -0.0015 + full * (thick + 0.0018) + full * tuft * thick * 0.38;
        let mut p = h.face(y, a, lift);
        p.y -= long * step(0.35, 0., v) * a.cos().max(0.) * 0.8;
        p.z -= long * 0.25 * step(0.3, 0., v);
        Node::new(h.to(p), Slot::Face, h.hold())
            .cloth(a * 0.08, y)
            .panels(tuft * 0.004 - 0.001, -0.2)
            .snow(0.6)
            .open(mix(0.55, 1., v))
    });
    m.add(&s);
}

/// A tube of cloth from the collar over the nose.
fn buff(m: &mut Maker<'_>) {
    let choice = m.choice(Part::Face);
    let [main, second, _] = choice.dyes.map(|d| d.linear());
    m.paint(
        Slot::Face,
        Material::new([main, second, shade(second, 0.8)], Weave::Knit)
            .pattern(choice.pattern)
            .folds(0.007),
    );
    let mut s = Surface::default();
    cloth(m, &mut s, |a| {
        let front = step(1.7, 0.6, fold(a).abs());
        mix(0.004, 0.046, front)
    });
    m.add(&s);
}

fn cloth(m: &Maker<'_>, s: &mut Surface, top: impl Fn(f32) -> f32) {
    let h = Head::new(m);
    let (rows, cols) = (m.n(18), m.n(30));
    let low = -0.135;
    let grid = s.tube(rows, cols, |r, a| {
        let v = r as f32 / (rows - 1) as f32;
        let y = mix(low, top(a), v);
        let p = lower(&h, y, a);
        let rolls = 0.0035 * step(-0.03, -0.08, y) * (y * 210. + a.sin()).sin();
        let out = Vec3::new(a.sin(), 0., a.cos());
        Node::new(h.to(p + out * rolls), Slot::Face, h.neck_hold(y))
            .cloth(a * 0.08, y)
            .panels(-0.035 - y, 0.004 - (y - top(a) + 0.008).abs())
            .crease(0.55 + 0.4 * step(-0.02, -0.06, y))
            .snow(0.35)
            .open(mix(0.6, 1., v))
    });
    let last: Vec<_> = grid.row(rows - 1).collect();
    s.lip(&last, Vec3::NEG_Y, 0.024, 0.0055, Slot::Face);
}

/// Cloth over nose, chin and neck: flatter than what is under it.
fn lower(h: &Head, y: f32, a: f32) -> Vec3 {
    let neck = step(-0.055, -0.105, y);
    let nose = curve(
        &[(0.0, 0.003), (0.022, 0.018), (0.034, 0.019), (0.055, 0.010)],
        y,
    ) * step(0., 0.02, y + 0.02);
    let mut p = h.skull.at(y.max(-0.046)).at(a);
    p.y = y;
    let bump = (-(p.x / 0.024).powi(2)).exp() * f32::from(a.cos() > 0.);
    p += h.skull.at(y.max(-0.046)).out(a) * 0.0085;
    p.z += nose * bump;
    let (si, co) = a.sin_cos();
    let around = Vec3::new(si * 0.066, y, -0.014 + co * 0.070 + 0.08 * y);
    p.lerp(around, neck * 0.85)
}

/// A hood of thin cloth with one opening for the eyes.
fn balaclava(m: &mut Maker<'_>) {
    m.paint(
        Slot::Face,
        Material::of(m.choice(Part::Face), Weave::Knit).folds(0.003),
    );
    let mut s = Surface::default();
    cloth(m, &mut s, |a| {
        let front = step(1.45, 0.95, fold(a).abs());
        mix(0.070, 0.044, front)
    });
    // The upper half, over the crown.
    let h = Head::new(m);
    let (rows, cols) = (m.n(12), m.n(30));
    let low = |a: f32| mix(0.066, 0.092, step(1.45, 0.95, fold(a).abs()));
    let grid = s.tube(rows, cols, |r, a| {
        let v = r as f32 / (rows - 1) as f32;
        let y = mix(low(a), 0.181, v * (1.5 - 0.5 * v));
        let slice = h.skull.at(y);
        let p = slice.at(a) + (slice.out(a) + Vec3::Y * v).normalize() * 0.0065;
        Node::new(h.to(p), Slot::Face, h.hold())
            .cloth(a * 0.08, y)
            .crease(0.2)
            .snow(0.5)
    });
    let top: Vec<_> = grid.row(rows - 1).take(cols).collect();
    s.cap(&top, Vec3::Y, 0.003);
    let edge: Vec<_> = grid.row(0).collect();
    s.lip(&edge, Vec3::Y, 0.012, 0.004, Slot::Face);
    m.add(&s);
}
