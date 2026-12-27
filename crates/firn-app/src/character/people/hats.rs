//! What is worn on the head.

use super::body::{Form, Hold};
use super::field::{blend, bump, curve, egg, step};
use super::material::{Material, RUBBER, Slot, Weave, shade};
use super::net::{Skin, lines, settle};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, cover};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};

const HELMET: u8 = 0;
const NONE: u8 = 6;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Dome",
            like: HELMET,
        },
        Style {
            name: "Visor",
            like: HELMET,
        },
        Style {
            name: "Beanie",
            like: HELMET,
        },
        Style {
            name: "Bobble",
            like: HELMET,
        },
        Style {
            name: "Cap",
            like: HELMET,
        },
        Style {
            name: "Hood",
            like: HELMET,
        },
        Style {
            name: "None",
            like: NONE,
        },
    ],
    pieces: &[(&[Part::Headwear], helmet)],
    paint,
};

/// Whether there is a hat, which hides the hair and the ears.
pub fn worn(w: &Wearer) -> bool {
    w.style(Part::Headwear) != NONE
}

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Headwear);
    let [main, _, trim] = choice.dyes.map(|d| d.linear());
    let shell = Material::new([main, shade(RUBBER, 0.8), shade(main, 0.45)], Weave::Smooth);
    vec![
        (
            Slot::Head,
            shell.gloss(0.42).fit(form.up(1.665), form.up(1.878)),
        ),
        (
            Slot::HeadTrim,
            Material::plain(shade(trim, 0.7), Weave::Fleece)
                .gloss(0.05)
                .folds(0.),
        ),
    ]
}

pub const HEAD: Hold = Hold::one(Bone::Head);

pub fn on_head(p: Vec3, n: Vec3, slot: Slot) -> Corner {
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

/// The inside of it, which is what a head may fill.
pub fn lining(p: Vec3) -> f32 {
    helmet_away(p) + 0.012
}

/// Height of the lower edge of the shell.
pub fn brim(p: Vec3) -> f32 {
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

fn helmet(w: &Wearer) -> Piece {
    if !worn(w) {
        return Piece::default();
    }
    let (gap, target) = match w.detail {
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
    // The lining goes up along the shell, or one would look past the temples and
    // out behind.
    out.rim(&skin, &below, [0.013, 0.10], |p, n, lining| {
        let mut c = look(p, n);
        if lining {
            let (p, n) = settle(&|p| helmet_away(p) + 0.014, p, 0.06);
            (c.p, c.n) = (p, -n);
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
    if w.detail.small() {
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
            &cover::away,
            &web,
            |_| 0.0085,
            0.0028,
            false,
            |p, n, _| on_head(p, n, Slot::Strap),
        );
    }
    out.sized_head(w.form)
}
