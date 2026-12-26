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
        make: |m| uncovered(m, bob),
    },
    Style {
        name: "Long",
        make: |m| uncovered(m, long),
    },
    Style {
        name: "Ponytail",
        make: |m| uncovered(m, ponytail),
    },
    Style {
        name: "Braids",
        make: |m| uncovered(m, braids),
    },
    Style {
        name: "Curls",
        make: |m| uncovered(m, curls),
    },
    Style {
        name: "Locs",
        make: |m| uncovered(m, locs),
    },
    Style {
        name: "None",
        make: super::nothing,
    },
];

/// Long hair tucks into a raised hood. Leave just the hairline visible.
fn uncovered(m: &mut Maker<'_>, style: fn(&mut Maker<'_>)) {
    if m.choice(Part::Headwear).style == headwear::HOOD {
        crop(m, 0.004, 0.);
    } else {
        style(m);
    }
}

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
                (1.38, 0.057),
                (1.62, 0.072),
                (1.94, low + 0.013),
                (2.45, low + 0.003),
                (PI, low - 0.008),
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

/// How far hair has to stay from the head to clear the collar, quilting, hood or scarf.
fn clearance(m: &Maker<'_>) -> f32 {
    let puff = jacket::puff(m.choice(Part::Jacket).style);
    let scarf = if m.choice(Part::Scarf).style != 0 {
        0.032
    } else {
        0.
    };
    let hood = if jacket::hooded(m) { 0.054_f32 } else { 0. };
    hood.max(scarf) + puff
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
    let hat = if headwear::covers_hair(m) { 0.008 } else { 0. };
    let clear = clearance(m) * 0.32;
    for inside in [false, true] {
        let facing = if inside { Vec3::Z } else { Vec3::NEG_Z };
        s.sheet(rows, cols, facing, |r, c| {
            let v = r as f32 / (rows - 1) as f32;
            let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
            let span = if headwear::covers_hair(m) { 1.68 } else { 1.92 };
            let lon = PI + u * span;
            let side = 1. - u.abs();
            let y = mix(0.100, low + 0.012 * (1. - side), v);
            let (si, co) = lon.sin_cos();
            let wave = 0.0030 * (lon * 11.).sin() * step(0.1, 0.8, v);
            let full = 0.010 * (PI * v).sin()
                - 0.008 * step(0.16, 0., v)
                - 0.55 * curl * step(0.6, 1., v)
                - hat * step(0.45, 0., v)
                - if inside { 0.008 } else { 0. };
            let flare_back = clear * step(0.25, 0.95, v) * (-co).max(0.);
            let r = Vec2::new(0.087, 0.105 + flare_back) + Vec2::splat(full + wave);
            let p = Vec3::new(si * r.x, y, co * r.y + 0.002);
            let sway = step(0.35, 1., v) * step(0.1, 0.6, side) * 0.7;
            Node::new(
                h.to(p),
                Slot::Hair,
                h.hold().mix(Hold::one(Bone::Hair0), sway),
            )
            .cloth(lon * 0.09, y)
            .panels((v - 0.72) * 0.1, -0.003 - wave)
            .snow(0.45)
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
    let packed = m.choice(Part::Pack).style != 0;
    let (rows, cols) = (m.n(23), m.n(36));
    for inside in [false, true] {
        let facing = if inside { Vec3::Z } else { Vec3::NEG_Z };
        s.sheet(rows, cols, facing, |r, c| {
            let v = r as f32 / (rows - 1) as f32;
            let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
            let wave = (u * 18. + v * 4.).sin();
            let lon = PI + u * mix(1.76, 1.12, step(0., 0.7, v)) + wave * 0.055 * v;
            let end = if packed { -0.091 } else { -0.226 };
            let y = mix(
                0.110,
                end + 0.033 * u * u + 0.014 * wave + 0.008 * (u * 44.).cos(),
                v,
            );
            let (si, co) = lon.sin_cos();
            // Around the skull first, then out over the collar.
            let over = step(0.03, -0.09, y) * (clear + 0.030) + 0.012 * step(-0.1, -0.2, y);
            let strands = 0.007 * (lon * 9. + (v * 7.).sin()).sin() * step(0.1, 0.5, v);
            let full = 0.010 * (PI * v).sin() - 0.007 * step(0.12, 0., v) + strands
                - if inside { 0.010 } else { 0. };
            let p = Vec3::new(
                si * (0.088 + full + over * 0.25) * (1. - 0.18 * step(0.78, 1., v)),
                y,
                co * (0.104 + full) - over * co.abs().max(0.35),
            );
            Node::new(
                h.to(p),
                Slot::Hair,
                hang(step(0.18, 1., v) * if packed { 0.48 } else { 1. }),
            )
            .cloth(lon * 0.09, y)
            .panels((v - 0.68) * 0.2, -0.003 - strands)
            .snow(0.6)
            .open(if inside { 0.3 } else { 1. })
        });
    }
    m.add(&s);
}

fn ponytail(m: &mut Maker<'_>) {
    paint(m, 0.30);
    let mut s = Surface::default();
    cap(m, &mut s, 0.007, 0.06, 0.014, false);
    let h = Head::new(m);
    let from = if headwear::covers_hair(m) {
        0.024
    } else {
        0.080
    };
    // Gather at the nape, just under the hat. The band follows the angle the
    // hair leaves the head at, before gravity pulls the loose ends down.
    let root = Vec3::new(0., from, -0.108);
    let gathered = [
        (h.to(root + Vec3::new(0., 0.012, 0.045)), 0.028 * h.size),
        (h.to(root + Vec3::new(0., 0.004, 0.019)), 0.020 * h.size),
        (h.to(root), 0.013 * h.size),
    ];
    s.cord(&gathered, Vec3::X, 1.14, m.n(12), |r, a| {
        Node::new(Vec3::ZERO, Slot::Hair, h.hold())
            .cloth(a * 0.022, r as f32 * 0.022)
            .panels(-0.2, -0.2)
    });
    s.lump(
        h.to(root),
        Quat::from_rotation_x(1.36),
        Vec3::new(0.018, 0.006, 0.016) * h.size,
        0.76,
        [m.n(6), m.n(14)],
        |_| {
            Node::new(Vec3::ZERO, Slot::Hair, h.hold())
                .panels(-0.2, 0.2)
                .snow(0.1)
        },
    );
    let packed = m.choice(Part::Pack).style != 0;
    loose_hair(m, &mut s, &h, root, packed);
    // A few loose strands under the hat in front of the ears.
    if m.small() {
        for side in SIDES {
            let path = [
                (0.066, 0.094, 0.036, 0.009),
                (0.074, 0.072, 0.025, 0.008),
                (0.075, 0.056, 0.020, 0.006),
                (0.075, 0.042, 0.024, 0.004),
                (0.072, 0.026, 0.030, 0.0024),
                (0.067, 0.014 + side * 0.006, 0.028, 0.0006),
            ]
            .map(|(x, y, z, r)| (h.to(Vec3::new(side * x, y, z)), r * h.size));
            s.cord(&path, Vec3::Z, 1.3, m.n(7), |r, a| {
                Node::new(Vec3::ZERO, Slot::Hair, h.hold())
                    .cloth(a * 0.008, r as f32 * 0.017)
                    .panels(-0.2, -0.2)
            });
        }
    }
    m.add(&s);
}

fn loose_hair(m: &Maker<'_>, s: &mut Surface, h: &Head, root: Vec3, packed: bool) {
    let clear = clearance(m);
    // Cohesive, weighted ponytail: one full central lock body with two closely
    // nestled companion locks for natural taper and volume (never splayed sticks).
    let locks = [
        (0., 0., 0.238, 0.0215),
        (-0.0075, 0.002, 0.214, 0.0125),
        (0.0075, -0.001, 0.224, 0.0130),
    ];
    let count = if m.small() { locks.len() } else { 1 };
    let rows = m.n(16);
    for (i, &(side, depth, length, radius)) in locks[..count].iter().enumerate() {
        let phase = i as f32 * 2.1;
        let path: Vec<_> = (0..rows)
            .map(|r| {
                let t = r as f32 / (rows - 1) as f32;
                let fan = step(0., 0.42, t) * (1. - 0.35 * step(0.7, 1., t));
                let wave = t * t * (t * 5.2 + phase).sin();
                let x = side * fan + 0.0055 * wave;
                let (y, z) = if packed {
                    // Shortened sporty tail resting cleanly above the top of the pack.
                    let short = length * 0.50;
                    (
                        -short * t.powf(1.30),
                        -0.028 * (1. - (1. - t).powi(6)) - 0.018 * t + depth * fan
                            - clear * 0.65 * step(0., 0.6, t),
                    )
                } else {
                    (
                        -length * t.powf(1.38),
                        -0.032 * (1. - (1. - t).powi(6)) - 0.016 * t + depth * fan
                            - clear * step(0., 0.50, t)
                            - 0.004 * wave,
                    )
                };
                let scale = mix(0.62, 1.04, step(0., 0.32, t)) * (1. - 0.90 * step(0.58, 1., t));
                (h.to(root + Vec3::new(x, y, z)), radius * scale * h.size)
            })
            .collect();
        s.cord(
            &path,
            Vec3::X,
            if m.small() { 1.24 } else { 1.48 },
            m.n(10),
            |r, a| {
                let t = r as f32 / (rows - 1) as f32;
                Node::new(
                    Vec3::ZERO,
                    Slot::Hair,
                    hang(if packed { t * 0.45 } else { t }),
                )
                .cloth(a * radius, t * length)
                .panels(
                    (t - 0.84) * 0.028 + 0.002 * phase.sin(),
                    -0.005 - 0.003 * (a * 3.).sin(),
                )
                .snow(0.32)
            },
        );
    }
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
    if hat {
        // Compressed roots under the band, then stagger the locks on the
        // temples and at the nape. Each follows a loose corkscrew.
        let count = m.n(35);
        let rows = m.n(11);
        let cap = m.choice(Part::Headwear).style == headwear::CAP;
        for i in 0..count {
            let lon = PI + (i as f32 / (count - 1) as f32 * 2. - 1.) * 1.79;
            let (si, co) = lon.sin_cos();
            let phase = i as f32 * 2.4;
            let start = if cap { 0.101 } else { 0.049 };
            let end = 0.004 + 0.016 * phase.sin() + 0.014 * co.abs();
            let path: Vec<_> = (0..rows)
                .map(|r| {
                    let t = r as f32 / (rows - 1) as f32;
                    let (a, b) = (phase + t * 8.5).sin_cos();
                    let rise = step(0., 0.55, t);
                    let puff = mix(-0.012, 0.009 + a * 0.006, rise);
                    let p = Vec3::new(
                        si * (0.078 + puff) + co * b * 0.009,
                        mix(start, end, t),
                        co * (0.103 + puff) - si * b * 0.009,
                    );
                    (
                        h.to(p),
                        (0.009 + 0.001 * a) * (1. - 0.76 * step(0.69, 1., t)) * h.size,
                    )
                })
                .collect();
            s.cord(&path, Vec3::new(co, 0., -si), 1.25, m.n(6), |r, a| {
                Node::new(Vec3::ZERO, Slot::Hair, h.hold())
                    .cloth(a * 0.01, r as f32 * 0.009)
                    .panels(0.004 * phase.sin() - 0.003, -0.2)
                    .snow(0.55)
            });
        }
        m.add(&s);
        return;
    }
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
        let lat = mix(-0.55, 1.45, t.powf(0.8));
        if lat < 0.50 && fold(lon).abs() < 1.15 {
            continue;
        }
        let (p, r) = (dome.at(lon, lat), mix(0.021, 0.030, wide));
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
        let length = if m.choice(Part::Pack).style != 0 {
            0.195
        } else {
            0.29
        };
        let long = length + 0.036 * (noise(Vec2::new(i as f32 * 2.3, 1.)) * 2. - 1.);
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
