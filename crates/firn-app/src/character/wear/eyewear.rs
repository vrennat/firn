//! Goggles and glasses.

use super::cloth::{Node, Surface, mix, step};
use super::figure::SIDES;
use super::head::{Head, fold};
use super::headwear;
use super::material::{Material, RUBBER, Slot, Weave, shade};
use super::{Maker, Style};
use crate::character::look::Part;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

struct Goggles {
    /// Half width and height of the lens, m, and where its middle is.
    half: [f32; 2],
    middle: Vec3,
    /// 1 is round, smaller is more of a box.
    square: f32,
    /// How far the middle stands out over the sides, m.
    bulge: f32,
    /// Width of the frame around the lens, m.
    rim: f32,
    /// Depth of frame and foam, m.
    deep: f32,
}

const SHIELD: Goggles = Goggles {
    half: [0.084, 0.043],
    middle: Vec3::new(0., 0.066, 0.127),
    square: 0.62,
    bulge: 0.040,
    rim: 0.0045,
    deep: 0.034,
};
const CLASSIC: Goggles = Goggles {
    half: [0.074, 0.036],
    middle: Vec3::new(0., 0.066, 0.123),
    square: 0.72,
    bulge: 0.030,
    rim: 0.0115,
    deep: 0.032,
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Shield",
        make: |m| goggles(m, &SHIELD, false),
    },
    Style {
        name: "Classic",
        make: |m| goggles(m, &CLASSIC, false),
    },
    Style {
        name: "Shades",
        make: shades,
    },
    Style {
        name: "Goggles up",
        make: |m| goggles(m, &SHIELD, true),
    },
    Style {
        name: "None",
        make: super::nothing,
    },
];

pub(super) fn shows_eyes(style: u8) -> bool {
    style >= 2
}

fn paint(m: &mut Maker<'_>) {
    let choice = m.choice(Part::Eyewear);
    let [lens, frame, strap] = choice.dyes.map(|d| d.linear());
    m.paint(
        Slot::Lens,
        Material::new([lens, shade(lens, 0.4), lens], Weave::Mirror),
    );
    m.paint(
        Slot::Frame,
        Material::new([frame, RUBBER, frame], Weave::Smooth).gloss(0.45),
    );
    m.paint(
        Slot::Strap,
        Material::new([strap, frame, RUBBER], Weave::Shell).folds(0.),
    );
}

fn goggles(m: &mut Maker<'_>, g: &Goggles, up: bool) {
    paint(m);
    let h = Head::new(m);
    let mut s = Surface::default();
    let dome = headwear::outside(m);
    // Worn up, they rest on the hat.
    let (tilt, middle) = if up {
        let rest = dome.at(0., 0.62) + dome.out(0., 0.62) * 0.030;
        (Quat::from_rotation_x(-0.62), rest)
    } else {
        (Quat::IDENTITY, g.middle)
    };
    let cols = m.n(44);
    let square = |v: f32| v.signum() * v.abs().powf(g.square);
    // The outline, larger or smaller by `grow`, on a curved front.
    let outline = |a: f32, share: f32, grow: f32, back: f32| {
        let (si, co) = a.sin_cos();
        let mut x = square(si) * (g.half[0] * share + grow);
        let mut y = square(co) * (g.half[1] * share + grow);
        // Room for the nose, and a drop toward the cheeks.
        let nose = (-(x / 0.019).powi(2)).exp();
        if co < 0. {
            y += 0.021 * nose * share * share;
            y -= 0.004 * step(0.02, 0.05, x.abs()) * share;
        }
        x *= 1. - 0.10 * step(0., -0.03, y);
        let round = (x / g.half[0]).powi(2);
        let z = -g.bulge * round - 0.010 * (y / g.half[1]).powi(2) - back;
        middle + tilt * Vec3::new(x, y, z)
    };
    // Foam, frame, lip.
    let rows: [(f32, f32, f32); 5] = [
        (-0.002, g.deep, 0.5),
        (g.rim * 0.5, g.deep * 0.55, 0.8),
        (g.rim, g.deep * 0.30, 1.),
        (g.rim * 0.9, -0.001, 1.),
        (0., -0.002, 1.),
    ];
    s.tube(5, cols, |r, a| {
        let (grow, back, open) = rows[r];
        Node::new(h.to(outline(a, 1., grow, back)), Slot::Frame, h.hold())
            .panels(if r < 2 { 0.2 } else { -0.2 }, -0.2)
            .open(open)
            .snow(if r == 2 { 0.5 } else { 0.1 })
    });
    let rings = m.n(7);
    let mut lens = Surface::default();
    let sheet = lens.tube(rings, cols, |r, a| {
        let share = 1. - r as f32 / rings as f32;
        let p = outline(a, share, 0., 0.0025 - 0.004 * (1. - share * share));
        Node::new(h.to(p), Slot::Lens, h.hold())
            .cloth(a.sin() * share, a.cos() * share)
            .snow(0.12)
    });
    let inner: Vec<_> = sheet.row(rings - 1).take(cols).collect();
    lens.cap(&inner, tilt * Vec3::Z, 0.0002);
    s.join(&lens);
    // The strap goes around whatever is on the head, or under the hood.
    let head = m.choice(Part::Headwear).style;
    let hidden = head == headwear::HOOD && !up;
    let n = m.n(35).max(17);
    let start = if up { 0.80 } else { 0.86 };
    let path: Vec<_> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32 * 2. - 1.;
            let lon = PI + t * (PI - start);
            let away = fold(lon).abs();
            let near = step(start + 0.55, start, away);
            let back = step(1.2, 2.8, away);
            let lat = if up {
                let raised = mix(0.62 * away.cos().max(0.), -0.10, back);
                // Keep the strap up on the folded brim at the temple.
                if matches!(head, 2 | 3) {
                    raised.max(dome.level(headwear::knit_edge(lon) + 0.022))
                } else {
                    raised
                }
            } else {
                dome.level(mix(g.middle.y, g.middle.y - 0.012, back))
            };
            let (at, out) = (dome.at(lon, lat), dome.out(lon, lat));
            let side = if t < 0. { FRAC_PI_2 } else { -FRAC_PI_2 };
            let hinge = outline(side, 1., g.rim * 0.6, g.deep * 0.5);
            let p = (at + out * 0.0038).lerp(hinge, near * near);
            (h.to(p), out)
        })
        .collect();
    if !hidden {
        let wide = g.half[1] * 1.02;
        s.strap(
            &path,
            |t| mix(wide * 0.8, wide, step(0., 0.12, t.min(1. - t))) * h.size,
            0.003,
            |r| {
                let t = r as f32 / (n - 1) as f32;
                Node::new(Vec3::ZERO, Slot::Strap, h.hold())
                    .panels((0.02 - (t - 0.5).abs()) * 0.4, -0.2)
                    .snow(0.4)
            },
        );
    }
    if m.small() {
        // Clips between frame and strap.
        for sign in SIDES {
            let at = outline(sign * FRAC_PI_2, 1., g.rim, g.deep * 0.42);
            s.lump(
                h.to(at + tilt * Vec3::new(sign * 0.001, 0., -0.004)),
                tilt * Quat::from_rotation_y(sign * 1.05),
                Vec3::new(0.012, 0.017, 0.005) * h.size,
                0.5,
                [5, 8],
                |_| Node::new(Vec3::ZERO, Slot::Frame, h.hold()).snow(0.2),
            );
        }
    }
    m.add(&s);
}

fn shades(m: &mut Maker<'_>) {
    paint(m);
    let h = Head::new(m);
    let mut s = Surface::default();
    let cols = m.n(18);
    for sign in SIDES {
        let middle = Vec3::new(sign * 0.034, 0.063, 0.0985);
        let turn = Quat::from_rotation_y(sign * 0.24);
        let at = |a: f32, share: f32, out: f32| {
            let square = |v: f32| v.signum() * v.abs().powf(0.75);
            let (si, co) = a.sin_cos();
            let p = Vec2::new(square(si) * 0.0285, square(co) * 0.0215) * share;
            let lift = 0.003 * (1. - share * share);
            let droop = 0.004 * (p.x * sign / 0.0285).max(0.);
            middle + turn * Vec3::new(p.x, p.y - droop, out + lift)
        };
        let rows = [
            (0.96, -0.005),
            (1.13, -0.004),
            (1.13, 0.0015),
            (0.98, 0.002),
        ];
        s.tube(4, cols, |r, a| {
            let (share, out) = rows[r];
            Node::new(h.to(at(a, share, out)), Slot::Frame, h.hold()).snow(0.)
        });
        let rings = m.n(4);
        let mut lens = Surface::default();
        let grid = lens.tube(rings, cols, |r, a| {
            let share = 1. - r as f32 / rings as f32;
            Node::new(h.to(at(a, share, 0.0005)), Slot::Lens, h.hold())
                .cloth(a.sin() * share * 0.5, a.cos() * share * 0.6)
                .snow(0.)
        });
        let inner: Vec<_> = grid.row(rings - 1).take(cols).collect();
        lens.cap(&inner, turn * Vec3::Z, 0.0001);
        s.join(&lens);
        let arm = [
            (Vec3::new(sign * 0.063, 0.070, 0.088), 0.0034),
            (Vec3::new(sign * 0.077, 0.070, 0.045), 0.0032),
            (Vec3::new(sign * 0.081, 0.068, 0.000), 0.0030),
            (Vec3::new(sign * 0.080, 0.056, -0.020), 0.0028),
        ];
        let arm = arm.map(|(p, r)| (h.to(p), r * h.size));
        s.cord(&arm, Vec3::Y, 1.6, m.n(7), |_, _| {
            Node::new(Vec3::ZERO, Slot::Frame, h.hold()).snow(0.)
        });
    }
    let bridge = [-0.010, 0., 0.010].map(|x: f32| {
        let p = Vec3::new(x, 0.069 - 14. * x * x, 0.1035);
        (h.to(p), 0.0028 * h.size)
    });
    s.cord(&bridge, Vec3::Y, 1., 6, |_, _| {
        Node::new(Vec3::ZERO, Slot::Frame, h.hold()).snow(0.)
    });
    m.add(&s);
}
