//! A knitted tube pulled up over the nose.

use super::field::{blend, bump, egg, limb, mix, noise, step};
use super::hats::{HEAD, brim};
use super::material::Slot;
use super::net::{Skin, lines};
use super::sew::{Corner, Piece};
use super::{Detail, Wearer, eyewear, face, hats};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// The outside of it: tight over the face, slack round the neck.
pub fn away(p: Vec3) -> f32 {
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

/// Metres over the upper edge: up into the helmet and under the goggles, down to
/// the ears without a hat, or level below the eyes.
pub fn past(w: &Wearer, p: Vec3) -> f32 {
    let nose = step(0.074, 0.092, p.z) * step(0.072, 0.056, p.x.abs());
    let edge = if eyewear::over_eyes(w) {
        let side = if hats::worn(w) {
            brim(p) + 0.016
        } else {
            1.722 - 0.30 * (0.05 - p.z).max(0.)
        };
        mix(side, 1.722, nose)
    } else {
        1.706 - 0.10 * (0.06 - p.z).max(0.)
    };
    p.y - edge
}

pub fn make(w: &Wearer) -> Piece {
    if face::free(w) {
        return Piece::default();
    }
    let form = w.form;
    let (gap, target) = match w.detail {
        Detail::Close => (0.0095, 820),
        Detail::Near => (0.012, 480),
        Detail::Middle => (0.019, 320),
        Detail::Far => (0.034, 120),
    };
    let x = lines(-0.105, 0.105, |_| gap);
    let y = lines(1.535, 1.815, |_| gap * 0.85);
    let z = lines(-0.115, 0.135, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &away);
    let end = |p: Vec3| past(w, p).max(1.566 - p.y);
    skin.cut(&away, &end);
    skin.thin(target, |_| 1.);
    skin.rest(&away);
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
            c.open = (0.35 + 0.65 * (away(p + n * h) / h).clamp(0., 1.))
                * mix(0.35, 1., step(1.60, 1.65, p.y));
            c.loose = 0.35;
            c.snow = 0.5;
            c
        },
    )
    .sized_head(form)
}
