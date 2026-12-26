//! A small pack: a sack with a lid and a pocket, straps that follow the coat
//! they press on, a belt and a chest strap.

use super::body::{Form, Hold, SIDES};
use super::coat::BELT;
use super::field::{blend, block, bump, noise, step};
use super::material::{Material, Slot, Weave, shade};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::TAU;

const NONE: u8 = 0;
const FREERIDE: u8 = 1;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "None",
            like: NONE,
        },
        Style {
            name: "Freeride",
            like: FREERIDE,
        },
        Style {
            name: "Airbag",
            like: FREERIDE,
        },
        Style {
            name: "Tour",
            like: FREERIDE,
        },
    ],
    // All that the jacket needs, on which it lies.
    pieces: &[(super::coat::NEEDS, make)],
    paint,
};

pub fn worn(w: &Wearer) -> bool {
    w.style(Part::Pack) != NONE
}

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Pack);
    let web = shade(choice.dyes[1].linear(), 0.8);
    vec![
        (
            Slot::Pack,
            Material::of(choice, Weave::Shell).folds(0.0016).gloss(0.08),
        ),
        (
            Slot::PackTrim,
            Material::plain(web, Weave::Shell).folds(0.).gloss(0.15),
        ),
    ]
}

const MIDDLE: Vec3 = Vec3::new(0., 1.262, -0.222);

fn sack(p: Vec3) -> f32 {
    let q = p - MIDDLE;
    // Things settle at the bottom, and the top leans in.
    let full = 1. + 0.10 * step(0.12, -0.16, q.y);
    let lean = 0.016 * step(0.02, 0.2, q.y);
    let r = Vec3::new(q.x / full, q.y, (q.z - lean) / full);
    let mut d = block(r, Vec3::new(0.126, 0.200, 0.080), 0.045);
    let pocket = block(
        r - Vec3::new(0., -0.060, -0.062),
        Vec3::new(0.096, 0.118, 0.030),
        0.026,
    );
    d = blend(d, pocket, 0.012);
    // The lid laps over.
    let lid = block(
        r - Vec3::new(0., 0.160, -0.006),
        Vec3::new(0.121, 0.052, 0.072),
        0.036,
    );
    d = blend(d, lid, 0.008);
    // Straps at the sides squeeze it, and the cloth sags between them.
    let squeeze = bump((q.y - 0.055) / 0.03) + bump((q.y + 0.110) / 0.03);
    d += 0.0050 * squeeze * step(0.085, 0.115, q.x.abs());
    let a = q.x * 9. + q.y * 4.;
    d - 0.0050 * (noise(Vec2::new(a + 3., q.y * 17. + q.z * 8.)) - 0.5)
        - 0.0040 * (noise(Vec2::new(q.y * 34. - q.x * 14., q.x * 11. + 7.)) - 0.5)
}

/// The belt keeps the foot of the pack on the small of the back and the straps
/// its top between the shoulders. The rest is the swing of the load.
fn carried(form: &Form, p: Vec3) -> Hold {
    let back = form.trunk_hold(Vec3::new(0., p.y.clamp(1.13, 1.42), -0.17));
    back.mix(Hold::one(Bone::Pack), 0.25)
}

fn make(w: &Wearer) -> Piece {
    if !worn(w) {
        return Piece::default();
    }
    let (form, coat) = (w.form, w.coat());
    let (gap, target) = match w.detail {
        Detail::Close => (0.0150, 900),
        Detail::Near => (0.019, 560),
        Detail::Middle => (0.028, 360),
        Detail::Far => (0.05, 110),
    };
    let x = lines(-0.17, 0.17, |_| gap);
    let y = lines(1.02, 1.50, |_| gap);
    let z = lines(-0.36, -0.13, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &sack);
    // The back of it rests against the coat.
    let hidden = |p: Vec3| p.z + 0.146;
    skin.cut(&sack, &hidden);
    skin.thin(target, |_| 1.);
    skin.rest(&sack);
    let mut out = Piece::from_skin(
        &skin,
        |_| 0,
        &[10.],
        |p, n, _| {
            let q = p - MIDDLE;
            let mut c = Corner::new(p, n, Slot::Pack, carried(form, p));
            let h = 0.025;
            let own = (sack(p + n * h).min(coat.away(p + n * h) + 0.004) / h).clamp(0., 1.);
            c.open = (0.3 + 0.7 * own) * form.open(p, n).max(0.5);
            c.cloth = Vec2::new(q.x - q.z * q.x.signum(), p.y);
            let pocket = block(
                Vec3::new(q.x, q.y + 0.060, 0.),
                Vec3::new(0.088, 0.110, 0.1),
                0.02,
            );
            let back = q.z < -0.055;
            c.seam = if q.y > 0.07 { q.y - 0.112 } else { -pocket };
            c.second = if back && q.y < 0.10 {
                -pocket - 0.004
            } else {
                q.y - 0.112
            };
            c.trim = -0.2;
            c.loose = 0.25;
            c.snow = 0.9;
            c
        },
    );
    let away = |p: Vec3| coat.away(p);
    let near = w.detail.small();
    let lying = |p: Vec3, n: Vec3, slot: Slot| {
        let hold = if p.y < 1.13 {
            form.skirt_hold(p)
        } else {
            form.trunk_hold(p)
        };
        let mut c = Corner::new(p, n, slot, hold);
        c.open = form.open(p, n).max(0.4);
        c.snow = 0.7;
        c
    };
    for (side, s) in SIDES.into_iter().enumerate() {
        let every = if near { 1 } else { 3 };
        let line: Vec<Vec3> = coat.straps[side].iter().copied().step_by(every).collect();
        out.band(
            &away,
            &line,
            |t| 0.0215 + 0.0065 * bump((t - 0.55) / 0.5),
            if near { 0.0140 } else { 0.022 },
            false,
            |p, n, at| {
                let mut c = lying(p, n, Slot::Pack);
                c.cloth = at;
                c.second = -0.2;
                c.loose = 0.05;
                c
            },
        );
        if !near {
            continue;
        }
        // Webbing from the end of the strap to the foot of the pack.
        let web = path(
            &[
                Vec3::new(0.127 * s, 1.235, 0.125),
                Vec3::new(0.146 * s, 1.185, 0.100),
                Vec3::new(0.172 * s, 1.140, 0.030),
                Vec3::new(0.165 * s, 1.115, -0.070),
                Vec3::new(0.110 * s, 1.105, -0.150),
            ],
            30,
        );
        out.band(
            &away,
            &web,
            |_| 0.0095,
            0.0055,
            false,
            |p, n, _| lying(p, n, Slot::PackTrim),
        );
        // Straps that squeeze the sides of the sack.
        for y in [0.055, -0.110] {
            let line: Vec<Vec3> = (0..8)
                .map(|i| {
                    MIDDLE + Vec3::new(s * 0.135, y - 0.004 * i as f32, 0.066 - 0.0165 * i as f32)
                })
                .collect();
            out.band(
                &sack,
                &line,
                |_| 0.0080,
                0.0026,
                false,
                |p, n, _| {
                    let mut c = lying(p, n, Slot::PackTrim);
                    c.hold = carried(form, p);
                    c
                },
            );
        }
    }
    // The belt: webbing in front, padded at the hips.
    let count = if near { 40 } else { 14 };
    let ring: Vec<Vec3> = (0..count)
        .map(|i| {
            let a = i as f32 / count as f32 * TAU;
            Vec3::new(
                a.sin() * 0.165,
                BELT + 0.012 * bump(a.sin().abs() - 1.),
                -0.022 + a.cos() * 0.12,
            )
        })
        .collect();
    out.band(
        &away,
        &ring,
        |t| {
            let a = (t * TAU).sin().abs();
            0.0125 + 0.0135 * step(0.70, 0.90, a)
        },
        0.0055,
        true,
        |p, n, at| {
            let mut c = lying(p, n, Slot::PackTrim);
            c.cloth = at;
            c
        },
    );
    if near {
        let (p, n) = super::net::settle(&away, Vec3::new(0.002, BELT, 0.12), 0.06);
        let turn = Quat::from_rotation_arc(Vec3::Z, n);
        out.brick(
            p + n * 0.008,
            turn,
            Vec3::new(0.021, 0.0155, 0.005),
            0.0025,
            |p, n| lying(p, n, Slot::PackTrim),
        );
        // Across the chest, hanging a little.
        let ends = [0, 1].map(|side| coat.straps[side][7]);
        let web: Vec<Vec3> = (0..9)
            .map(|i| {
                let t = i as f32 / 8.;
                ends[0].lerp(ends[1], t) - Vec3::Y * 0.010 * bump(t * 2. - 1.) + Vec3::Z * 0.02
            })
            .collect();
        out.band(
            &away,
            &web,
            |_| 0.0090,
            0.0090,
            false,
            |p, n, _| lying(p, n, Slot::PackTrim),
        );
        let (p, n) = super::net::settle(&away, Vec3::new(0., web[4].y, 0.12), 0.06);
        out.brick(
            p + n * 0.008,
            Quat::from_rotation_arc(Vec3::Z, n),
            Vec3::new(0.014, 0.0105, 0.004),
            0.002,
            |p, n| lying(p, n, Slot::PackTrim),
        );
        // A loop to hang it by.
        let loop_: Vec<(Vec3, f32)> = (0..9)
            .map(|i| {
                let a = i as f32 / 8. * std::f32::consts::PI;
                (
                    MIDDLE + Vec3::new(-a.cos() * 0.028, 0.195 + 0.024 * a.sin(), 0.040),
                    0.0042,
                )
            })
            .collect();
        out.cord(&loop_, 6, |p, n, _| {
            let mut c = lying(p, n, Slot::PackTrim);
            c.hold = carried(form, p);
            c
        });
    }
    out.sized(form)
}
