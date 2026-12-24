//! Hair. What hangs down follows the hair bones at the back of the head.

use super::cloth::{Hold, Node, Surface, curve, mix, noise, step};
use super::figure::SIDES;
use super::head::{Dome, Head, fold};
use super::headwear;
use super::material::{Material, Slot, Weave, shade};
use super::{Detail, Maker, Style, jacket};
use crate::character::look::Part;
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::PI;

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Short",
        make: |m| crop(m, 0.014, 0.35),
    },
    Style {
        name: "Shaved",
        make: |m| crop(m, 0.0025, 0.),
    },
    Style {
        name: "Bob",
        make: bob,
    },
    Style {
        name: "Long",
        make: long,
    },
    Style {
        name: "Ponytail",
        make: ponytail,
    },
    Style {
        name: "Braids",
        make: braids,
    },
    Style {
        name: "Curls",
        make: curls,
    },
    Style {
        name: "Locs",
        make: locs,
    },
    Style {
        name: "None",
        make: super::nothing,
    },
];

fn paint(m: &mut Maker<'_>, gloss: f32) {
    let choice = m.choice(Part::Hair);
    let [main, ends, _] = choice.dyes.map(|d| d.linear());
    m.paint(
        Slot::Hair,
        Material::new([main, ends, shade(main, 0.5)], Weave::Hair).gloss(gloss),
    );
}

/// Hair on the head itself, down to `low` at the nape. Flat under a hat, and
/// tucked in where longer hair lies over it.
fn cap(m: &Maker<'_>, s: &mut Surface, thick: f32, wild: f32, low: f32, under: bool) {
    let h = Head::new(m);
    let hidden = headwear::covers_hair(m);
    let thick = if hidden { thick.min(0.004) } else { thick };
    let wild = if hidden { 0. } else { wild };
    let dome = Dome {
        centre: Vec3::new(0., 0.078, 0.),
        half: [0.077, 0.110, 0.091, 0.101].map(|r| r + thick),
    };
    // Hairline: high in front, down before the ears, low at the nape.
    let edge = |lon: f32| {
        curve(
            &[
                (0., 0.128),
                (0.7, 0.124),
                (1.15, 0.090),
                (1.38, 0.050),
                (1.62, 0.072),
                (2.0, low),
                (PI, low - 0.012),
            ],
            fold(lon).abs(),
        )
    };
    let (rows, cols) = (m.n(15), m.n(34));
    let grid = dome.sew(&h, s, [rows, cols], edge, |lon, up, p| {
        let a = fold(lon);
        let tuft = noise(Vec2::new(a * 5. + up * 2.5 + 4., up * 7.)) - 0.45;
        let out = (p - dome.centre).normalize();
        // Swept to one side in front.
        let sweep = step(1.2, 0.2, a.abs()) * step(0., 0.25, up) * step(0.9, 0.4, up);
        let lift = (tuft * 1.6 + sweep * 1.2 * (1. + 0.4 * a.sin())) * thick * wild;
        let root = step(0.12, 0., up) * thick * 0.9;
        let tuck = if under { step(1.2, 1.6, a.abs()) } else { 0. };
        let root = mix(root, step(0.3, 0.05, up) * (0.003 + thick * 0.3), tuck);
        // The skull is squarer than an egg.
        let p = p + out * (lift - root);
        let p = if p.y < 0.176 {
            h.skull.outside(p, 0.0025)
        } else {
            p
        };
        Node::new(p, Slot::Hair, h.hold())
            .cloth(a * 0.09 + up * 0.03, up * 0.2)
            .panels(-0.2, -0.004 - tuft * 0.01)
            .snow(0.7)
            .open(mix(0.75, 1., step(0., 0.2, up)))
    });
    let rim: Vec<_> = grid.row(0).collect();
    s.lip(&rim, Vec3::Y, 0.01, 0.006, Slot::Hair);
}

fn crop(m: &mut Maker<'_>, thick: f32, wild: f32) {
    paint(m, 0.2);
    let mut s = Surface::default();
    cap(m, &mut s, thick, wild, 0.012, false);
    m.add(&s);
}

/// How far hair has to stay from the head to clear the hood.
fn clearance(m: &Maker<'_>) -> f32 {
    if jacket::hooded(m) { 0.062 } else { 0. }
}

/// Bones of hair that hangs down the back, `t` 0 at the head, 1 at the ends.
fn hang(t: f32) -> Hold {
    let k = t * 3.;
    let share = |i: f32| (1. - (k - i).abs()).max(0.);
    Hold::of(&[
        (Bone::Head, share(0.) + 0.001),
        (Bone::Hair0, share(1.)),
        (Bone::Hair1, share(2.)),
        (Bone::Hair2, share(3.)),
    ])
}

fn bob(m: &mut Maker<'_>) {
    paint(m, 0.4);
    let mut s = Surface::default();
    cap(m, &mut s, 0.016, 0.2, 0.020, true);
    curtain(m, &mut s, -0.055, 0.012);
    m.add(&s);
}

/// A sheet of hair around the back of the head, down to `low`.
fn curtain(m: &Maker<'_>, s: &mut Surface, low: f32, curl: f32) {
    let h = Head::new(m);
    let (rows, cols) = (m.n(12), m.n(30));
    let hat = if headwear::covers_hair(m) { 0.004 } else { 0. };
    for inside in [false, true] {
        let facing = if inside { Vec3::Z } else { Vec3::NEG_Z };
        s.sheet(rows, cols, facing, |r, c| {
            let v = r as f32 / (rows - 1) as f32;
            let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
            let lon = PI + u * 1.95;
            let side = 1. - u.abs();
            let y = mix(0.105, low + 0.010 * (1. - side), v);
            let (si, co) = lon.sin_cos();
            let wave = 0.0035 * (lon * 11.).sin() * step(0.1, 0.8, v);
            let full = 0.012 * (PI * v).sin()
                - 0.007 * step(0.14, 0., v)
                - 0.6 * curl * step(0.6, 1., v)
                - hat * step(0.3, 0., v)
                - if inside { 0.009 } else { 0. };
            let r = Vec2::new(0.090, 0.106) + Vec2::splat(full + wave);
            let p = Vec3::new(si * r.x, y, co * r.y + 0.002);
            let sway = step(0.35, 1., v) * step(0.1, 0.6, side) * 0.7;
            Node::new(
                h.to(p),
                Slot::Hair,
                h.hold().mix(Hold::one(Bone::Hair0), sway),
            )
            .cloth(lon * 0.09, y)
            .panels((v - 0.72) * 0.1, -0.003 - wave)
            .snow(0.5)
            .open(if inside { 0.3 } else { 1. })
        });
    }
}

fn long(m: &mut Maker<'_>) {
    paint(m, 0.42);
    let mut s = Surface::default();
    cap(m, &mut s, 0.013, 0.2, 0.015, true);
    let h = Head::new(m);
    let clear = clearance(m);
    let (rows, cols) = (m.n(19), m.n(26));
    for inside in [false, true] {
        let facing = if inside { Vec3::Z } else { Vec3::NEG_Z };
        s.sheet(rows, cols, facing, |r, c| {
            let v = r as f32 / (rows - 1) as f32;
            let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
            let lon = PI + u * mix(1.85, 0.95, step(0., 0.7, v));
            let y = mix(0.110, -0.235 + 0.035 * u * u, v);
            let (si, co) = lon.sin_cos();
            // Around the skull first, then out over the collar.
            let over = step(0.03, -0.09, y) * (clear + 0.030) + 0.012 * step(-0.1, -0.2, y);
            let strands = 0.004 * (lon * 9. + (v * 7.).sin()).sin() * step(0.1, 0.5, v);
            let full = 0.010 * (PI * v).sin() - 0.007 * step(0.12, 0., v) + strands
                - if inside { 0.010 } else { 0. };
            let p = Vec3::new(
                si * (0.088 + full + over * 0.25),
                y,
                co * (0.104 + full) - over * co.abs().max(0.35),
            );
            Node::new(h.to(p), Slot::Hair, hang(step(0.18, 1., v)))
                .cloth(lon * 0.09, y)
                .panels((v - 0.68) * 0.2, -0.003 - strands)
                .snow(0.6)
                .open(if inside { 0.3 } else { 1. })
        });
    }
    m.add(&s);
}

fn ponytail(m: &mut Maker<'_>) {
    paint(m, 0.45);
    let mut s = Surface::default();
    cap(m, &mut s, 0.007, 0.05, 0.022, false);
    let h = Head::new(m);
    let clear = clearance(m);
    // Low enough to come out under a hat.
    let from = if headwear::covers_hair(m) {
        0.020
    } else {
        0.085
    };
    let rows = m.n(16);
    let path: Vec<_> = (0..rows)
        .map(|i| {
            let t = i as f32 / (rows - 1) as f32;
            let y = from - 0.255 * t.powf(1.25);
            let z = -0.108 - (0.045 + clear) * step(0., 0.4, t) - 0.012 * step(0.5, 1., t);
            let r = curve(
                &[
                    (0., 0.012),
                    (0.15, 0.021),
                    (0.5, 0.024),
                    (0.8, 0.017),
                    (1., 0.004),
                ],
                t,
            );
            (h.to(Vec3::new(0., y, z)), r * h.size)
        })
        .collect();
    s.cord(&path, Vec3::X, 1.25, m.n(14), |r, a| {
        let t = r as f32 / (rows - 1) as f32;
        Node::new(Vec3::ZERO, Slot::Hair, hang(t))
            .cloth(a * 0.03, t * 0.3)
            .panels((t - 0.7) * 0.2, -0.002 - 0.004 * (a * 6.).sin())
            .snow(0.6)
    });
    tie(
        &h,
        &mut s,
        Vec3::new(0., from - 0.004, -0.112),
        0.018,
        h.hold(),
    );
    m.add(&s);
}

fn tie(h: &Head, s: &mut Surface, at: Vec3, radius: f32, hold: Hold) {
    let half = Vec3::new(radius, 0.007, radius) * h.size;
    s.lump(h.to(at), Quat::IDENTITY, half, 0.7, [5, 10], |_| {
        Node::new(Vec3::ZERO, Slot::Hair, hold)
            .panels(-0.2, 0.2)
            .snow(0.2)
    });
}

/// One plait: three strands around each other.
fn plait(
    m: &Maker<'_>,
    h: &Head,
    s: &mut Surface,
    line: impl Fn(f32) -> Vec3,
    hold: impl Fn(f32) -> Hold,
) {
    let rows = m.n(34);
    let strands = if m.small() { 3 } else { 1 };
    let at = |i: usize| i as f32 / (rows - 1) as f32;
    for strand in 0..strands {
        let path: Vec<_> = (0..rows)
            .map(|i| {
                let t = at(i);
                let taper = mix(1., 0.6, t) * step(1.02, 0.93, t).max(0.35);
                if strands == 1 {
                    return (h.to(line(t)), 0.0125 * taper * h.size);
                }
                let turn = t * 24. + strand as f32 * 2. * PI / 3.;
                let weave = Vec3::new(turn.sin() * 0.0085, 0., (2. * turn).sin() * 0.0048);
                (h.to(line(t) + weave * taper), 0.0088 * taper * h.size)
            })
            .collect();
        s.cord(&path, Vec3::X, 1.1, m.n(7), |r, a| {
            Node::new(Vec3::ZERO, Slot::Hair, hold(at(r)))
                .cloth(a * 0.01, at(r) * 0.3)
                .panels((at(r) - 0.86) * 0.2, -0.2)
                .snow(0.6)
        });
    }
}

fn braids(m: &mut Maker<'_>) {
    paint(m, 0.35);
    let mut s = Surface::default();
    cap(m, &mut s, 0.007, 0.05, 0.022, false);
    let h = Head::new(m);
    for sign in SIDES {
        // Forward over the shoulders, on the chest.
        let line = |t: f32| {
            let y = mix(0.012, -0.300, t);
            let z = curve(
                &[
                    (0., -0.045),
                    (0.2, -0.018),
                    (0.45, 0.080),
                    (0.7, 0.122),
                    (1., 0.135),
                ],
                t,
            );
            let x = curve(&[(0., 0.080), (0.25, 0.094), (0.5, 0.098), (1., 0.084)], t);
            // Over collar and jacket.
            let p = h.to(Vec3::new(sign * x, y, z));
            let clear = m.outer.outside(p, 0.013 * h.size);
            (p.lerp(clear, step(0.02, -0.03, y)) - h.origin) / h.size
        };
        let hold = |t: f32| {
            let chest = m.fig.trunk_hold(h.to(line(t)));
            h.hold().mix(chest, step(0.12, 0.5, t))
        };
        plait(m, &h, &mut s, line, hold);
        tie(&h, &mut s, line(0.94), 0.0085, hold(0.94));
    }
    m.add(&s);
}

fn curls(m: &mut Maker<'_>) {
    paint(m, 0.12);
    let mut s = Surface::default();
    let h = Head::new(m);
    let hat = headwear::covers_hair(m);
    cap(m, &mut s, 0.026, 0.2, 0.020, false);
    // Many small balls: a crown of them, or only what a hat lets out.
    let count = match m.detail {
        Detail::Close | Detail::Near => 96,
        Detail::Middle => 40,
        Detail::Far => 32,
    };
    let dome = Dome {
        centre: Vec3::new(0., 0.078, -0.006),
        half: [0.098, 0.116, 0.092, 0.116],
    };
    for i in 0..count {
        let t = (i as f32 + 0.5) / count as f32;
        let lon = i as f32 * 2.399_963;
        let wide = noise(Vec2::new(i as f32 * 1.7, 3.));
        let (p, r) = if hat {
            // Under the edge of the hat, from temple to temple.
            let lon = PI + (t * 2. - 1.) * 1.95;
            let y = mix(0.028, -0.024, (i % 3) as f32 / 2.) - 0.01 * wide;
            let p = Vec3::new(lon.sin() * 0.092, y, lon.cos() * 0.104);
            (p, mix(0.015, 0.021, wide))
        } else {
            let lat = mix(-0.55, 1.45, t.powf(0.8));
            if lat < 0.50 && fold(lon).abs() < 1.15 {
                continue;
            }
            (dome.at(lon, lat), mix(0.021, 0.030, wide))
        };
        let size = r * h.size * if m.small() { 1. } else { 1.4 };
        let turn = Quat::from_rotation_y(lon);
        s.lump(h.to(p), turn, Vec3::splat(size), 1., [5, 8], |u| {
            Node::new(Vec3::ZERO, Slot::Hair, h.hold())
                .cloth(u.x * 0.02, u.y * 0.02)
                .panels((wide - 0.78) * 0.1, -0.2)
                .open(0.72 + 0.28 * u.y.max(0.))
                .snow(0.8)
        });
    }
    m.add(&s);
}

fn locs(m: &mut Maker<'_>) {
    paint(m, 0.1);
    let mut s = Surface::default();
    let h = Head::new(m);
    cap(m, &mut s, 0.010, 0.3, 0.020, true);
    let clear = clearance(m);
    let count = m.n(17);
    let rows = m.n(12);
    for i in 0..count {
        let u = i as f32 / (count - 1) as f32 * 2. - 1.;
        let lon = PI + u * 1.72;
        let long = mix(0.26, 0.33, noise(Vec2::new(i as f32 * 2.3, 1.)));
        let (si, co) = lon.sin_cos();
        let path: Vec<_> = (0..rows)
            .map(|k| {
                let t = k as f32 / (rows - 1) as f32;
                let y = 0.120 - long * t;
                let over = step(0.02, -0.08, y) * (clear * co.abs() + 0.022);
                let root = 0.022 * step(0.16, 0., t);
                let drift = 0.006 * (t * 5. + i as f32 * 1.9).sin() * t;
                let p = Vec3::new(
                    si * (0.093 - root + over * 0.4) + drift,
                    y,
                    co * (0.105 - root + over) + drift * 0.5,
                );
                (h.to(p), 0.0092 * step(1.15, 0.85, t).max(0.6) * h.size)
            })
            .collect();
        let back = step(0.2, 0.7, -co);
        s.cord(&path, Vec3::X, 1., m.n(7), |r, a| {
            let t = r as f32 / (rows - 1) as f32;
            Node::new(Vec3::ZERO, Slot::Hair, hang(t * mix(0.35, 1., back)))
                .cloth(a * 0.01, t * 0.3)
                .panels((t - 0.8) * 0.2, 0.002 * (t * 60.).sin() - 0.001)
                .snow(0.6)
        });
    }
    m.add(&s);
}
