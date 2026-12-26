//! Gloved hands closed round the grip of a pole. In the frame of the hand x
//! points out of its back, the arm comes down from +y, the thumb is on the +z
//! side and the shaft runs along z.

use super::body::{Form, Hold, SIDES};
use super::field::{blend, bump, carve, limb, mix, step};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};

const GAUNTLET: u8 = 0;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Gauntlet",
            like: GAUNTLET,
        },
        Style {
            name: "Short",
            like: GAUNTLET,
        },
        Style {
            name: "Mitten",
            like: GAUNTLET,
        },
    ],
    pieces: &[(&[Part::Gloves], make)],
    paint,
};

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let leather = Material::of(look.part(Part::Gloves), Weave::Leather);
    vec![(Slot::Gloves, leather.folds(0.002).gloss(0.2).piping(-1.))]
}

/// Where the shaft passes.
const SHAFT: Vec2 = Vec2::new(0., -0.075);

/// Round the shaft at an angle: 0 on the back of the hand, a quarter turn at
/// the knuckles that point away from the arm.
fn round(deg: f32, r: f32, z: f32) -> Vec3 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec3::new(SHAFT.x + r * c, SHAFT.y - r * s, z)
}

fn glove(q: Vec3) -> f32 {
    // Wrist and heel of the hand.
    let mut d = limb(
        q,
        Vec3::new(0., 0.075, 0.),
        Vec3::new(0.001, 0.012, 0.004),
        0.0365,
        0.0330,
    );
    d += 0.0035 * bump((q.y - 0.016) / 0.012);
    let mut fingers = f32::MAX;
    for (i, z) in [0.0555, 0.0325, 0.0095, -0.0120].into_iter().enumerate() {
        let small = [0.0118, 0.0122, 0.0118, 0.0106][i];
        // Not all closed alike.
        let turn = [8., 0., -4., -9.][i];
        let r = [0.0285, 0.0290, 0.0285, 0.0270][i];
        let knuckle = round(-32., r + 0.002, z);
        let a = round(48. + turn, r + 0.003, z);
        let b = round(128. + turn, r - 0.001, z * 0.96 + 0.001);
        let c = round(196. + turn, r - 0.003, z * 0.92 + 0.002);
        let palm = Vec3::new(0.007, -0.004, 0.008 + z * 0.42);
        d = blend(d, limb(q, palm, knuckle, 0.0195, small + 0.0035), 0.018);
        let mut finger = limb(q, knuckle, a, small + 0.0018, small + 0.0006);
        finger = blend(finger, limb(q, a, b, small + 0.0006, small), 0.004);
        finger = blend(finger, limb(q, b, c, small, small - 0.001), 0.004);
        // Padding between the joints.
        finger -= 0.0012 * bump((q - (knuckle + a) * 0.5).length() / 0.02);
        fingers = blend(fingers, finger, 0.0014);
    }
    d = blend(d, fingers, 0.008);
    // Ball of the thumb, and the thumb over the shaft.
    let base = Vec3::new(-0.006, -0.022, 0.030);
    let joint = Vec3::new(-0.013, -0.045, 0.0610);
    let bend = Vec3::new(-0.0235, -0.069, 0.0680);
    let tip = Vec3::new(-0.0085, -0.094, 0.0690);
    d = blend(d, limb(q, base, joint, 0.0215, 0.0155), 0.016);
    let thumb = blend(
        limb(q, joint, bend, 0.0150, 0.0135),
        limb(q, bend, tip, 0.0135, 0.0118),
        0.005,
    );
    d = blend(d, thumb, 0.006);
    // The web between thumb and first finger lies on the grip.
    let web = limb(
        q,
        Vec3::new(0.004, -0.034, 0.046),
        Vec3::new(0.002, -0.066, 0.056),
        0.0165,
        0.0150,
    );
    d = blend(d, web, 0.010);
    // A strap that pulls the wrist in.
    d + 0.0016 * bump((q.y - 0.034) / 0.010)
}

fn make(w: &Wearer) -> Piece {
    let form = w.form;
    let (gap, target) = match w.detail {
        Detail::Close => (0.0066, 1150),
        Detail::Near => (0.0085, 640),
        Detail::Middle => (0.013, 420),
        Detail::Far => (0.024, 110),
    };
    // The shaft leaves its hole.
    let field = |q: Vec3| {
        let hole = (Vec2::new(q.x, q.y) - SHAFT).length() - 0.0130;
        carve(glove(q), hole, 0.002)
    };
    let x = lines(-0.055, 0.060, |_| gap);
    let y = lines(-0.130, 0.060, |y| gap * mix(1., 1.5, step(-0.01, 0.03, y)));
    let z = lines(-0.045, 0.095, |_| gap * 0.94);
    let mut skin = Skin::net([&x, &y, &z], &field);
    skin.cut(&field, &|q| q.y - 0.052);
    skin.thin(target, |_| 1.);
    skin.rest(&field);
    let mut out = Piece::default();
    for (side, s) in SIDES.into_iter().enumerate() {
        let hand = Hold::one([Bone::HandL, Bone::HandR][side]);
        let fore = Hold::one([Bone::ForearmL, Bone::ForearmR][side]);
        out.add(Piece::from_skin(
            &skin,
            |_| 0,
            &[10.],
            |q, n, _| {
                let p = form.out_of_hand(side, q);
                let way = form.hand[side] * Vec3::new(n.x * s, n.y, n.z);
                let mut c = Corner::new(
                    p,
                    way,
                    Slot::Gloves,
                    hand.mix(fore, step(0.000, 0.050, q.y)),
                );
                let near = |h: f32| (field(q + n * h) / h).clamp(0., 1.);
                c.open = (0.25 + 0.4 * near(0.008) + 0.45 * near(0.022)).min(1.);
                c.cloth = Vec2::new(q.x * 0.8 + q.z, q.y - 0.4 * q.x);
                // Leather inside, cloth on the back; pads on the knuckles.
                let inner = -0.004 - q.x + 0.12 * (q.y + 0.03).max(0.);
                let pad = 0.0075 - Vec2::new(q.y + 0.050, q.x - 0.045).length();
                c.second = inner.max(pad.min(0.055 - q.z).min(q.z + 0.012));
                c.seam = c.second;
                c.trim = 0.0045 - (q.y - 0.034).abs();
                c.loose = 0.25;
                c.snow = 0.7;
                c
            },
        ));
    }
    out.sized(form)
}
