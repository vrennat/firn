//! Helmets, hats and the raised hood.

use super::cloth::{Node, Surface, mix, noise, step};
use super::figure::SIDES;
use super::head::{Dome, Head, fold};
use super::material::{Material, RUBBER, Slot, Weave, shade};
use super::{Maker, Style};
use crate::character::look::Part;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::PI;

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Dome",
        make: |m| helmet(m, false),
    },
    Style {
        name: "Visor",
        make: |m| helmet(m, true),
    },
    Style {
        name: "Beanie",
        make: |m| beanie(m, false),
    },
    Style {
        name: "Bobble",
        make: |m| beanie(m, true),
    },
    Style {
        name: "Cap",
        make: cap,
    },
    Style {
        name: "Hood",
        make: hood,
    },
    Style {
        name: "None",
        make: super::nothing,
    },
];

/// Places in the list that other parts ask about.
pub(super) const CAP: u8 = 4;
pub(super) const HOOD: u8 = 5;
const NONE: u8 = 6;

const HELMET: Dome = Dome {
    centre: Vec3::new(0., 0.070, -0.004),
    half: [0.100, 0.138, 0.117, 0.121],
};
const CUFF: f32 = 0.0075;
const KNIT: Dome = Dome {
    centre: Vec3::new(0., 0.073, -0.002),
    half: [0.083, 0.121, 0.102, 0.108],
};
const CAP_DOME: Dome = Dome {
    centre: Vec3::new(0., 0.078, -0.002),
    half: [0.087, 0.122, 0.106, 0.111],
};

/// The outside of what is on the head, for straps that go around it.
pub(super) fn outside(m: &Maker<'_>) -> Dome {
    let style = m.choice(Part::Headwear).style;
    match style {
        0 | 1 => HELMET,
        2 | 3 => {
            let [side, height, front, back] = KNIT.half;
            Dome {
                half: [side + CUFF, height, front + CUFF, back + CUFF],
                ..KNIT
            }
        }
        CAP => CAP_DOME,
        _ => Dome {
            centre: Vec3::new(0., 0.078, 0.),
            half: [0.081, 0.115, 0.096, 0.107],
        },
    }
}

/// Whether hair on top of the head is out of sight.
pub(super) fn covers_hair(m: &Maker<'_>) -> bool {
    m.choice(Part::Headwear).style != NONE
}

fn helmet(m: &mut Maker<'_>, visor: bool) {
    let choice = m.choice(Part::Headwear);
    let [_, second, trim] = choice.dyes.map(|d| d.linear());
    m.paint(
        Slot::Head,
        Material::of(choice, Weave::Smooth).gloss(if visor { 0.20 } else { 0.16 }),
    );
    m.paint(
        Slot::HeadTrim,
        Material::new([RUBBER, trim, second], Weave::Smooth).gloss(0.12),
    );
    let h = Head::new(m);
    let mut s = Surface::default();
    let dome = HELMET;
    // Over the brow in front, down behind the ears.
    let edge = |lon: f32| {
        let a = fold(lon).abs();
        mix(0.108, 0.010, step(0.92, 1.30, a)) + 0.016 * step(1.9, 2.7, a)
    };
    let (rows, cols) = (m.n(17), m.n(40));
    let grid = dome.sew(&h, &mut s, [rows, cols], edge, |lon, up, p| {
        let a = fold(lon).abs();
        // A flat keel along the top and a step that runs back over the ears.
        let ridge = step(0.030, 0.022, p.x.abs()) * step(0.35, 0.6, up);
        let side = step(0.02, 0.06, p.y - 0.090 - 0.10 * (a - 0.9).max(0.) * 0.3);
        let out = (p - dome.centre).normalize();
        let lift = if visor {
            0.0035 * ridge + 0.003 * side
        } else {
            0.
        };
        let stripe = if visor {
            0.026 - p.x.abs()
        } else {
            0.018 - p.x.abs()
        };
        let band = 0.012 - (p.y - edge(lon)).abs();
        Node::new(p + out * lift, Slot::Head, h.hold())
            .cloth(p.x, up * 0.2)
            .panels(
                if visor {
                    p.y - 0.122 - 0.05 * p.z
                } else {
                    stripe
                },
                if visor {
                    stripe.min(p.y - 0.13)
                } else {
                    band.min(0.003) - 0.2 * f32::from(a < 0.9)
                },
            )
            .seam(if visor {
                (p.x.abs() - 0.029).abs()
            } else {
                0.2
            })
            .snow(0.3 + 0.5 * step(0.4, 0.9, up))
    });
    let rim: Vec<_> = grid.row(0).collect();
    s.lip(&rim, Vec3::Y, 0.035, 0.013, Slot::HeadTrim);
    // Soft pads over the ears.
    for sign in SIDES {
        s.lump(
            h.to(Vec3::new(sign * 0.086, 0.018, -0.012)),
            Quat::from_rotation_z(sign * 0.10),
            Vec3::new(0.014, 0.046, 0.042) * h.size,
            0.7,
            [m.n(8), m.n(12)],
            |u| {
                Node::new(Vec3::ZERO, Slot::HeadTrim, h.hold())
                    .panels(
                        if u.x * sign > 0.6 {
                            0.30 - u.y.hypot(u.z)
                        } else {
                            -0.2
                        } * 0.04,
                        -0.2,
                    )
                    .snow(0.3)
            },
        );
    }
    if m.small() {
        // Vents, set into the shell.
        for sign in SIDES {
            for (lon, lat, half, lean) in [
                (0.42, 0.95, [0.007, 0.024], 0.30),
                (0.95, 0.74, [0.007, 0.026], 0.55),
                (1.75, 0.80, [0.007, 0.026], 0.10),
                (2.45, 0.85, [0.007, 0.024], -0.30),
            ] {
                if !visor && lat < 0.8 {
                    continue;
                }
                let lon = lon * sign;
                let out = dome.out(lon, lat);
                let up = (Vec3::Y - out * out.y).normalize();
                let turn = Quat::from_mat3(&glam::Mat3::from_cols(up.cross(out), up, out))
                    * Quat::from_rotation_z(lean * sign);
                // Flush recessed vent grilles instead of raised blisters.
                s.lump(
                    h.to(dome.at(lon, lat) - out * 0.0012),
                    turn,
                    Vec3::new(half[0] * 0.85, half[1] * 0.9, 0.0018) * h.size,
                    0.75,
                    [6, 10],
                    |_| {
                        Node::new(Vec3::ZERO, Slot::HeadTrim, h.hold())
                            .open(0.18)
                            .snow(0.15)
                    },
                );
            }
        }
        chin_strap(&h, &mut s);
    }
    if visor {
        let (rows, cols) = (m.n(6), m.n(16));
        brim(
            &h,
            &mut s,
            [rows, cols],
            dome,
            0.112,
            0.034,
            -0.10,
            Slot::HeadTrim,
        );
    }
    m.add(&s);
}

fn chin_strap(h: &Head, s: &mut Surface) {
    let n = 17;
    let path: Vec<_> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32 * 2. - 1.;
            let a = t * PI / 2.;
            let out = Vec3::new(a.sin(), -a.cos(), 0.25 * a.cos());
            let p = Vec3::new(
                a.sin() * 0.079,
                0.012 - a.cos() * 0.078,
                0.010 + 0.022 * a.cos(),
            );
            (h.to(p), out)
        })
        .collect();
    s.strap(
        &path,
        |_| 0.014,
        0.0025,
        |_| Node::new(Vec3::ZERO, Slot::HeadTrim, h.hold()).snow(0.1),
    );
}

/// A peak over the eyes.
fn brim(
    h: &Head,
    s: &mut Surface,
    [rows, cols]: [usize; 2],
    dome: Dome,
    y: f32,
    reach: f32,
    lean: f32,
    slot: Slot,
) {
    let lat = dome.level(y);
    for under in [false, true] {
        let facing = if under { Vec3::NEG_Y } else { Vec3::Y };
        s.sheet(rows, cols, facing, |r, c| {
            let v = r as f32 / (rows - 1) as f32;
            let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
            let lon = u * 0.98;
            let root = dome.at(lon, lat) - dome.out(lon, lat) * 0.004;
            let long = reach * (1. - u.abs().powf(3.2)).max(0.).sqrt();
            let mut p = root + Vec3::new(0.12 * u, 0., 1.).normalize() * long * v;
            p.y += lean * long * v - 0.22 * p.x * p.x * 4. * v;
            p.y += if under { -0.0022 } else { 0.0022 } * (1. - v * v);
            let rim = (1. - v) * long;
            Node::new(h.to(p), slot, h.hold())
                .cloth(p.x, p.z)
                .seam((rim - 0.006).abs())
                .panels(
                    if slot == Slot::HeadTrim {
                        0.004 - rim
                    } else {
                        0.2
                    },
                    -0.2,
                )
                .open(if under { 0.4 } else { 1. })
                .snow(if under { 0. } else { 0.9 })
        });
    }
}

pub(super) fn knit_edge(lon: f32) -> f32 {
    let a = fold(lon).abs();
    mix(0.112, 0.039, step(0.75, 1.55, a)) - 0.009 * step(1.7, 2.6, a)
}

fn beanie(m: &mut Maker<'_>, bobble: bool) {
    let choice = m.choice(Part::Headwear);
    m.paint(Slot::Head, Material::of(choice, Weave::Knit));
    let [_, _, trim] = choice.dyes.map(|d| d.linear());
    m.paint(
        Slot::HeadTrim,
        Material::new([trim, shade(trim, 0.6), trim], Weave::Fleece),
    );
    let h = Head::new(m);
    let mut s = Surface::default();
    let dome = KNIT;
    let (rows, cols) = (m.n(18), m.n(36));
    let grid = dome.sew(&h, &mut s, [rows, cols], knit_edge, |lon, up, p| {
        let cuff = step(0.36, 0.33, up);
        let out = (p - dome.centre).normalize();
        // Slack cloth leans back at the top.
        let slack = if bobble { 0.010 } else { 0.020 } * step(0.45, 1., up);
        let lumps = 0.006 * step(0.4, 0.7, up) * (noise(Vec2::new(lon * 1.8 + 3., up * 6.)) - 0.5);
        // Keep the snug band at the ears, but give the crown enough
        // room for the hair where the folded brim ends.
        let crown = 0.0055 * step(0.12, 0.36, up) * step(0.95, 0.7, up);
        let p = p + out * (cuff * CUFF + lumps + crown) + Vec3::new(0., 0.35, -0.9) * slack;
        Node::new(p, Slot::Head, h.hold())
            .cloth(fold(lon).abs() * 0.09, up * 0.2)
            .panels((0.345 - up) * 0.2, -0.2)
            .seam((up - 0.345).abs() * 0.2)
            .crease(0.4 * step(0.36, 0.45, up))
            .snow(0.5 + 0.5 * up)
    });
    let rim: Vec<_> = grid.row(0).collect();
    s.lip(&rim, Vec3::Y, 0.022 * h.size, 0.0125 * h.size, Slot::Head);
    if bobble {
        let n = [m.n(12), m.n(16)];
        s.lump(
            h.to(Vec3::new(0., 0.214, -0.018)),
            Quat::from_rotation_x(-0.2),
            Vec3::splat(0.031 * h.size),
            1.,
            n,
            |u| {
                let fuzz = noise(Vec2::new(
                    u.x * 7. + u.y * 5. + 9.,
                    u.z * 7. - u.y * 4. + 9.,
                ));
                Node::new(Vec3::ZERO, Slot::HeadTrim, h.hold())
                    .panels((fuzz - 0.62) * 0.02, -0.2)
                    .open(0.7 + 0.3 * fuzz)
                    .snow(1.)
            },
        );
        s.puff(|n, _| {
            if n.slot == Slot::HeadTrim {
                (n.open - 0.85) * 0.05
            } else {
                0.
            }
        });
    }
    m.add(&s);
}

fn cap(m: &mut Maker<'_>) {
    let choice = m.choice(Part::Headwear);
    m.paint(Slot::Head, Material::of(choice, Weave::Shell).folds(0.001));
    let [_, _, trim] = choice.dyes.map(|d| d.linear());
    m.paint(Slot::HeadTrim, Material::plain(trim, Weave::Shell));
    let h = Head::new(m);
    let mut s = Surface::default();
    let dome = CAP_DOME;
    let edge = |lon: f32| mix(0.104, 0.088, step(1.2, 2.6, fold(lon).abs()));
    let (rows, cols) = (m.n(13), m.n(36));
    let grid = dome.sew(&h, &mut s, [rows, cols], edge, |lon, up, p| {
        // Six panels, and the front ones stand up.
        let gore = ((fold(lon) + PI / 6.) / (PI / 3.)).fract().abs();
        let gore = gore.min(1. - gore) * PI / 3. * 0.1 * (1. - up);
        let tall = 0.010 * step(1.1, 0.3, fold(lon).abs()) * step(0.0, 0.4, up) * step(1., 0.6, up);
        Node::new(p + Vec3::new(0., tall * 0.4, tall), Slot::Head, h.hold())
            .cloth(lon * 0.09, up * 0.2)
            .panels(0.9 * 0.1 - fold(lon).abs() * 0.1, -0.2)
            .seam(gore.min((up - 0.06).abs() * 0.15))
            .crease(0.1)
            .snow(0.6 + 0.4 * up)
    });
    let rim: Vec<_> = grid.row(0).collect();
    s.lip(&rim, Vec3::Y, 0.02, 0.004, Slot::Head);
    let (rows, cols) = (m.n(7), m.n(20));
    brim(
        &h,
        &mut s,
        [rows, cols],
        dome,
        0.106,
        0.068,
        -0.20,
        Slot::Head,
    );
    if m.small() {
        s.lump(
            h.to(dome.at(0., 1.55) + Vec3::Y * 0.002),
            Quat::IDENTITY,
            Vec3::new(0.007, 0.004, 0.007),
            1.,
            [5, 8],
            |_| Node::new(Vec3::ZERO, Slot::HeadTrim, h.hold()),
        );
    }
    m.add(&s);
}

/// The hood of the jacket, up.
fn hood(m: &mut Maker<'_>) {
    let jacket = m.choice(Part::Jacket);
    let weave = Weave::Shell;
    m.paint(Slot::Hood, Material::of(jacket, weave).folds(0.010));
    let h = Head::new(m);
    let mut s = Surface::default();
    // From the opening around the face to the back of the head.
    let (rows, cols) = (m.n(17), m.n(34));
    let shape = |v: f32, a: f32| {
        let (si, co) = a.sin_cos();
        let polar = mix(1.02, PI * 0.985, v);
        let ring = polar.sin();
        let mut p = Vec3::new(
            si * ring * 0.112,
            0.066 + co * ring * 0.150,
            -0.012 + polar.cos() * if v < 0.4 { 0.150 } else { 0.130 },
        );
        // Peak over the forehead, cloth that falls to the collar below.
        p.z += 0.020 * step(0.6, 1., co) * step(0.35, 0., v);
        let low = step(-0.15, -1., co);
        p.y -= 0.070 * low * ring;
        p.x *= 1. - 0.10 * low;
        p.z -= 0.030 * low * step(0.5, 0., v);
        let slack = noise(Vec2::new(a * 1.6 + 20., v * 5.)) - 0.5;
        let out = Vec3::new(si, co, -0.6 * v).normalize();
        p + out * slack * 0.014 * step(0.05, 0.35, v)
    };
    let grid = s.tube(rows, cols, |r, a| {
        let v = r as f32 / (rows - 1) as f32;
        let p = shape(v, a);
        let co = a.cos();
        Node::new(h.to(p), Slot::Hood, h.neck_hold(p.y + 0.015))
            .cloth(a * 0.12, v * 0.35)
            .panels(0.030 - p.x.abs().max(-co * 0.2), 0.008 - v * 0.35)
            .seam((p.x.abs() - 0.030).abs().min((v * 0.35 - 0.014).abs()))
            .crease(0.75 * step(0.05, 0.3, v) + 0.1)
            .snow(0.3 + 0.7 * step(0., 0.8, co))
    });
    let edge: Vec<_> = grid.row(0).collect();
    s.lip(&edge, Vec3::NEG_Z, 0.075, 0.0135, Slot::Lining);
    let back: Vec<_> = grid.row(rows - 1).take(cols).collect();
    s.cap(&back, Vec3::NEG_Z, 0.);
    s.smooth(1, |n| if n.slot == Slot::Hood { 0.4 } else { 0. });
    m.add(&s);
}
