//! Knitted things over the face: a tube pulled up over the nose, and a balaclava.

use super::field::{blend, bump, egg, limb, mix, step};
use super::hats::HEAD;
use super::material::Slot;
use super::net::{Skin, lines};
use super::sew::{Corner, Piece};
use super::{Detail, Wearer, eyewear, face, hats};
use crate::character::look::Part;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// Metres of cloth for one radian around the head.
const RIBS: f32 = 0.18;

/// Whether it goes over the whole head, with the hair in it.
pub fn whole(w: &Wearer) -> bool {
    w.style(Part::Face) == face::BALACLAVA
}

/// The outside of it.
pub fn away(w: &Wearer, p: Vec3) -> f32 {
    let d = tube(p);
    if !whole(w) {
        return d;
    }
    let skull = egg(
        p,
        Vec3::new(0., 1.745, -0.003),
        Vec3::new(0.0815, 0.1010, 0.1045),
    );
    blend(d, skull, 0.03)
}

/// Tight over the face, slack round the neck.
fn tube(p: Vec3) -> f32 {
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
    // The hem bridges the cheekbones on either side of the nose. A
    // tight ellipse here would fold the skin back on itself at the edge.
    let cheek = ((side.x - 0.045) / 0.040).hypot((side.y - 1.706) / 0.032);
    d -= 0.007 * bump(cheek) * step(0.035, 0.073, side.z);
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
    let ring = (p.y * 190. + 1.7 * (a + 0.5).sin() + 0.8 * (a * 2. + 1.).sin()).sin();
    d -= 0.0026 * low * ring;
    let pull = ((p.y - 1.690) * 300. - (a.abs() * 3.2) + 0.9).sin();
    d - 0.0008 * pull * bump((a.abs() - 0.72) / 0.6) * step(1.632, 1.65, p.y)
}

/// Metres over the upper edge: up into the helmet and under the goggles, down to
/// the ears without a hat, or level below the eyes.
pub fn past(w: &Wearer, p: Vec3) -> f32 {
    if whole(w) {
        // An opening from the brows to the bridge of the nose.
        let q = Vec2::new(p.x / 0.066, (p.y - 1.7235) / 0.0265);
        return if p.z > 0.01 {
            (1. - q.length()) * 0.027
        } else {
            -0.05
        };
    }
    let nose = step(0.074, 0.092, p.z) * step(0.072, 0.056, p.x.abs());
    let edge = if eyewear::sealed(w) {
        let side = if hats::closed(w) && w.style(Part::Headwear) != hats::HOOD {
            // Up into the hat.
            p.y + hats::bare(w.style(Part::Headwear), p) + 0.016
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
    let hat = w.style(Part::Headwear);
    let more = if whole(w) && !hats::closed(w) {
        1.7
    } else {
        1.
    };
    let (gap, target) = match w.detail {
        Detail::Close => (0.0120, 700. * more),
        Detail::Near => (0.0165, 320. * more),
        Detail::Middle => (0.019, 320. * more),
        Detail::Far => (0.034, 120. * more),
    };
    let x = lines(-0.105, 0.105, |_| gap);
    let y = lines(1.535, if whole(w) { 1.870 } else { 1.815 }, |_| gap * 0.85);
    let z = lines(-0.130, 0.135, |_| gap);
    let field = |p: Vec3| away(w, p);
    let mut skin = Skin::net([&x, &y, &z], &field);
    let end = |p: Vec3| past(w, p).max(1.566 - p.y);
    skin.cut(&field, &end);
    skin.thin(target as usize, |_| 1.);
    skin.rest(&field);
    let corner = |p: Vec3, n: Vec3| {
        let head = step(1.575, 1.635, p.y);
        let mut c = Corner::new(p, n, Slot::Face, form.trunk_hold(p).mix(HEAD, head));
        // Finer ribs than those of a hat.
        let a = p.x.atan2(p.z + 0.01).rem_euclid(TAU);
        c.cloth = Vec2::new(a * RIBS, p.y * 1.5);
        let h = 0.018;
        c.open = (0.35 + 0.65 * (field(p + n * h) / h).clamp(0., 1.))
            * mix(0.35, 1., step(1.60, 1.65, p.y));
        c.loose = 0.25;
        c.snow = 0.5;
        c
    };
    let mut out = Piece::from_skin(&skin, |_| 0, &[RIBS * TAU], |p, n, _| corner(p, n));
    if w.detail.small() {
        // A hem.
        out.rim(&skin, &|p| past(w, p), [0.0022, 0.012], |p, n, inside| {
            let mut c = corner(p, n);
            if inside && whole(w) {
                // Down on the cheek, or one looks through between them.
                c.p += n * 0.010;
            }
            c
        });
    }
    if hats::worn(w) {
        out.under(&|p| hats::lining(hat, p), &|p| hats::bare(hat, p));
    }
    // Its lower end goes into the collar, which has the size of the body.
    let wide = form.scale / form.small;
    // Carry the knit and its folded hem together over a broader or higher
    // bridge. Fade the extra room out before the cheeks and eyes.
    let bridge = if whole(w) && !eyewear::sealed(w) {
        // Spreading the sockets also draws out the sides of the bridge.
        let spread = 0.0018 * form.sculpt.extension(3).max(0.);
        0.0035 * form.sculpt.offset(6).max(0.)
            + 0.0045 * form.sculpt.offset(7).max(0.)
            + 0.0018 * form.sculpt.offset(15).max(0.)
            + spread
    } else {
        0.
    };
    for c in &mut out.corners {
        let nose = step(0.036, 0.015, c.p.x.abs())
            * step(1.66, 1.69, c.p.y)
            * step(1.722, 1.704, c.p.y)
            * step(0.065, 0.09, c.p.z);
        c.p.z += bridge * nose;
        let k = mix(1., wide, step(1.612, 1.588, c.p.y));
        (c.p.x, c.p.z) = (c.p.x * k, (c.p.z + 0.012) * k - 0.012);
    }
    out.sized_head(form)
}
