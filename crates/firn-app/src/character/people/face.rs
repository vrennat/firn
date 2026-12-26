//! The bare head: skull, jaw, neck, the planes of a face, lids over real
//! eyeballs, ears; and hair, short or tied back.

use super::body::{Form, Hold, SIDES};
use super::field::{blend, bump, carve, curve, egg, hash, limb, mix, noise, step};
use super::head::HEAD;
use super::net::{Skin, lines, settle, slope};
use super::sew::{Corner, Piece, path};
use crate::character::skeleton::Bone;
use crate::character::wear::Detail;
use crate::character::wear::material::Slot;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// The crown from which short hair grows.
const WHORL: Vec3 = Vec3::new(0.012, 1.845, -0.050);
/// Middle and radius of the left eyeball.
const EYE: Vec3 = Vec3::new(0.0318, 1.7225, 0.0718);
const BALL: f32 = 0.0129;

/// One half of a face as a field. `w` is 0 for a man and 1 for a woman.
struct Face {
    w: f32,
    heavy: f32,
}

impl Face {
    fn skull(&self, q: Vec3) -> f32 {
        let d = egg(
            q,
            Vec3::new(0., 1.7600, -0.0130),
            Vec3::new(0.0750, 0.0800, 0.0870),
        );
        let brow = egg(
            q,
            Vec3::new(0., 1.7680, 0.0180),
            Vec3::new(0.0610, 0.0560, 0.0725),
        );
        blend(d, brow, 0.03)
    }

    fn away(&self, p: Vec3) -> f32 {
        let w = self.w;
        // A face is not the same on both sides.
        let lean = 0.0008 * (p.y - 1.66) / 0.05;
        let q = Vec3::new((p.x - lean).abs(), p.y, p.z);
        let v = Vec3::new;
        let mut d = self.skull(q);
        // Upper jaw and cheekbones.
        d = blend(
            d,
            egg(q, v(0., 1.7120, 0.0230), v(0.0640, 0.0500, 0.0620)),
            0.022,
        );
        d = blend(
            d,
            egg(q, v(0.0505, 1.7055, 0.0480), v(0.0165, 0.0115, 0.0190)),
            0.016,
        );
        // Lower jaw, square or fine, and the chin.
        let gonion = v(mix(0.0455, 0.0400, w), mix(1.6470, 1.6550, w), -0.0060);
        let chin = v(
            mix(0.0150, 0.0070, w),
            mix(1.6225, 1.6260, w),
            mix(0.0680, 0.0650, w),
        );
        let jaw = limb(
            q,
            gonion,
            chin,
            mix(0.0165, 0.0145, w),
            mix(0.0180, 0.0155, w),
        );
        d = blend(d, jaw, 0.030);
        let ramus = limb(q, gonion, v(0.0590, 1.7000, -0.0040), 0.0140, 0.0110);
        d = blend(d, ramus, 0.025);
        let cheek = limb(
            q,
            v(0.0400, 1.6920, 0.0380),
            v(0.0260, 1.6480, 0.0480),
            0.0215,
            0.0185,
        );
        d = blend(d, cheek, 0.030);
        d = blend(
            d,
            egg(
                q,
                v(0., 1.6200, 0.0745),
                v(mix(0.0200, 0.0145, w), 0.0150, 0.0145),
            ),
            0.018,
        );
        d = blend(
            d,
            egg(q, v(0., 1.6640, 0.0600), v(0.0310, 0.0300, 0.0330)),
            0.022,
        );
        // Nothing of the features reaches behind the temples.
        if q.z > 0.034 && (1.635..1.768).contains(&q.y) {
            d = self.features(d, q);
        }
        // Neck and its two cords.
        if q.y > 1.70 {
            return d;
        }
        let thick = mix(0.0545, 0.0465, w) * (1. + 0.10 * self.heavy);
        let neck = limb(
            q,
            v(0., 1.6500, -0.0270),
            v(0., 1.5300, -0.0170),
            thick * 0.96,
            thick,
        );
        d = blend(d, neck, 0.022);
        d = blend(
            d,
            limb(
                q,
                v(0.0480, 1.6600, -0.0250),
                v(0.0120, 1.5200, 0.0230),
                0.0105,
                0.0085,
            ),
            0.020,
        );
        // Inside the collar it widens to the shoulders.
        d = blend(
            d,
            egg(q, v(0., 1.505, -0.026), v(0.100, 0.040, 0.078)),
            0.035,
        );
        if w < 0.5 {
            d = blend(
                d,
                egg(q, v(0., 1.5850, 0.0240), v(0.0085, 0.0130, 0.0100)),
                0.012,
            );
        }
        d
    }

    /// What the shader needs to know about a place on the skin.
    fn skin(&self, form: &Form, eyes: bool, p: Vec3, n: Vec3) -> Corner {
        let turn = step(1.575, 1.640, p.y);
        let mut c = Corner::new(p, n, Slot::Skin, form.trunk_hold(p).mix(HEAD, turn));
        c.cloth = Vec2::new(p.x, p.y - 1.60);
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        // The shader draws lips and brows from the cloth coordinates. It gets
        // whose face it is, what faces forward, the line of the lashes, and
        // the blood under cold skin.
        let front = step(0.055, 0.070, p.z);
        c.second = 0.2 * form.woman;
        c.trim = 0.2 * front - 0.05;
        c.seam = if eyes && front > 0.5 {
            let e = Vec2::new(q.x - EYE.x, q.y - EYE.y);
            let above = -open_eye(p);
            if e.y > lower(e.x) + 0.002 {
                above.abs()
            } else {
                above.abs() + 0.0026
            }
        } else {
            0.2
        };
        let cheek = bump((q - Vec3::new(0.046, 1.693, 0.062)).length() / 0.034);
        let nose = bump((q - Vec3::new(0., 1.694, 0.108)).length() / 0.022);
        let red = step(0.070, 0.078, q.x);
        let chin = 0.35 * bump((q - Vec3::new(0., 1.618, 0.085)).length() / 0.022);
        c.loose = (0.75 * cheek + 0.85 * nose + 0.8 * red + chin).min(1.);
        let mut lit = 1.;
        let all = |p: Vec3| self.away(p).min(ear(Vec3::new(p.x.abs(), p.y, p.z)));
        for (h, w) in [(0.004, 0.35), (0.012, 0.45), (0.030, 0.35)] {
            lit -= w * (1. - all(p + n * h) / h).clamp(0., 1.);
        }
        // Under the jaw and inside the collar.
        let neck = mix(0.45, 1., step(1.575, 1.640, p.y));
        c.open = lit.clamp(0.12, 1.) * neck;
        c.snow = 0.15;
        c
    }

    /// Brow, eyes, nose and mouth, added to the bone and flesh below them.
    fn features(&self, mut d: f32, q: Vec3) -> f32 {
        let w = self.w;
        let v = Vec3::new;
        // The brow stands over the eyes.
        let ridge = limb(
            q,
            v(0.0100, 1.7385, 0.0805),
            v(0.0440, 1.7415, 0.0620),
            0.0105,
            0.0095,
        );
        d = blend(d, ridge + mix(0., 0.0022, w), 0.014);
        // Sockets, deepest beside the nose.
        let socket = egg(q, v(0.0315, 1.7215, 0.0990), v(0.0200, 0.0130, 0.0200));
        d = carve(d, socket, 0.012);
        let inner = egg(q, v(0.0165, 1.7235, 0.0960), v(0.0065, 0.0100, 0.0120));
        d = carve(d, inner, 0.010);
        // Lids round the ball.
        let lid = (q - EYE).length() - (BALL + 0.0014);
        d = blend(d, lid, 0.0050);
        // The crease over the upper lid, and the fold below the lower.
        let e = Vec2::new(q.x - EYE.x, q.y - EYE.y);
        let near = bump(e.x / 0.019) * step(0.06, 0.07, q.z);
        d += 0.0016 * near * bump((e.y - upper(e.x) - 0.0038) / 0.0022);
        d += 0.0007 * near * bump((e.y - lower(e.x) + 0.0052) / 0.0030);
        // Nose: bridge, tip, wings. The shader darkens the nostrils.
        let small = mix(1., 0.88, w);
        let tip = v(0., 1.6950, mix(0.1045, 0.1020, w));
        let bridge = limb(
            q,
            v(0., 1.7290, 0.0850),
            tip - v(0., -0.003, 0.0005),
            0.0078 * small,
            0.0092 * small,
        );
        // What carries the bridge, so that no air is left behind it.
        let root = limb(
            q,
            v(0., 1.7180, 0.0800),
            v(0., 1.6935, 0.0905),
            0.0085 * small,
            0.0120 * small,
        );
        d = blend(d, root, 0.0080);
        d = blend(d, bridge, 0.0110);
        d = blend(d, (q - tip).length() - 0.0098 * small, 0.0060);
        d = blend(
            d,
            egg(
                q,
                v(0.0112 * small, 1.6905, 0.0945),
                v(0.0068, 0.0068, 0.0100) * small,
            ),
            0.0055,
        );
        // Channel over the lip, lips, and the line between them.
        d += 0.0010 * bump(q.x / 0.0045) * bump((q.y - 1.6775) / 0.007) * step(0.08, 0.09, q.z);
        let full = mix(1., 1.22, w);
        let low = limb(
            q,
            v(0.0165, 1.6622, 0.0840),
            v(0., 1.6592, 0.0900),
            0.0040,
            0.0058 * full,
        );
        let high = limb(
            q,
            v(0.0190, 1.6655, 0.0835),
            v(0.0030, 1.6690, 0.0912),
            0.0030,
            0.0046 * full,
        );
        d = blend(d, low, 0.0055);
        d = blend(d, high, 0.0050);
        let line = q.y - mouth(q.x);
        let part = step(0.0265, 0.0200, q.x) * step(0.074, 0.082, q.z);
        d += 0.0026 * part * bump(line / 0.0022);
        d += 0.0007 * bump((q.x - 0.0265) / 0.0060) * bump(line / 0.0060) * step(0.06, 0.07, q.z);
        d += 0.0016 * bump(q.x / 0.016) * bump((q.y - 1.6475) / 0.0055) * step(0.07, 0.08, q.z);
        // Fold from the nose to the corner of the mouth.
        let fold = q.x - curve(&[(1.660, 0.0320), (1.676, 0.0260), (1.692, 0.0175)], q.y);
        d += 0.0009 * bump(fold / 0.0042) * bump((q.y - 1.678) / 0.017) * step(0.06, 0.075, q.z);
        d
    }
}

/// An ear: a plate with a rolled rim, a hollow and a lobe. Its root is inside
/// the head.
fn ear(q: Vec3) -> f32 {
    let r = q - Vec3::new(0.0738, 1.7070, -0.0130);
    // It stands off behind and leans back at the top.
    let (y, z) = (r.y - 0.25 * r.z, r.z + 0.25 * r.y);
    let x = r.x + 0.22 * (z - 0.004).min(0.);
    let wide = mix(0.0115, 0.0165, step(-0.030, 0.006, y));
    let oval = Vec2::new(y / 0.0300, z / wide).length() - 1.;
    let plate = Vec2::new(x.abs().max(0.0010), (oval * 0.015).max(0.)).length() - 0.0032;
    let rolled = step(-0.024, -0.012, y);
    let rim = Vec2::new((oval + 0.10) * wide, x - 0.0030).length() - mix(0.0022, 0.0031, rolled);
    let d = blend(plate, rim, 0.0035);
    // The fold inside the rim, and the way in.
    let inner = Vec2::new((y - 0.004) / 0.0165, (z + 0.001) / 0.0085).length() - 1.;
    let fold = Vec2::new(inner * 0.0085, x - 0.0022).length() - 0.0020;
    let d = blend(d, fold, 0.003);
    let hollow = egg(
        Vec3::new(x, y, z),
        Vec3::new(0.0060, -0.0035, 0.0020),
        Vec3::new(0.0062, 0.0100, 0.0062),
    );
    carve(d, hollow, 0.0020)
}

/// Edges of the lids over and under the middle of the eye.
fn upper(x: f32) -> f32 {
    let t = ((x + 0.0012) / 0.0136).clamp(-1., 1.);
    0.0051 * (1. - t * t).powf(0.72) + 0.075 * x
}

fn lower(x: f32) -> f32 {
    let t = ((x - 0.0008) / 0.0136).clamp(-1., 1.);
    -0.0043 * (1. - t * t).powf(0.85) + 0.075 * x
}

/// Height of the line between the lips.
fn mouth(x: f32) -> f32 {
    1.6643 + 0.0010 * bump(x / 0.008) - 0.0006 * (x / 0.02).powi(2)
}

/// Metres into the opening of an eye.
fn open_eye(p: Vec3) -> f32 {
    let e = Vec2::new(p.x.abs() - EYE.x, p.y - EYE.y);
    if p.z < 0.06 || e.x.abs() > 0.0135 {
        return -0.02;
    }
    (upper(e.x) - e.y).min(e.y - lower(e.x))
}

pub fn head(form: &Form, detail: Detail) -> Piece {
    let face = Face {
        w: form.woman,
        heavy: form.girth,
    };
    let (gap, target) = match detail {
        Detail::Close => (1.12, 1760),
        Detail::Near => (1.35, 1300),
        Detail::Middle => (2.4, 620),
        Detail::Far => (4.5, 220),
    };
    let away = |p: Vec3| face.away(p);
    let x = lines(-0.095, 0.095, |x| {
        gap * mix(0.0031, 0.0064, step(0.044, 0.060, x.abs()))
    });
    let y = lines(1.495, 1.845, |y| {
        gap * mix(
            0.0031,
            0.0080,
            step(1.650, 1.630, y).max(step(1.735, 1.765, y)),
        )
    });
    let z = lines(-0.105, 0.120, |z| {
        gap * mix(0.0078, 0.0038, step(0.035, 0.062, z))
    });
    let mut skin = Skin::net([&x, &y, &z], &away);
    // Hair covers the top; the coat the root of the neck.
    let ends = |p: Vec3| (1.512 - p.y).max(hairline(p) - 0.016);
    skin.cut(&away, &ends);
    let eyes = matches!(detail, Detail::Close | Detail::Near);
    if eyes {
        skin.cut(&away, &open_eye);
    }
    skin.thin(target, |p| {
        let e = Vec2::new(p.x.abs() - EYE.x, p.y - EYE.y).length();
        let front = step(0.05, 0.07, p.z);
        1. + front
            * (12. * bump(e / 0.024)
                + 5. * bump(p.x / 0.032) * bump((p.y - 1.675) / 0.030)
                + bump((p.y - 1.744) / 0.012))
    });
    skin.rest(&away);
    let skin_at = |p: Vec3, n: Vec3| face.skin(form, eyes, p, n);
    let mut out = Piece::from_skin(&skin, |_| 0, &[10.], |p, n, _| skin_at(p, n));
    if eyes {
        out.rim(&skin, &open_eye, [0.0013, -0.0030], |p, n, inner| {
            let mut c = skin_at(p, n);
            // The wet edge of a lid is pink, and dark under the lashes.
            c.trim = -0.2;
            c.seam = if p.y > EYE.y { 0.0004 } else { 0.0020 };
            c.open = if inner { 0.35 } else { 0.55 };
            c
        });
        for s in SIDES {
            ball(&mut out, s, matches!(detail, Detail::Close));
        }
    }
    out
}

/// The ears, on a finer net than the head.
pub fn ears(form: &Form, detail: Detail) -> Piece {
    let face = Face {
        w: form.woman,
        heavy: form.girth,
    };
    let (gap, target) = match detail {
        Detail::Close => (0.0030, 230),
        Detail::Near => (0.0036, 150),
        Detail::Middle => (0.0056, 90),
        Detail::Far => (0.0090, 30),
    };
    let mut out = Piece::default();
    for s in SIDES {
        let one = |p: Vec3| ear(Vec3::new(p.x * s, p.y, p.z));
        let (from, to) = (0.0645 * s, 0.0945 * s);
        let x = lines(f32::min(from, to), f32::max(from, to), |_| gap * 0.8);
        let y = lines(1.671, 1.744, |_| gap);
        let z = lines(-0.041, 0.016, |_| gap);
        let mut skin = Skin::net([&x, &y, &z], &one);
        skin.thin(target, |_| 1.);
        skin.rest(&one);
        let corner = |p: Vec3, n: Vec3, _: usize| face.skin(form, false, p, n);
        out.add(Piece::from_skin(&skin, |_| 0, &[10.], corner));
    }
    out
}

/// An eyeball. Its cloth coordinates are metres from the axis of the eye.
fn ball(out: &mut Piece, s: f32, close: bool) {
    let (rings, cols) = if close { (5, 14) } else { (4, 10) };
    let base = out.corners.len() as u32;
    for r in 0..=rings {
        let a = r as f32 / rings as f32 * 1.35;
        for k in 0..cols {
            let (si, co) = (k as f32 / cols as f32 * TAU).sin_cos();
            let n = Vec3::new(a.sin() * co, a.sin() * si, a.cos());
            let centre = Vec3::new(EYE.x * s, EYE.y, EYE.z);
            // The clear front bulges a little.
            let bulge = 0.0007 * bump(a / 0.55);
            let p = centre + n * (BALL + bulge);
            let e = Vec2::new(p.x * s - EYE.x, p.y - EYE.y);
            // Lids and lashes keep the light off the top and the corners.
            let gap = (upper(e.x) - e.y).min((e.y - lower(e.x)) * 1.8);
            // What the lids cover lies deeper, clear of the cheek.
            let p = p - n * 0.0022 * step(-0.0010, -0.0050, gap);
            let mut c = Corner::new(p, n, Slot::Eye, HEAD);
            c.cloth = Vec2::new(n.x, n.y) * BALL;
            c.open = 0.22 + 0.68 * step(-0.0005, 0.0050, gap);
            c.snow = 0.;
            out.corners.push(c);
        }
    }
    for r in 0..rings as u32 {
        for k in 0..cols as u32 {
            let id = |r: u32, k: u32| base + r * cols as u32 + k % cols as u32;
            if r > 0 {
                out.tris.push([id(r, k), id(r, k + 1), id(r + 1, k + 1)]);
            }
            out.tris.push([id(r, k), id(r + 1, k + 1), id(r + 1, k)]);
        }
    }
}

/// Metres inside the hair, over the skin of the skull.
fn hairline(p: Vec3) -> f32 {
    let a = p.x.abs().atan2(p.z - 0.005);
    // Forehead, temple, before the ear, round it, and the nape.
    let low = curve(
        &[
            (0.0, 1.7930),
            (0.35, 1.7950),
            (0.62, 1.7900),
            (0.85, 1.7630),
            (1.10, 1.7430),
            (1.32, 1.7080),
            (1.52, 1.7120),
            (1.72, 1.7430),
            (2.05, 1.7200),
            (2.35, 1.6830),
            (3.20, 1.6620),
        ],
        a,
    );
    p.y - low + 0.0035 * (noise(Vec2::new(p.x * 260. + 9., p.z * 210.)) - 0.5)
}

pub fn hair(form: &Form, detail: Detail, tied: bool) -> Piece {
    let face = Face {
        w: form.woman,
        heavy: form.girth,
    };
    // Thin at the edges, fuller on top.
    let deep = |p: Vec3| {
        let inside = hairline(p);
        let full = if tied {
            0.0075
        } else {
            mix(0.0085, 0.0225, step(1.745, 1.83, p.y))
        };
        mix(
            0.0008,
            full,
            step(-0.002, if tied { 0.018 } else { 0.034 }, inside),
        )
    };
    let tie = Vec3::new(0., 1.7560, -0.1080);
    // Which way it is combed at a place.
    let comb = |p: Vec3| {
        if tied {
            (tie - p).normalize_or(Vec3::NEG_Z)
        } else {
            let from = p - WHORL;
            let front = step(0.0, 0.07, p.z) * step(1.76, 1.80, p.y);
            (from.normalize_or(Vec3::Z) + Vec3::new(0.75, 0.25, 0.1) * front + Vec3::NEG_Y * 0.25)
                .normalize()
        }
    };
    // Across the strands and along them, m.
    let strands = |p: Vec3| {
        if tied {
            let q = p - tie;
            Vec2::new(p.x.atan2(p.y - 1.745) * 0.075, q.length())
        } else {
            let q = p - WHORL;
            Vec2::new(q.x.atan2(q.z) * 0.075, q.length())
        }
    };
    let field = |p: Vec3| {
        let groove = if tied {
            // Drawn back in strands.
            let a = (p.x.atan2(p.y - 1.745) * 17.).sin() * (p.y * 90. + p.x * 60.).sin();
            0.0009 * a
        } else {
            // Clumps that run away from the crown.
            let q = p - WHORL;
            let a = q.x.atan2(q.z + 0.02);
            let far = q.length();
            // At the crown itself they lie flat.
            step(0.012, 0.055, far)
                * (0.0085 * (noise(Vec2::new(a * 5.5 + 11. + far * 18., far * 17.)) - 0.5)
                    + 0.0034 * (noise(Vec2::new(a * 15. + 3. + far * 26., far * 26.)) - 0.5))
        };
        let skull = face.skull(Vec3::new(p.x.abs(), p.y, p.z));
        let nape = limb(
            p,
            Vec3::new(0., 1.70, -0.040),
            Vec3::new(0., 1.64, -0.034),
            0.058,
            0.052,
        );
        blend(skull, nape, 0.03) - deep(p) - groove
    };
    let (gap, target) = match detail {
        Detail::Close => (0.0085, if tied { 480 } else { 600 }),
        Detail::Near => (0.0105, 560),
        Detail::Middle => (0.017, 380),
        Detail::Far => (0.03, 120),
    };
    let x = lines(-0.105, 0.105, |_| gap);
    let y = lines(1.645, 1.875, |_| gap);
    let z = lines(-0.135, 0.120, |_| gap);
    let mut cap = Skin::net([&x, &y, &z], &field);
    cap.cut(&field, &|p| -hairline(p) - 0.002);
    cap.thin(target, |_| 1.);
    cap.rest(&field);
    let look = |p: Vec3, n: Vec3, at: Vec2, hold: Hold| {
        let mut c = Corner::new(p, n, Slot::Hair, hold);
        c.cloth = at;
        c.second = -0.2;
        c.snow = 0.45;
        c
    };
    let mut out = Piece::from_skin(
        &cap,
        |_| 0,
        &[TAU * 0.075],
        |p, n, _| {
            let mut c = look(p, n, strands(p), HEAD);
            c.open = 0.62 + 0.30 * n.y.max(0.) + 0.1 * step(0.0, 0.03, hairline(p));
            c
        },
    );
    let near = matches!(detail, Detail::Close | Detail::Near);
    if near {
        let count = match (detail, tied) {
            (Detail::Close, false) => 84,
            (_, false) => 50,
            (Detail::Close, true) => 37,
            _ => 40,
        };
        // Short hair ends in a loose fringe.
        let fringe = if tied { 0 } else { 12 };
        for k in 0..count as u32 + fringe {
            let over = k >= count as u32;
            // Roots spread evenly over the skull.
            let t = (k as f32 + 0.5) / count as f32;
            let high = if tied {
                mix(0.98, 0.0, t)
            } else {
                mix(0.999, -0.28, t)
            };
            let a = k as f32 * 2.399_963 + 0.4 * hash(k);
            let flat = (1. - high * high).max(0.).sqrt();
            let guess = Vec3::new(0., 1.757, -0.010)
                + Vec3::new(a.sin() * flat, high, a.cos() * flat) * 0.09;
            let guess = if over {
                let a = mix(-0.95, 0.95, (k - count as u32) as f32 / (fringe - 1) as f32);
                let a = a + 0.10 * (hash(k + 7) - 0.5);
                Vec3::new(0.078 * a.sin(), 1.805 + 0.005 * hash(k), 0.080 * a.cos())
            } else {
                guess
            };
            let (root, n) = settle(&field, guess, 0.05);
            let inside = hairline(root);
            // The quiff of short hair is one swept mass.
            let front = !tied && root.z > 0.030 && root.y > 1.785;
            if inside < 0.0015 || front && !over || tied && root.z > 0.03 && inside < 0.008 {
                continue;
            }
            let long = if tied {
                0.062
            } else if over {
                0.026
            } else {
                mix(0.020, 0.066, step(0., 0.060, inside))
            } * (0.75 + 0.5 * hash(k + 50));
            let wide = if tied {
                0.0052
            } else {
                mix(0.0030, 0.0062, step(0., 0.05, inside))
            };
            let way = comb(root)
                + (Vec3::new(hash(k + 90), hash(k + 170), hash(k + 260)) - 0.5)
                    * if tied { 0.10 } else { 0.13 };
            let way = if over {
                Vec3::new(0.62, -0.75, 0.) + (way - comb(root)) * 2.5
            } else {
                way
            };
            let way = (way - n * way.dot(n)).normalize_or(Vec3::NEG_Y);
            let rise = 0.0004;
            let line: Vec<(Vec3, Vec3, f32)> = (0..5)
                .map(|i| {
                    let s = i as f32 / 4.;
                    let (q, m) = settle(&field, root + way * long * s, 0.02);
                    let r = wide * [0.8, 1., 0.95, 0.70, 0.08][i];
                    // The root is hidden in the hair above it.
                    let sunk = if i == 0 { 0.004 } else { 0. };
                    (
                        q + m * (rise * (s * 2.4).sin() + 0.0005 * s * s - sunk),
                        m,
                        r,
                    )
                })
                .collect();
            // Hair that is tied back does not fall into the face.
            if tied && hairline(line[4].0) < 0. {
                continue;
            }
            let tint = hash(k + 400);
            lock(&mut out, &line, |p, n, at| {
                let mut c = look(p, n, Vec2::new(at.x + tint, at.y + tint * 3.), HEAD);
                c.open = 0.60 + 0.4 * tint;
                c
            });
        }
    }
    if tied {
        tail(form, detail, tie, &mut out);
    }
    out
}

/// A flat lock of hair along `(point, way out, half width)`: a ridge between two
/// edges that sink into the hair below.
fn lock(out: &mut Piece, line: &[(Vec3, Vec3, f32)], corner: impl Fn(Vec3, Vec3, Vec2) -> Corner) {
    let base = out.corners.len() as u32;
    let n = line.len();
    let mut run = 0.;
    for (i, &(p, up, r)) in line.iter().enumerate() {
        let ahead = line[(i + 1).min(n - 1)].0 - line[i.saturating_sub(1)].0;
        let side = up.cross(ahead).normalize_or(Vec3::X);
        run += if i > 0 { p.distance(line[i - 1].0) } else { 0. };
        for x in [-1., 0., 1.] {
            let high = if x == 0. { 0.32 * r } else { -0.30 * r };
            out.corners.push(corner(
                p + side * x * r + up * high,
                (up + side * x * 0.8).normalize(),
                Vec2::new(x * r, run),
            ));
        }
    }
    for i in 0..n as u32 - 1 {
        for k in 0..2 {
            let (a, b) = (base + i * 3 + k, base + i * 3 + 3 + k);
            out.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
        }
    }
}

/// A ponytail that leaves the head a little upward and falls of its own weight.
fn tail(form: &Form, detail: Detail, tie: Vec3, out: &mut Piece) {
    let _ = form;
    let spine = path(
        &[
            tie + Vec3::new(0., -0.002, 0.012),
            tie + Vec3::new(0., 0.004, -0.018),
            tie + Vec3::new(0.001, -0.014, -0.046),
            tie + Vec3::new(0.004, -0.066, -0.066),
            tie + Vec3::new(0.007, -0.130, -0.078),
            tie + Vec3::new(0.008, -0.190, -0.092),
            tie + Vec3::new(0.006, -0.232, -0.104),
        ],
        13,
    );
    let fat = [
        0.013, 0.0125, 0.018, 0.0255, 0.0300, 0.0315, 0.0305, 0.0285, 0.0250, 0.0205, 0.0155,
        0.0100, 0.0030,
    ];
    let hold = |p: Vec3| {
        let to = [
            (Bone::Head, 1.80),
            (Bone::Hair0, 1.725),
            (Bone::Hair1, 1.635),
            (Bone::Hair2, 1.555),
        ];
        let share: Vec<(Bone, f32)> = (0..4)
            .map(|i| {
                let (bone, y) = to[i];
                let above = if i == 0 {
                    1.
                } else {
                    step(to[i - 1].1, y, p.y)
                };
                let below = if i == 3 {
                    0.
                } else {
                    step(y, to[i + 1].1, p.y)
                };
                (bone, above * (1. - below))
            })
            .collect();
        let hang = Hold::of(&share);
        HEAD.mix(hang, step(tie.z + 0.004, tie.z - 0.022, p.z))
    };
    let field = |p: Vec3| {
        let mut d = f32::MAX;
        let mut at = (0., Vec3::ZERO);
        for i in 0..spine.len() - 1 {
            let (a, b) = (spine[i], spine[i + 1]);
            // Flat rather than round.
            let q = Vec3::new(a.x + (p.x - a.x) * 0.88, p.y, p.z);
            let e = limb(q, a, b, fat[i], fat[i + 1]);
            if e < d {
                at = (i as f32, a);
            }
            d = blend(d, e, 0.01);
        }
        let turn = (p.x - at.1.x).atan2(p.z - at.1.z + 0.012);
        let strands =
            (turn * 7. + (p.y * 42.).sin() * 0.9).sin() + 0.6 * (turn * 13. - p.y * 60.).sin();
        d - 0.0016 * strands * step(0.5, 2.5, at.0)
    };
    let (gap, target) = match detail {
        Detail::Close => (0.0075, 480),
        Detail::Near => (0.0095, 360),
        Detail::Middle => (0.014, 260),
        Detail::Far => (0.024, 90),
    };
    let x = lines(-0.045, 0.055, |_| gap * 0.8);
    let y = lines(1.505, 1.785, |_| gap * 1.35);
    let z = lines(-0.245, -0.085, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &field);
    skin.thin(target, |_| 1.);
    skin.rest(&field);
    out.add(Piece::from_skin(
        &skin,
        |_| 0,
        &[10.],
        |p, n, _| {
            let mut c = Corner::new(p, n, Slot::Hair, hold(p));
            let (_, m, _) = slope(&field, p, 0.004);
            c.cloth = Vec2::new(p.x * 1.2 + p.z * 0.5, p.y);
            c.second = -0.2 + 0.2 * step(1.60, 1.53, p.y);
            let h = 0.007;
            c.open = 0.45 + 0.5 * (field(p + m * h) / h).clamp(0., 1.);
            c.snow = 0.4;
            c
        },
    ));
    if matches!(detail, Detail::Close | Detail::Near) {
        // Strands that have come loose from the bunch.
        for k in 0..14u32 {
            let a = k as f32 * 2.4;
            let from = 3 + (k as usize % 4);
            let line: Vec<(Vec3, Vec3, f32)> = (0..6)
                .map(|i| {
                    let s = i as f32 / 5.;
                    let at = (from + i * 6 / 5).min(12);
                    let r = fat[at] * (0.86 + 0.30 * s * hash(k + 7));
                    let out = Vec3::new((a + s).sin(), 0., (a + s).cos()) * r;
                    let drop = Vec3::NEG_Y * 0.022 * s * hash(k + 70);
                    (
                        spine[at] + out + drop,
                        out.normalize(),
                        0.0075 * [0.4, 1., 1., 0.9, 0.6, 0.05][i],
                    )
                })
                .collect();
            lock(out, &line, |p, n, at| {
                let mut c = Corner::new(p, n, Slot::Hair, hold(p));
                c.cloth = Vec2::new(at.x + k as f32 * 0.31, at.y);
                c.open = 0.85;
                c
            });
        }
        // The band that ties it.
        let ring: Vec<(Vec3, f32)> = [
            (-0.006, 0.0125),
            (-0.004, 0.0158),
            (0.004, 0.0160),
            (0.007, 0.0128),
        ]
        .iter()
        .map(|&(z, r)| (tie + Vec3::new(0., 0.001 - z * 0.15, z), r))
        .collect();
        out.cord(&ring, 12, |p, n, _| {
            let mut c = Corner::new(p, n, Slot::Strap, HEAD);
            c.open = 0.8;
            c
        });
    }
}
