//! What covers the head: helmet, goggles and neck warmer.

use super::body::{Form, Hold};
use super::field::{blend, bump, curve, egg, limb, mix, noise, step};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece, path};
use crate::character::skeleton::Bone;
use crate::character::wear::Detail;
use crate::character::wear::material::Slot;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub const HEAD: Hold = Hold::one(Bone::Head);

fn on_head(p: Vec3, n: Vec3, slot: Slot) -> Corner {
    let mut c = Corner::new(p, n, slot, HEAD);
    c.snow = 0.6;
    c
}

/// Centres of the vents on the left half: across, along, half length.
const VENTS: [(f32, f32, f32); 4] = [
    (0.022, 0.066, 0.025),
    (0.027, 0.000, 0.030),
    (0.024, -0.075, 0.027),
    (0.060, 0.026, 0.031),
];

pub fn helmet_away(p: Vec3) -> f32 {
    let q = p - Vec3::new(0., 1.750, -0.012);
    // Fuller behind, a little pointed in front, flatter at the sides.
    let half = Vec3::new(
        0.1090 - 0.006 * step(0.0, 0.13, q.z),
        if q.y > 0. { 0.125 } else { 0.150 },
        if q.z > 0. { 0.137 } else { 0.140 },
    );
    let k = (q.abs() / half).powf(2.25);
    let r = (k.x + k.y + k.z).powf(1. / 2.25);
    let mut d = (r - 1.) * 0.118;
    // A keel along the top, a step round the lower half.
    d -= 0.0035 * bump(q.x / 0.016) * step(0.03, 0.08, q.y);
    d - 0.0030 * step(0.004, -0.004, q.y - 0.020 + 0.12 * q.z)
}

/// Height of the lower edge of the shell.
fn brim(p: Vec3) -> f32 {
    curve(
        &[
            (-0.16, 1.672),
            (-0.09, 1.676),
            (-0.03, 1.690),
            (0.015, 1.706),
            (0.048, 1.742),
            (0.075, 1.770),
            (0.13, 1.775),
        ],
        p.z,
    )
}

pub fn helmet(detail: Detail) -> Piece {
    let (gap, target) = match detail {
        Detail::Close => (0.0105, 1100),
        Detail::Near => (0.013, 700),
        Detail::Middle => (0.02, 560),
        Detail::Far => (0.034, 170),
    };
    let x = lines(-0.125, 0.125, |_| gap);
    let y = lines(1.64, 1.89, |_| gap);
    let z = lines(-0.165, 0.14, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &helmet_away);
    let below = |p: Vec3| brim(p) - p.y;
    skin.cut(&helmet_away, &below);
    skin.thin(target, |_| 1.);
    skin.rest(&helmet_away);
    let look = |p: Vec3, n: Vec3| {
        let mut c = on_head(p, n, Slot::Head);
        c.trim = 0.0060 - (p.y - brim(p)).abs();
        c.open = 0.75 + 0.25 * n.y;
        let q = p - Vec3::new(0., 1.750, -0.012);
        c.seam = q.y - 0.020 + 0.12 * q.z;
        c
    };
    let mut out = Piece::from_skin(&skin, |_| 0, &[10.], |p, n, _| look(p, n));
    out.rim(&skin, &below, [0.013, 0.05], |p, n, lining| {
        let mut c = look(p, n);
        if lining {
            c.slot = Slot::HeadTrim;
            c.open = 0.25;
            (c.second, c.trim) = (-0.2, -0.2);
        } else {
            // A rubber edge.
            c.trim = 0.02;
        }
        c
    });
    // Soft pads over the ears.
    let small = matches!(detail, Detail::Close | Detail::Near);
    let pad = |p: Vec3| {
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        let lobe = egg(
            q,
            Vec3::new(0.080, 1.676, -0.006),
            Vec3::new(0.022, 0.058, 0.050),
        );
        let nape = egg(
            q,
            Vec3::new(0., 1.690, -0.090),
            Vec3::new(0.085, 0.036, 0.045),
        );
        blend(lobe, nape, 0.02)
    };
    let g = gap * 1.2;
    let x = lines(-0.115, 0.115, |_| g);
    let y = lines(1.61, 1.75, |_| g);
    let z = lines(-0.145, 0.055, |_| g);
    let mut soft = Skin::net([&x, &y, &z], &pad);
    soft.cut(&pad, &|p| p.y - brim(p) - 0.012);
    soft.thin(target / 5, |_| 1.);
    soft.rest(&pad);
    out.add(Piece::from_skin(
        &soft,
        |_| 0,
        &[10.],
        |p, n, _| {
            let mut c = on_head(p, n, Slot::HeadTrim);
            c.cloth = Vec2::new(p.z, p.y);
            c.open = 0.55 + 0.45 * step(brim(p), brim(p) - 0.03, p.y);
            c.seam = p.y - 1.640;
            c.loose = 0.3;
            c
        },
    ));
    if small {
        // Vents: dark slots with a crisp edge.
        for s in [1., -1.] {
            for (x, z, long) in VENTS {
                let slot: Vec<Vec3> = (0..6)
                    .map(|i| {
                        let t = i as f32 / 5. * 2. - 1.;
                        Vec3::new(s * (x + 0.10 * t * long), 1.86, z + t * long)
                    })
                    .collect();
                let half = |t: f32| 0.0062 * (1. - (2. * t - 1.).powi(2) * 0.85).sqrt();
                out.band(&helmet_away, &slot, half, 0.0006, false, |p, n, _| {
                    let mut c = on_head(p, n, Slot::Head);
                    (c.second, c.open, c.snow) = (0.2, 0.35, 0.1);
                    c
                });
            }
        }
        // The clip that holds the strap of the goggles.
        out.brick(
            Vec3::new(0., 1.738, -0.1535),
            Quat::from_rotation_x(0.10),
            Vec3::new(0.013, 0.021, 0.006),
            0.003,
            |p, n| on_head(p, n, Slot::HeadTrim),
        );
        // Webbing under the chin with its buckle.
        let web = path(
            &[
                Vec3::new(0.088, 1.652, 0.004),
                Vec3::new(0.066, 1.622, 0.022),
                Vec3::new(0.030, 1.594, 0.046),
                Vec3::new(0., 1.588, 0.055),
                Vec3::new(-0.030, 1.594, 0.046),
                Vec3::new(-0.066, 1.622, 0.022),
                Vec3::new(-0.088, 1.652, 0.004),
            ],
            17,
        );
        out.band(
            &warmer_away,
            &web,
            |_| 0.0085,
            0.0028,
            false,
            |p, n, _| on_head(p, n, Slot::Strap),
        );
    }
    out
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

pub fn goggles(detail: Detail) -> Piece {
    let (rings, cols) = match detail {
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
    let w = ROWS.len() as u32;
    for k in 0..cols as u32 {
        let (a, b) = (base + k * w, base + (k + 1) % cols as u32 * w);
        for r in (0..w - 1).filter(|r| *r != 4) {
            out.tris.push([a + r, b + r + 1, a + r + 1]);
            out.tris.push([a + r, b + r, b + r + 1]);
        }
    }
    // The strap over the helmet, from hinge to hinge behind the head.
    let count = match detail {
        Detail::Close => 34,
        Detail::Near => 24,
        Detail::Middle => 12,
        Detail::Far => 7,
    };
    let around: Vec<Vec3> = (0..count)
        .map(|i| {
            let a = mix(1.02, TAU - 1.02, i as f32 / (count - 1) as f32);
            let y = 1.7275 + 0.012 * bump((a - PI) / 1.5);
            Vec3::new(a.sin() * 0.108, y, -0.012 + a.cos() * 0.135)
        })
        .collect();
    out.band(
        &helmet_away,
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
    out
}

/// A knitted tube pulled up over the nose, slack round the neck.
pub fn warmer_away(p: Vec3) -> f32 {
    let mut d = egg(
        p,
        Vec3::new(0., 1.690, -0.004),
        Vec3::new(0.0790, 0.105, 0.0960),
    );
    let jaw = limb(
        Vec3::new(p.x.abs(), p.y, p.z),
        Vec3::new(0.050, 1.648, -0.010),
        Vec3::new(0.020, 1.624, 0.066),
        0.026,
        0.025,
    );
    d = blend(d, jaw, 0.03);
    // It fills the helmet at the temples.
    let side = Vec3::new(p.x.abs(), p.y, p.z);
    d = blend(
        d,
        egg(
            side,
            Vec3::new(0.052, 1.750, 0.040),
            Vec3::new(0.0345, 0.042, 0.038),
        ),
        0.02,
    );
    let nose = limb(
        p,
        Vec3::new(0., 1.725, 0.088),
        Vec3::new(0., 1.690, 0.105),
        0.010,
        0.0155,
    );
    d = blend(d, nose, 0.045);
    let neck = limb(
        p,
        Vec3::new(0., 1.62, -0.016),
        Vec3::new(0., 1.53, -0.010),
        0.063,
        0.070,
    );
    d = blend(d, neck, 0.04);
    // Slack rings under the chin, and pulls from the nose to the ears.
    let a = p.x.atan2(p.z + 0.01);
    let low = step(1.632, 1.605, p.y);
    let ring =
        (p.y * 235. + 1.6 * (a * 1.0 + 0.5).sin() + 1.3 * noise(Vec2::new(a * 2.2, 3.))).sin();
    d -= 0.0032 * low * ring;
    let pull = ((p.y - 1.690) * 300. - (a.abs() * 3.2) + 0.9).sin();
    d - 0.0013 * pull * bump((a.abs() - 0.72) / 0.6) * step(1.632, 1.65, p.y)
}

pub fn warmer(form: &Form, detail: Detail) -> Piece {
    let (gap, target) = match detail {
        Detail::Close => (0.0095, 820),
        Detail::Near => (0.012, 480),
        Detail::Middle => (0.019, 320),
        Detail::Far => (0.034, 120),
    };
    let x = lines(-0.105, 0.105, |_| gap);
    let y = lines(1.535, 1.815, |_| gap * 0.85);
    let z = lines(-0.115, 0.135, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &warmer_away);
    let past = |p: Vec3| {
        (p.y - mix(
            brim(p) + 0.016,
            1.722,
            step(0.074, 0.092, p.z) * step(0.072, 0.056, p.x.abs()),
        ))
        .max(1.566 - p.y)
    };
    skin.cut(&warmer_away, &past);
    skin.thin(target, |_| 1.);
    skin.rest(&warmer_away);
    Piece::from_skin(
        &skin,
        |_| 0,
        &[0.10 * TAU],
        |p, n, _| {
            let head = step(1.575, 1.635, p.y);
            let mut c = Corner::new(p, n, Slot::Face, form.trunk_hold(p).mix(HEAD, head));
            let a = p.x.atan2(p.z + 0.01).rem_euclid(TAU);
            c.cloth = Vec2::new(a * 0.10, p.y);
            let h = 0.018;
            c.open = (0.35 + 0.65 * (warmer_away(p + n * h) / h).clamp(0., 1.))
                * mix(0.35, 1., step(1.60, 1.65, p.y));
            c.loose = 0.35;
            c.snow = 0.5;
            c
        },
    )
}
